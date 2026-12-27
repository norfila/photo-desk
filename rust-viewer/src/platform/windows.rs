//! Windows shell integration. These functions never launch a console process.
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, BOOL, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HLOCAL, HWND,
    INVALID_HANDLE_VALUE, LPARAM, LocalFree,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_CLOAK, DWMWA_TEXT_COLOR, DwmSetWindowAttribute};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_GROUPS, TOKEN_QUERY,
    TOKEN_USER, TokenGroups, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_MODE,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_NONE, REG_OPTION_NON_VOLATILE, REG_ROUTINE_FLAGS,
    REG_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentThreadId, MUTEX_MODIFY_STATE, OpenMutexW,
    OpenProcessToken,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
    IFileSaveDialog, IShellItem, SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST, SHChangeNotify,
    SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumThreadWindows, GetClassNameW, SPI_GETWHEELSCROLLLINES, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{PCWSTR, PWSTR, w};

/// Keeps the viewer's window out of sight while it starts.
///
/// The window toolkit shows a maximized window for a moment before anything is
/// drawn in it, which Windows fills with white. A cloaked window is laid out
/// and drawn as usual but not displayed, so the first thing on screen is the
/// finished window. Dropping the cloak shows it.
pub struct StartupCloak {
    window: isize,
}
impl StartupCloak {
    /// Cloak the window this thread has just created. Call on the UI thread
    /// while the window is still hidden. `None` if Windows refuses.
    pub fn begin() -> Option<Self> {
        let window = own_window()?;
        set_cloaked(window, true).then_some(Self { window: window.0 as isize })
    }
}
impl Drop for StartupCloak {
    fn drop(&mut self) {
        set_cloaked(HWND(self.window as *mut core::ffi::c_void), false);
    }
}
fn set_cloaked(window: HWND, cloaked: bool) -> bool {
    let value = BOOL::from(cloaked);
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK,
            &value as *const BOOL as *const core::ffi::c_void,
            size_of::<BOOL>() as u32,
        )
        .is_ok()
    }
}
/// How many lines Windows scrolls for one notch of the mouse wheel, as set in
/// its mouse settings: 3 unless it says otherwise. "One screen at a time"
/// counts as 10 lines.
pub fn wheel_scroll_lines() -> f32 {
    let mut lines: u32 = 3;
    // SAFETY: the pointer is to a u32 that lives through the call, as this
    // action asks for.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some(std::ptr::from_mut(&mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    match lines {
        _ if read.is_err() => 3.,
        u32::MAX => 10.,
        lines => lines.clamp(1, 100) as f32,
    }
}

/// Give the window's title bar this background and text colour (red, green,
/// blue), so it reads as part of the app. Call on the UI thread. Windows 11
/// does this. `None` while there is no window yet (ask again), `Some(false)`
/// if Windows refuses (Windows 10).
pub fn tint_title_bar(background: [u8; 3], text: [u8; 3]) -> Option<bool> {
    Some(tint(own_window()?, background, text))
}
/// The same for the other windows of the app (the location editor's).
/// `None` while there is none.
pub fn tint_other_title_bars(background: [u8; 3], text: [u8; 3]) -> Option<bool> {
    let main = own_window()?;
    let others: Vec<HWND> = toolkit_windows().into_iter().filter(|window| *window != main).collect();
    if others.is_empty() {
        return None;
    }
    Some(others.into_iter().fold(true, |all, window| tint(window, background, text) && all))
}
fn tint(window: HWND, background: [u8; 3], text: [u8; 3]) -> bool {
    let set = |attribute, [r, g, b]: [u8; 3]| {
        // A COLORREF: 0x00BBGGRR.
        let color = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
        unsafe {
            DwmSetWindowAttribute(
                window,
                attribute,
                &color as *const u32 as *const core::ffi::c_void,
                size_of::<u32>() as u32,
            )
            .is_ok()
        }
    };
    set(DWMWA_CAPTION_COLOR, background) && set(DWMWA_TEXT_COLOR, text)
}
/// The main window: the first top-level window the calling thread created
/// through the window toolkit. It is found once, at the start, while it is
/// the only one, and kept: the location editor's window comes later, and
/// which of the two is in front changes.
pub(crate) fn own_window() -> Option<HWND> {
    thread_local! {
        static MAIN: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }
    let kept = MAIN.get();
    let windows = toolkit_windows();
    if kept != 0 && windows.iter().any(|window| window.0 as isize == kept) {
        return Some(HWND(kept as *mut core::ffi::c_void));
    }
    let found = windows.first().copied()?;
    MAIN.set(found.0 as isize);
    Some(found)
}
/// The top-level windows the calling thread created through the window
/// toolkit, the one in front first.
fn toolkit_windows() -> Vec<HWND> {
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        let mut class = [0u16; 32];
        let length = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
        // winit registers its top-level windows under this class name.
        if String::from_utf16_lossy(&class[..length]) == "Window Class" {
            unsafe { (*(found.0 as *mut Vec<HWND>)).push(window) };
        }
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(visit),
            LPARAM(&mut found as *mut Vec<HWND> as isize),
        );
    }
    found
}

const MAX_PACKET: usize = 4 * 1024 * 1024;
const MAX_PATHS: usize = 4096;
// Registry names from before the app was called Photo Desk. They stay, so a
// new registration replaces the old entries instead of adding a second set;
// the names people see come from the values written under them.
const PROG_ID: &str = "PhotoViewer.Image";
const NEW_WINDOW_VERB: &str = "PhotoViewer.NewWindow";
const CAPABILITIES: &str = r"Software\Photo viewer\Capabilities";
const REGISTERED_NAME: &str = "Photo viewer";
/// The program's file name before the rename. A registration that still
/// points to it is repaired to the running program.
const OLD_EXECUTABLE: &str = "photo viewer.exe";
const EXTENSIONS: &[&str] = &[
    "3fr", "arw", "avif", "bay", "bmp", "cap", "cr2", "cr3", "crw", "dcr", "dcs", "dds", "dib",
    "dng", "drf", "eip", "erf", "fff", "gif", "gpr", "heic", "heif", "hif", "ico", "iiq", "j2k",
    "jfif", "jp2", "jpe", "jpeg", "jpf", "jpg", "jpx", "k25", "kdc", "mdc", "mef", "mos", "mrw",
    "nef", "nrw", "obm", "orf", "pbm", "pcx", "pef", "pgm", "png", "pnm", "ppm", "psd", "ptx",
    "pxn", "qoi", "r3d", "raf", "raw", "rw2", "rwl", "rwz", "sr2", "srf", "srw", "tga", "tif",
    "tiff", "webp", "x3f",
];

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

struct ComGuard(bool);
impl ComGuard {
    fn new() -> Self {
        // A host may already have initialized COM. Only balance our own success.
        Self(unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok()
        })
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

unsafe fn item_path(item: &IShellItem) -> windows::core::Result<PathBuf> {
    unsafe {
        let value = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let mut length = 0;
        while *value.0.add(length) != 0 {
            length += 1;
        }
        let result = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
            value.0, length,
        )));
        CoTaskMemFree(Some(value.0.cast()));
        Ok(result)
    }
}

fn was_cancelled(error: &windows::core::Error) -> bool {
    error.code().0 as u32 == 0x800704c7
}

/// Explorer's native multi-select image picker. Cancellation returns an empty list.
pub fn open_files() -> Result<Vec<PathBuf>, String> {
    let _com = ComGuard::new();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        dialog
            .SetOptions(
                dialog.GetOptions().map_err(|e| e.to_string())?
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST
                    | FOS_ALLOWMULTISELECT,
            )
            .map_err(|e| e.to_string())?;
        let title = wide(crate::lang::t("dialog.open_photos"));
        let (photos, all) = (wide(crate::lang::t("dialog.type_photos")), wide(crate::lang::t("dialog.type_all")));
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        let pattern = wide(
            EXTENSIONS
                .iter()
                .map(|e| format!("*.{e}"))
                .collect::<Vec<_>>()
                .join(";"),
        );
        dialog
            .SetFileTypes(&[
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(photos.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                },
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(all.as_ptr()),
                    pszSpec: w!("*.*"),
                },
            ])
            .map_err(|e| e.to_string())?;
        if let Err(error) = dialog.Show(HWND::default()) {
            return if was_cancelled(&error) {
                Ok(vec![])
            } else {
                Err(error.to_string())
            };
        }
        let items = dialog.GetResults().map_err(|e| e.to_string())?;
        let mut paths = vec![];
        for i in 0..items.GetCount().map_err(|e| e.to_string())? {
            paths.push(
                item_path(&items.GetItemAt(i).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(paths)
    }
}

pub fn open_folder() -> Result<Option<PathBuf>, String> {
    pick_folder(crate::lang::t("dialog.open_folder"), None, None)
}

/// Windows remembers the last folder per dialog GUID, so the copy and move
/// destination starts where the last one went, apart from Open folder.
const DESTINATION_DIALOG: windows::core::GUID =
    windows::core::GUID::from_u128(0x6f1c_2b7e_43a9_4d55_9e3c_8b1d_70a2_c4f6);

/// Where to copy or move photos; `button` names the dialog's OK button.
/// Cancellation returns `None`.
pub fn destination_folder(title: &str, button: &str) -> Result<Option<PathBuf>, String> {
    pick_folder(title, Some(button), Some(&DESTINATION_DIALOG))
}

fn pick_folder(title: &str, button: Option<&str>, client: Option<&windows::core::GUID>) -> Result<Option<PathBuf>, String> {
    let _com = ComGuard::new();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        // Set first: the GUID selects the dialog's remembered state.
        if let Some(client) = client {
            dialog.SetClientGuid(client).map_err(|e| e.to_string())?;
        }
        dialog
            .SetOptions(
                dialog.GetOptions().map_err(|e| e.to_string())?
                    | FOS_FORCEFILESYSTEM
                    | FOS_PICKFOLDERS
                    | FOS_PATHMUSTEXIST,
            )
            .map_err(|e| e.to_string())?;
        let title = wide(title);
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        if let Some(button) = button {
            let button = wide(button);
            dialog
                .SetOkButtonLabel(PCWSTR(button.as_ptr()))
                .map_err(|e| e.to_string())?;
        }
        if let Err(error) = dialog.Show(HWND::default()) {
            return if was_cancelled(&error) {
                Ok(None)
            } else {
                Err(error.to_string())
            };
        }
        item_path(&dialog.GetResult().map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

pub fn save_csv_path() -> Result<Option<PathBuf>, String> {
    let _com = ComGuard::new();
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        dialog
            .SetOptions(
                dialog.GetOptions().map_err(|e| e.to_string())?
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_OVERWRITEPROMPT,
            )
            .map_err(|e| e.to_string())?;
        let title = wide(crate::lang::t("dialog.export_reviews"));
        let spreadsheet = wide(crate::lang::t("dialog.type_csv"));
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        dialog
            .SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(spreadsheet.as_ptr()),
                pszSpec: w!("*.csv"),
            }])
            .map_err(|e| e.to_string())?;
        dialog
            .SetDefaultExtension(w!("csv"))
            .map_err(|e| e.to_string())?;
        dialog
            .SetFileName(w!("photo-reviews.csv"))
            .map_err(|e| e.to_string())?;
        if let Err(error) = dialog.Show(HWND::default()) {
            return if was_cancelled(&error) {
                Ok(None)
            } else {
                Err(error.to_string())
            };
        }
        item_path(&dialog.GetResult().map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

/// Where to save a settings or presets file. Cancellation returns `None`.
pub fn save_json_path(title: &str, file_name: &str) -> Result<Option<PathBuf>, String> {
    let _com = ComGuard::new();
    let (title, file_name) = (wide(title), wide(file_name));
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        dialog
            .SetOptions(
                dialog.GetOptions().map_err(|e| e.to_string())?
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_OVERWRITEPROMPT,
            )
            .map_err(|e| e.to_string())?;
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        dialog
            .SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("JSON"),
                pszSpec: w!("*.json"),
            }])
            .map_err(|e| e.to_string())?;
        dialog
            .SetDefaultExtension(w!("json"))
            .map_err(|e| e.to_string())?;
        dialog
            .SetFileName(PCWSTR(file_name.as_ptr()))
            .map_err(|e| e.to_string())?;
        if let Err(error) = dialog.Show(HWND::default()) {
            return if was_cancelled(&error) {
                Ok(None)
            } else {
                Err(error.to_string())
            };
        }
        item_path(&dialog.GetResult().map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

/// A settings or presets file to read. Cancellation returns `None`.
pub fn open_json_path(title: &str) -> Result<Option<PathBuf>, String> {
    let _com = ComGuard::new();
    let title = wide(title);
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        dialog
            .SetOptions(
                dialog.GetOptions().map_err(|e| e.to_string())? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST,
            )
            .map_err(|e| e.to_string())?;
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        dialog
            .SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("JSON"),
                pszSpec: w!("*.json"),
            }])
            .map_err(|e| e.to_string())?;
        if let Err(error) = dialog.Show(HWND::default()) {
            return if was_cancelled(&error) {
                Ok(None)
            } else {
                Err(error.to_string())
            };
        }
        item_path(&dialog.GetResult().map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

fn current_user_sid() -> io::Result<String> {
    unsafe {
        let mut raw_token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token)
            .map_err(io::Error::other)?;
        let token = OwnedHandle::from_raw_handle(raw_token.0);
        let mut needed = 0;
        let _ = GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenUser,
            None,
            0,
            &mut needed,
        );
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        // usize storage guarantees TOKEN_USER alignment on both supported architectures.
        let mut buffer =
            vec![0usize; (needed as usize + size_of::<usize>() - 1) / size_of::<usize>()];
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .map_err(io::Error::other)?;
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        let mut value = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut value).map_err(io::Error::other)?;
        let sid = value.to_string().map_err(io::Error::other);
        let _ = LocalFree(HLOCAL(value.0.cast()));
        sid
    }
}

fn current_logon_sid() -> io::Result<Option<String>> {
    unsafe {
        let mut raw_token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token)
            .map_err(io::Error::other)?;
        let token = OwnedHandle::from_raw_handle(raw_token.0);
        let mut needed = 0;
        let _ = GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenGroups,
            None,
            0,
            &mut needed,
        );
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer =
            vec![0usize; (needed as usize + size_of::<usize>() - 1) / size_of::<usize>()];
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenGroups,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .map_err(io::Error::other)?;
        let groups = &*(buffer.as_ptr().cast::<TOKEN_GROUPS>());
        for group in std::slice::from_raw_parts(groups.Groups.as_ptr(), groups.GroupCount as usize)
        {
            if group.Attributes & 0xc0000000 == 0xc0000000 {
                let mut value = PWSTR::null();
                ConvertSidToStringSidW(group.Sid, &mut value).map_err(io::Error::other)?;
                let sid = value.to_string().map_err(io::Error::other);
                let _ = LocalFree(HLOCAL(value.0.cast()));
                return sid.map(Some);
            }
        }
        Ok(None)
    }
}

struct PipeSecurity(PSECURITY_DESCRIPTOR);
impl PipeSecurity {
    fn new(sid: &str) -> io::Result<Self> {
        // Restrict access to this user, SYSTEM, and this user's authentication session.
        // The logon SID also permits same-user restricted tokens used by sandboxes,
        // without granting access to arbitrary restricted processes or other users.
        let logon = current_logon_sid()?
            .map(|value| format!("(A;;GA;;;{value})"))
            .unwrap_or_default();
        let sddl = wide(format!("D:P(A;;GA;;;SY)(A;;GA;;;{sid}){logon}"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                1,
                &mut descriptor,
                None,
            )
            .map_err(io::Error::other)?;
        }
        Ok(Self(descriptor))
    }
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}
impl Drop for PipeSecurity {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(HLOCAL(self.0.0));
        }
    }
}

fn instance_names(sid: &str) -> (Vec<u16>, Vec<u16>) {
    (
        wide(format!(r"\\.\pipe\PhotoViewer.Rust.{sid}.v1")),
        wide(format!(r"Local\PhotoViewer.Rust.{sid}.v1")),
    )
}

fn encode_paths(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    if paths.len() > MAX_PATHS {
        return Err(io::Error::other("Too many paths"));
    }
    let mut packet = Vec::with_capacity(4096);
    packet.extend_from_slice(&(paths.len() as u32).to_le_bytes());
    for path in paths {
        let value: Vec<u16> = path.as_os_str().encode_wide().collect();
        packet.extend_from_slice(&(value.len() as u32).to_le_bytes());
        for c in value {
            packet.extend_from_slice(&c.to_le_bytes());
        }
        if packet.len() > MAX_PACKET {
            return Err(io::Error::other("Paths exceed IPC limit"));
        }
    }
    Ok(packet)
}

fn decode_paths(mut bytes: &[u8]) -> io::Result<Vec<PathBuf>> {
    fn take_u32(bytes: &mut &[u8]) -> io::Result<u32> {
        if bytes.len() < 4 {
            return Err(io::Error::other("Truncated path packet"));
        }
        let value = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        *bytes = &bytes[4..];
        Ok(value)
    }
    let count = take_u32(&mut bytes)? as usize;
    if count > MAX_PATHS {
        return Err(io::Error::other("Too many paths"));
    }
    let mut paths = Vec::with_capacity(count);
    for _ in 0..count {
        let length = take_u32(&mut bytes)? as usize;
        let size = length
            .checked_mul(2)
            .ok_or_else(|| io::Error::other("Invalid path size"))?;
        if size > bytes.len() {
            return Err(io::Error::other("Truncated UTF-16 path"));
        }
        let chars: Vec<u16> = bytes[..size]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if chars.contains(&0) {
            return Err(io::Error::other("Embedded NUL in path"));
        }
        paths.push(PathBuf::from(OsString::from_wide(&chars)));
        bytes = &bytes[size..];
    }
    if !bytes.is_empty() {
        return Err(io::Error::other("Trailing path data"));
    }
    Ok(paths)
}

/// Send Explorer opens to the existing viewer. No existing process means false.
/// UTF-16 payloads preserve Windows filenames without lossy string conversions.
pub fn try_forward(paths: &[PathBuf]) -> bool {
    let Ok(sid) = current_user_sid() else {
        return false;
    };
    let (pipe_name, mutex_name) = instance_names(&sid);
    let Ok(packet) = encode_paths(paths) else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_millis(700);
    loop {
        unsafe {
            if let Ok(handle) = CreateFileW(
                PCWSTR(pipe_name.as_ptr()),
                0xc0000000,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) {
                let mut file = std::fs::File::from_raw_handle(handle.0);
                let mut pid = 0;
                if GetNamedPipeServerProcessId(handle, &mut pid).is_ok() {
                    let _ = AllowSetForegroundWindow(pid);
                }
                if file
                    .write_all(&(packet.len() as u32).to_le_bytes())
                    .is_err()
                    || file.write_all(&packet).is_err()
                {
                    return false;
                }
                let mut ack = [0u8];
                return file.read_exact(&mut ack).is_ok() && ack[0] == 1;
            }
            // A missing pipe is the common initial launch; avoid a startup delay.
            let error = GetLastError().0;
            if error != 231 && error != 5 {
                // The first process may have reserved its mutex a few milliseconds
                // before its pipe is ready. Avoid two windows during rapid launches.
                let Ok(mutex) = OpenMutexW(MUTEX_MODIFY_STATE, false, PCWSTR(mutex_name.as_ptr()))
                else {
                    return false;
                };
                let _mutex = OwnedHandle::from_raw_handle(mutex.0);
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let _ = WaitNamedPipeW(PCWSTR(pipe_name.as_ptr()), 100);
        }
    }
}

/// Reserve the per-user instance and service file-open messages off the UI thread.
/// Keep the receiver alive for the lifetime of the viewer. An empty list activates it.
pub fn start_instance(tx: Sender<Vec<PathBuf>>) -> io::Result<()> {
    let sid = current_user_sid()?;
    let (pipe_name, mutex_name) = instance_names(&sid);
    let security = PipeSecurity::new(&sid)?;
    let attributes = security.attributes();
    unsafe {
        let mutex = CreateMutexW(Some(&attributes), false, PCWSTR(mutex_name.as_ptr()))
            .map_err(|e| io::Error::other(format!("Could not reserve the viewer instance: {e}")))?;
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        let mutex = OwnedHandle::from_raw_handle(mutex.0);
        if already_running {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Photo Desk is already running",
            ));
        }
        let handle = CreateNamedPipeW(
            PCWSTR(pipe_name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            Some(&attributes),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let pipe = OwnedHandle::from_raw_handle(handle.0);
        std::thread::Builder::new()
            .name("explorer-open".into())
            .spawn(move || {
                let _mutex = mutex;
                let mut file = std::fs::File::from(pipe);
                loop {
                    let handle = HANDLE(file.as_raw_handle());
                    let connected = ConnectNamedPipe(handle, None).is_ok()
                        || GetLastError() == ERROR_PIPE_CONNECTED;
                    if !connected {
                        break;
                    }
                    let mut size = [0u8; 4];
                    let mut accepted = false;
                    let mut receiver_closed = false;
                    if file.read_exact(&mut size).is_ok() {
                        let size = u32::from_le_bytes(size) as usize;
                        if (4..=MAX_PACKET).contains(&size) {
                            let mut packet = vec![0u8; size];
                            if file.read_exact(&mut packet).is_ok() {
                                if let Ok(paths) = decode_paths(&packet) {
                                    accepted = tx.send(paths).is_ok();
                                    receiver_closed = !accepted;
                                }
                            }
                        }
                    }
                    let _ = file.write_all(&[u8::from(accepted)]);
                    let _ = FlushFileBuffers(handle);
                    let _ = DisconnectNamedPipe(handle);
                    if receiver_closed {
                        break;
                    }
                }
            })?;
    }
    Ok(())
}

fn registration_values(executable: &Path) -> Vec<(String, String, u32, Vec<u8>)> {
    fn text(value: &str) -> Vec<u8> {
        value
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }
    let mut values = vec![];
    let icon = format!("\"{}\",0", executable.display());
    let prog = format!(r"Software\Classes\{PROG_ID}");
    let mut add = |path: String, name: &str, value: &str| {
        values.push((path, name.into(), REG_SZ.0, text(value)))
    };
    for path in [CAPABILITIES.to_string(), format!(r"{prog}\Application")] {
        add(path.clone(), "ApplicationName", "Photo Desk");
        add(
            path.clone(),
            "ApplicationDescription",
            "A fast image viewer for photographs and camera RAW files.",
        );
        add(path, "ApplicationIcon", &icon);
    }
    add(prog.clone(), "", "Photo Desk image");
    add(prog.clone(), "FriendlyTypeName", "Photo Desk image");
    add(format!(r"{prog}\DefaultIcon"), "", &icon);
    add(format!(r"{prog}\shell"), "", "open");
    add(format!(r"{prog}\shell\open"), "", "Open with Photo Desk");
    add(
        format!(r"{prog}\shell\open\command"),
        "",
        &format!("\"{}\" \"%1\"", executable.display()),
    );
    for extension in EXTENSIONS {
        add(
            format!(r"{CAPABILITIES}\FileAssociations"),
            &format!(".{extension}"),
            PROG_ID,
        );
    }
    add(
        r"Software\RegisteredApplications".into(),
        REGISTERED_NAME,
        CAPABILITIES,
    );
    // Right-click → "Open in new Photo Desk window" for every supported type,
    // whichever app opens it on double-click (classic menu on Windows 11).
    for extension in EXTENSIONS {
        let verb = format!(r"Software\Classes\SystemFileAssociations\.{extension}\shell\{NEW_WINDOW_VERB}");
        add(verb.clone(), "", "Open in new Photo Desk window");
        add(verb.clone(), "Icon", &icon);
        add(
            format!(r"{verb}\command"),
            "",
            &format!("\"{}\" --new-window \"%1\"", executable.display()),
        );
    }
    for extension in EXTENSIONS {
        values.push((
            format!(r"Software\Classes\.{extension}\OpenWithProgids"),
            PROG_ID.into(),
            REG_NONE.0,
            vec![],
        ));
    }
    values
}

/// Register only this user's Open With capabilities. Windows retains default choices.
pub fn register_default_viewer() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    unsafe {
        for (path, name, kind, data) in registration_values(&executable) {
            let path = wide(path);
            let name = wide(name);
            let mut key = HKEY::default();
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
            .ok()
            .map_err(|e| e.to_string())?;
            let result = RegSetValueExW(
                key,
                PCWSTR(name.as_ptr()),
                0,
                windows::Win32::System::Registry::REG_VALUE_TYPE(kind),
                Some(&data),
            );
            let _ = RegCloseKey(key);
            result.ok().map_err(|e| e.to_string())?;
        }
        // Deliver the upgrade notification before returning so Explorer does
        // not keep a cached command pointing at an old entry.
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None);
    }
    Ok(())
}

/// What takes back `registration_values`: keys with all that is in them, and
/// single values (with a name) where a key is not this app's alone.
fn registration_removals() -> Vec<(String, Option<&'static str>)> {
    let mut removals = vec![
        (r"Software\RegisteredApplications".to_string(), Some(REGISTERED_NAME)),
        (CAPABILITIES.to_string(), None),
        (format!(r"Software\Classes\{PROG_ID}"), None),
    ];
    for extension in EXTENSIONS {
        removals.push((format!(r"Software\Classes\SystemFileAssociations\.{extension}\shell\{NEW_WINDOW_VERB}"), None));
        removals.push((format!(r"Software\Classes\.{extension}\OpenWithProgids"), Some(PROG_ID)));
    }
    removals
}

/// Take back this user's Open With entries, for the uninstaller. Entries of
/// another copy of the app, for instance from the zip, stay.
pub fn unregister_default_viewer() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    if !registered_open_command().is_some_and(|command| opens(&command, &executable)) {
        return Ok(());
    }
    let mut result = Ok(());
    for (path, name) in registration_removals() {
        let path = wide(path);
        let path = PCWSTR(path.as_ptr());
        let status = match name {
            Some(name) => {
                let name = wide(name);
                unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path, PCWSTR(name.as_ptr())) }
            }
            None => unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path) },
        };
        if status != ERROR_FILE_NOT_FOUND {
            result = result.and(status.ok().map_err(|e| e.to_string()));
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None) };
    result
}
fn opens(command: &str, executable: &Path) -> bool {
    command_target(command).to_lowercase() == executable.to_string_lossy().to_lowercase()
}

/// The command Explorer runs for this app's file type, when one is registered.
fn registered_open_command() -> Option<String> {
    read_default_value(&format!(r"Software\Classes\{PROG_ID}\shell\open\command"))
}
/// The command of the "Open in new window" entry for `.jpg`, when registered.
fn registered_new_window_command() -> Option<String> {
    read_default_value(&format!(
        r"Software\Classes\SystemFileAssociations\.jpg\shell\{NEW_WINDOW_VERB}\command"
    ))
}
/// A key's default string value under HKEY_CURRENT_USER.
fn read_default_value(subkey: &str) -> Option<String> {
    let key = wide(subkey);
    let mut buffer = vec![0u16; 4096];
    let mut size = (buffer.len() * 2) as u32;
    let flags = REG_ROUTINE_FLAGS(RRF_RT_REG_SZ.0 | RRF_RT_REG_EXPAND_SZ.0 | RRF_NOEXPAND.0);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR::null(),
            flags,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.ok().is_err() {
        return None;
    }
    let length = (size as usize / 2).min(buffer.len());
    Some(
        String::from_utf16_lossy(&buffer[..length])
            .trim_end_matches('\0')
            .to_owned(),
    )
}

fn command_target(command: &str) -> &str {
    let command = command.trim();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        None => command.split_whitespace().next().unwrap_or_default(),
    }
}

/// True when Explorer's open command no longer reaches a native Photo Desk:
/// a script or batch launcher (console programs that
/// flash a terminal window), an executable that was moved or deleted, or one
/// still under the name the app had before ("Photo viewer.exe").
fn registration_is_stale(command: &str, exists: impl Fn(&Path) -> bool) -> bool {
    let target = command_target(command);
    let name = Path::new(target)
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let launcher = [
        "python.exe",
        "pythonw.exe",
        "py.exe",
        "pyw.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "wscript.exe",
        "cscript.exe",
    ]
    .contains(&name.as_str())
        || [".cmd", ".bat", ".vbs", ".ps1", ".py", ".pyw"]
            .iter()
            .any(|suffix| name.ends_with(suffix));
    launcher || name == OLD_EXECUTABLE || target.is_empty() || !exists(Path::new(target))
}

/// Repair an existing Explorer registration that still opens photos through a
/// retired launcher. This never creates a registration the user did not set up,
/// and leaves Windows' default-app choices untouched.
pub fn refresh_stale_registration() {
    if let Some(command) = registered_open_command() {
        // Also adds the right-click "Open in new window" entry to a registration
        // made before it existed.
        let new_window_missing = registered_new_window_command()
            .is_none_or(|verb| registration_is_stale(&verb, Path::exists));
        if registration_is_stale(&command, Path::exists) || new_window_missing {
            let _ = register_default_viewer();
        }
    }
}

/// Whether Ctrl is held right now. Explorer starts the viewer the same way for
/// a double-click and a Ctrl+double-click, so this is how the two are told apart.
pub fn control_key_down() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    const VK_CONTROL: i32 = 0x11;
    (unsafe { GetAsyncKeyState(VK_CONTROL) } as u16 & 0x8000) != 0
}

/// Whether a physical screen point lies on a currently connected monitor.
/// Windows counts them alike for every window, whatever its scale.
pub fn point_on_monitor(x: f32, y: f32, _scale: f32) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    let point = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_invalid()
}

pub fn open_default_apps() -> Result<(), String> {
    unsafe {
        let result = ShellExecuteW(
            None,
            w!("open"),
            // `REGISTERED_NAME`, the key from before the rename. Windows shows
            // ApplicationName ("Photo Desk"); renaming the key would cut off
            // existing registrations and default-app choices.
            w!("ms-settings:defaultapps?registeredAppUser=Photo%20viewer"),
            None,
            None,
            SW_SHOWNORMAL,
        );
        if result.0 as usize <= 32 {
            Err(crate::lang::t("error.default_apps").into())
        } else {
            Ok(())
        }
    }
}

/// A message on its own, for when there is no window to show it in.
pub fn show_error(message: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::PCWSTR,
    };
    let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Photo Desk".encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Open Explorer with `path` selected.
pub fn show_in_folder(path: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg("/select,").arg(path).spawn();
}

/// Open a folder in Explorer.
pub fn open_in_file_manager(folder: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg(folder).spawn();
}

/// Windows' own font for menus and dialogs.
pub fn interface_font() -> io::Result<Vec<u8>> {
    std::fs::read("C:/Windows/Fonts/segoeui.ttf")
}

/// A file from the web, through Windows' own connection settings.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    use crate::tiles::USER_AGENT;
    use windows::Win32::Networking::WinInet::*;
    use windows::core::HSTRING;
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = InternetCloseHandle(self.0);
                }
            }
        }
    }
    unsafe {
        let session = Handle(InternetOpenW(
            &HSTRING::from(USER_AGENT),
            INTERNET_OPEN_TYPE_PRECONFIG.0,
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(windows::core::Error::from_win32().message());
        }
        let timeout: u32 = 15_000;
        for option in [INTERNET_OPTION_CONNECT_TIMEOUT, INTERNET_OPTION_RECEIVE_TIMEOUT] {
            let _ = InternetSetOptionW(
                Some(session.0),
                option,
                Some(&timeout as *const u32 as *const core::ffi::c_void),
                4,
            );
        }
        // The app keeps its own cache; Windows' cache and cookies stay out of it.
        let flags = INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_NO_COOKIES | INTERNET_FLAG_NO_UI | INTERNET_FLAG_KEEP_CONNECTION;
        let request = Handle(InternetOpenUrlW(session.0, &HSTRING::from(url), None, flags, 0));
        if request.0.is_null() {
            return Err(windows::core::Error::from_win32().message());
        }
        let mut status: u32 = 0;
        let mut length: u32 = 4;
        HttpQueryInfoW(
            request.0,
            HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut length,
            None,
        )
        .map_err(|e| e.message())?;
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let mut bytes = Vec::new();
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            InternetReadFile(request.0, buffer.as_mut_ptr() as *mut core::ffi::c_void, buffer.len() as u32, &mut read)
                .map_err(|e| e.message())?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read as usize]);
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("tile too large".into());
            }
        }
        Ok(bytes)
    }
}

/// Lets what is read through `file` wait for what other programs read.
pub fn low_disk_priority(file: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow,
        SetFileInformationByHandle,
    };
    let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
    // SAFETY: the handle is the open file's own, and the information is the
    // structure the class names, with its size.
    let _ = unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileIoPriorityHintInfo,
            std::ptr::from_ref(&hint).cast(),
            std::mem::size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
        )
    };
}

/// Lowers the calling thread below normal priority: the window's thread
/// comes first.
pub fn below_normal() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: it changes only the calling thread's own priority, through a
    // pseudo handle that needs no closing.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Puts the calling thread in Windows' background mode: the smallest share
/// of the processor, and of the disk too, so that the photos the user opens
/// are read first. A thread that cannot be lowered works all the same.
pub fn in_background() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    // SAFETY: it changes only the calling thread's own priority, through a
    // pseudo handle that needs no closing.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

/// Opens a file, new if there is none, so that nothing else can open it
/// while it is open.
pub fn open_alone(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(path)
}

/// What a person reads about an error with a file. Windows has its texts in
/// the user's language.
pub fn reason(error: &io::Error) -> String {
    error.to_string()
}

/// Puts `replacement` in the place of the photo `destination`, which keeps
/// its creation time, attributes, and permissions.
pub fn replace_existing(destination: &Path, replacement: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{
        REPLACE_FILE_FLAGS, REPLACEFILE_IGNORE_MERGE_ERRORS, REPLACEFILE_WRITE_THROUGH, ReplaceFileW,
    };
    use windows::core::PCWSTR;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let (target, source) = (wide(destination), wide(replacement));
    let flags = REPLACE_FILE_FLAGS(REPLACEFILE_WRITE_THROUGH.0 | REPLACEFILE_IGNORE_MERGE_ERRORS.0);
    // A decoder may briefly hold the photo open; retry before giving up.
    let mut last = None;
    for attempt in 0..6 {
        match unsafe {
            ReplaceFileW(PCWSTR(target.as_ptr()), PCWSTR(source.as_ptr()), PCWSTR::null(), flags, None, None)
        } {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
    }
    Err(io::Error::other(
        last.map_or_else(|| "Replace failed".to_string(), |e| e.to_string()),
    ))
}

fn win32(result: windows::core::Result<()>) -> io::Result<()> {
    result.map_err(|error| match error.code().0 as u32 {
        // HRESULT_FROM_WIN32: the Win32 code is the low word.
        code if code & 0xFFFF_0000 == 0x8007_0000 => io::Error::from_raw_os_error((code & 0xFFFF) as i32),
        _ => io::Error::other(error.message()),
    })
}

/// `std::fs::copy` would replace an existing file; this fails instead, and
/// keeps the file's modified date and attributes.
pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::CopyFileW;
    use windows::core::PCWSTR;
    let (from, to) = (wide(from), wide(to));
    win32(unsafe { CopyFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), windows::Win32::Foundation::BOOL(1)) })
}
/// `std::fs::rename` would replace an existing file and cannot cross drives.
pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    use windows::core::PCWSTR;
    let (from, to) = (wide(from), wide(to));
    win32(unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) })
}
/// Whether a file can be moved away shows when it is tried.
pub fn can_leave(_file: &Path) -> bool {
    true
}
/// Deletes a file this app has made.
pub fn discard(file: &Path) -> io::Result<()> {
    std::fs::remove_file(file)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

pub fn counter() -> i64 {
    let mut value = 0;
    unsafe {
        QueryPerformanceCounter(&mut value);
    }
    value
}
/// How far `counter` gets in a second.
pub fn counter_frequency() -> i64 {
    let mut frequency = 0;
    unsafe {
        QueryPerformanceFrequency(&mut frequency);
    }
    frequency
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_packet_round_trips_unicode_and_empty_activation() {
        let paths = vec![
            PathBuf::from(r"C:\Photos\夏 vacation\résumé.nef"),
            PathBuf::from(r"D:\a b\photo.jpg"),
        ];
        assert_eq!(decode_paths(&encode_paths(&paths).unwrap()).unwrap(), paths);
        assert_eq!(
            decode_paths(&encode_paths(&[]).unwrap()).unwrap(),
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn malformed_packets_do_not_allocate_unbounded_paths() {
        assert!(decode_paths(&u32::MAX.to_le_bytes()).is_err());
        assert!(decode_paths(&[1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]).is_err());
        assert!(decode_paths(&[0, 0, 0, 0, 1]).is_err());
    }

    #[test]
    fn stale_registration_detects_console_launchers_and_missing_executables() {
        let present = |path: &Path| {
            path == Path::new(r"C:\Photo Desk\Photo Desk.exe")
                || path == Path::new(r"D:\Tools\Photo Desk.exe")
                || path == Path::new(r"C:\Photo viewer\Photo viewer.exe")
        };
        assert!(!registration_is_stale(
            r#""C:\Photo Desk\Photo Desk.exe" "%1""#,
            present
        ));
        assert!(!registration_is_stale(
            r#""D:\Tools\Photo Desk.exe" "%1""#,
            present
        ));
        for stale in [
            r#""C:\Viewer\.venv\Scripts\python.exe" "C:\Viewer\main.py" "%1""#,
            r#""C:\Viewer\.venv\Scripts\pythonw.exe" "C:\Viewer\main.py" "%1""#,
            r#""C:\Viewer\run.cmd" "%1""#,
            r#"wscript.exe "C:\Viewer\Photo Desk.vbs" "%1""#,
            r#""D:\Moved away\Photo Desk.exe" "%1""#,
            // The program under its old name, even where it is still there.
            r#""C:\Photo viewer\Photo viewer.exe" "%1""#,
            "",
        ] {
            assert!(registration_is_stale(stale, present), "{stale}");
        }
        assert_eq!(command_target(r#""C:\a b\c.exe" "%1""#), r"C:\a b\c.exe");
        assert_eq!(command_target(r#"C:\ab\c.exe "%1""#), r"C:\ab\c.exe");
    }

    #[test]
    fn every_type_gets_an_open_in_new_window_entry() {
        let values = registration_values(Path::new(r"C:\Photo Desk\Photo Desk.exe"));
        let text = |bytes: &[u8]| {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        };
        for extension in ["jpg", "nef", "heic", "png"] {
            let command = values
                .iter()
                .find(|(key, name, _, _)| {
                    key == &format!(
                        r"Software\Classes\SystemFileAssociations\.{extension}\shell\{NEW_WINDOW_VERB}\command"
                    ) && name.is_empty()
                })
                .unwrap_or_else(|| panic!("{extension} has no new-window entry"));
            assert_eq!(
                text(&command.3),
                "\"C:\\Photo Desk\\Photo Desk.exe\" --new-window \"%1\""
            );
        }
    }

    #[test]
    fn all_that_is_registered_can_be_taken_back() {
        let removals = registration_removals();
        for (key, name, _, _) in registration_values(Path::new(r"C:\Photo Desk\Photo Desk.exe")) {
            assert!(
                removals.iter().any(|(path, value)| match value {
                    Some(value) => *path == key && *value == name,
                    None => key == *path || key.starts_with(&format!(r"{path}\")),
                }),
                "{key} {name} stays"
            );
        }
        assert!(opens(r#""C:\Apps\Photo Desk.exe" "%1""#, Path::new(r"c:\apps\Photo Desk.exe")));
        assert!(!opens(r#""D:\Zip\Photo Desk.exe" "%1""#, Path::new(r"C:\Apps\Photo Desk.exe")));
    }

    #[test]
    fn registration_keeps_user_choices_and_quotes_the_gui_executable() {
        let values = registration_values(Path::new(r"C:\Photo Desk\Photo Desk.exe"));
        assert!(
            !values
                .iter()
                .any(|(key, _, _, _)| key.contains("UserChoice"))
        );
        assert!(
            values
                .iter()
                .all(|(key, _, _, _)| !key.starts_with(r"Software\Classes\.jpg\shell"))
        );
        let command = values
            .iter()
            .find(|(key, name, _, _)| key.ends_with(r"shell\open\command") && name.is_empty())
            .unwrap();
        let encoded: Vec<u16> = command
            .3
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(
            String::from_utf16_lossy(&encoded[..encoded.len() - 1]),
            "\"C:\\Photo Desk\\Photo Desk.exe\" \"%1\""
        );
    }
}
