//! What the app asks of macOS: its panels for files, the Finder, the title
//! bar, the web, and photos opened from outside. The menu bar has a file of
//! its own.

use super::unix::{self, MadeDefault};
use crate::lang::t;
use crate::library::{OTHER_EXTENSIONS, RAW_EXTENSIONS};
use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Imp, NSObjectProtocol, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSApplication, NSApplicationTerminateReply, NSApplicationWillFinishLaunchingNotification, NSColor, NSColorSpace, NSModalResponse,
    NSModalResponseCancel, NSModalResponseOK, NSOpenPanel, NSRequestUserAttentionType, NSSavePanel, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGError, CGGetDisplaysWithPoint};
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSNotification, NSNotificationCenter, NSNumber, NSString, NSURL,
    NSURLIsPackageKey, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
};
use objc2_uniform_type_identifiers::UTType;
use std::cell::Cell;
use std::ffi::c_int;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Keeps a new window out of sight until it has drawn, which eframe does by
/// itself on a Mac.
pub struct StartupCloak;
impl StartupCloak {
    pub fn begin() -> Option<Self> {
        None
    }
}

/// How many lines one step of the mouse wheel scrolls. macOS makes the steps
/// larger the faster the wheel turns, so one step is little more than a line.
pub fn wheel_scroll_lines() -> f32 {
    1.2
}

/// Give the window's title bar this background, so it reads as part of the
/// app. The title follows the window's light or dark appearance, which egui
/// sets. `None` while there is no window yet (ask again).
pub fn tint_title_bar(background: [u8; 3], _text: [u8; 3]) -> Option<bool> {
    tint(app_windows()?.first()?, background);
    Some(true)
}
/// The same for the other windows of the app (the location editor's).
/// `None` while there is none.
pub fn tint_other_title_bars(background: [u8; 3], _text: [u8; 3]) -> Option<bool> {
    let windows = app_windows()?;
    let (_, others) = windows.split_first()?;
    others.iter().for_each(|window| tint(window, background));
    (!others.is_empty()).then_some(true)
}
fn tint(window: &NSWindow, background: [u8; 3]) {
    // What the app draws is sRGB. Unless told so, macOS shows the values as
    // they are, and too strong on a screen that can do more.
    window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
    let [r, g, b] = background.map(|channel| f64::from(channel) / 255.);
    window.setTitlebarAppearsTransparent(true);
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.)));
}
/// The windows the window toolkit made, the first one first. `None` outside
/// the main thread, where windows may not be touched.
fn app_windows() -> Option<Vec<Retained<NSWindow>>> {
    let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
    // A window's own class has another name: one that macOS derives from this
    // while something about the window is observed.
    let made = AnyClass::get(c"WinitWindow")?;
    let mut windows: Vec<_> = windows
        .iter()
        .filter(|window| window.styleMask().contains(NSWindowStyleMask::Titled) && window.isKindOfClass(made))
        .collect();
    windows.sort_by_key(|window| window.windowNumber());
    Some(windows)
}

/// Shows a panel and gives back the chosen files or folders; an empty list
/// when it was cancelled. It hangs on the window it belongs to: so it opens
/// on the same display, and the keyboard returns there afterwards.
fn ask(panel: &NSSavePanel, chosen: impl FnOnce() -> Vec<Retained<NSURL>>) -> Vec<PathBuf> {
    let app = NSApplication::sharedApplication(panel.mtm());
    let answer = match window_for_a_panel(&app) {
        Some(window) => {
            let (answer, stopped) = (Rc::new(Cell::new(NSModalResponseCancel)), app.clone());
            let given = answer.clone();
            let closed = RcBlock::new(move |response: NSModalResponse| {
                given.set(response);
                stopped.stopModal();
            });
            panel.beginSheetModalForWindow_completionHandler(&window, &closed);
            // Until it is closed nothing else in the program takes a click.
            app.runModalForWindow(&window);
            answer.get()
        }
        None => panel.runModal(),
    };
    if answer != NSModalResponseOK {
        return Vec::new();
    }
    chosen().iter().filter_map(|url| url.to_file_path()).collect()
}
/// The window in front, or else the main one, unless it is out of sight or
/// has such a panel already.
fn window_for_a_panel(app: &NSApplication) -> Option<Retained<NSWindow>> {
    let windows = app_windows()?;
    let front = app.keyWindow().filter(|front| windows.contains(front)).or_else(|| windows.first().cloned())?;
    (front.isVisible() && !front.isMiniaturized() && front.attachedSheet().is_none()).then_some(front)
}
fn main_thread() -> Result<MainThreadMarker, String> {
    MainThreadMarker::new().ok_or_else(|| "Panels belong to the main thread".into())
}
fn types(extensions: impl Iterator<Item = &'static &'static str>) -> Retained<NSArray<UTType>> {
    let types: Vec<_> = extensions.filter_map(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension))).collect();
    NSArray::from_retained_slice(&types)
}
/// macOS remembers the last folder for each of these names.
fn remember(panel: &NSSavePanel, name: &str) {
    panel.setIdentifier(Some(&NSString::from_str(name)));
}

/// The Mac's panel for one or more photos. Cancelling returns an empty list.
pub fn open_files() -> Result<Vec<PathBuf>, String> {
    let panel = NSOpenPanel::openPanel(main_thread()?);
    remember(&panel, "open");
    panel.setMessage(Some(&NSString::from_str(t("dialog.open_photos"))));
    panel.setAllowsMultipleSelection(true);
    panel.setAllowedContentTypes(&types(RAW_EXTENSIONS.iter().chain(OTHER_EXTENSIONS)));
    Ok(ask(&panel, || panel.URLs().to_vec()))
}

pub fn open_folder() -> Result<Option<PathBuf>, String> {
    pick_folder(t("dialog.open_folder"), None, "open")
}
/// Where to copy or move photos; `button` names the panel's button. It starts
/// where the last one went, apart from Open folder. `None` when cancelled.
pub fn destination_folder(title: &str, button: &str) -> Result<Option<PathBuf>, String> {
    pick_folder(title, Some(button), "destination")
}
fn pick_folder(title: &str, button: Option<&str>, remembered: &str) -> Result<Option<PathBuf>, String> {
    let panel = NSOpenPanel::openPanel(main_thread()?);
    remember(&panel, remembered);
    panel.setMessage(Some(&NSString::from_str(title)));
    if let Some(button) = button {
        panel.setPrompt(Some(&NSString::from_str(button)));
        panel.setCanCreateDirectories(true);
    }
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    Ok(ask(&panel, || panel.URLs().to_vec()).pop())
}

pub fn save_csv_path() -> Result<Option<PathBuf>, String> {
    save_path(t("dialog.export_reviews"), "photo-reviews.csv", &["csv"])
}
/// Where to save a settings or presets file. `None` when cancelled.
pub fn save_json_path(title: &str, file_name: &str) -> Result<Option<PathBuf>, String> {
    save_path(title, file_name, &["json"])
}
fn save_path(title: &str, file_name: &str, extension: &'static [&'static str]) -> Result<Option<PathBuf>, String> {
    let panel = NSSavePanel::savePanel(main_thread()?);
    remember(&panel, "export");
    panel.setMessage(Some(&NSString::from_str(title)));
    panel.setNameFieldStringValue(&NSString::from_str(file_name));
    panel.setAllowedContentTypes(&types(extension.iter()));
    panel.setExtensionHidden(false);
    Ok(ask(&panel, || panel.URL().into_iter().collect()).pop())
}
/// A settings or presets file to read. `None` when cancelled.
pub fn open_json_path(title: &str) -> Result<Option<PathBuf>, String> {
    let panel = NSOpenPanel::openPanel(main_thread()?);
    remember(&panel, "export");
    panel.setMessage(Some(&NSString::from_str(title)));
    panel.setAllowedContentTypes(&types(["json"].iter()));
    Ok(ask(&panel, || panel.URLs().to_vec()).pop())
}

/// A message on its own, for when there is no window to show it in.
pub fn show_error(message: &str) {
    eprintln!("{message}");
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    #[allow(deprecated)]
    NSApplication::sharedApplication(main_thread).activateIgnoringOtherApps(true);
    let alert = NSAlert::new(main_thread);
    alert.setAlertStyle(NSAlertStyle::Critical);
    alert.setMessageText(&NSString::from_str("Photo Desk"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

/// Show `path` in the Finder, selected.
pub fn show_in_folder(path: &Path) {
    if let Some(url) = NSURL::from_file_path(path) {
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
}
/// Open a folder in the Finder.
pub fn open_in_file_manager(folder: &Path) {
    if let Some(url) = NSURL::from_directory_path(folder) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// The kinds of file the button in the preferences is about: what cameras and
/// phones save, and the RAW kinds in `raw`. Not everything the app can open,
/// because macOS asks about each kind by itself.
fn everyday_kinds(raw: &[String]) -> Vec<Retained<UTType>> {
    let mut kinds: Vec<Retained<UTType>> = Vec::new();
    for ending in ["jpg", "heic", "png", "tif"].into_iter().chain(raw.iter().map(String::as_str)) {
        let kind = UTType::typeWithFilenameExtension(&NSString::from_str(ending));
        // One without a name of its own stands for an ending nobody declared.
        if let Some(kind) = kind.filter(|kind| !kind.isDynamic() && !kinds.contains(kind)) {
            kinds.push(kind);
        }
    }
    kinds
}
/// Whether an app in this place will still be there later: not on the disk
/// image it came on, nor where macOS puts a download that was never moved.
fn stays(app: &Path) -> bool {
    app.extension().is_some_and(|ending| ending == "app") && !app.starts_with("/Volumes") && !app.components().any(|part| part.as_os_str() == "AppTranslocation")
}
/// Makes the app the one that opens photos on a double-click, and says later
/// how it went. macOS asks the user about each kind of file.
pub fn become_default(raw: Vec<String>, report: impl FnOnce(MadeDefault) + Send + 'static) {
    let work = move || {
        autoreleasepool(|_| {
            let app = NSBundle::mainBundle().bundleURL();
            let Some(place) = app.to_file_path().filter(|place| stays(place)) else {
                return MadeDefault::WrongPlace;
            };
            let workspace = NSWorkspace::sharedWorkspace();
            let ours = |kind: &UTType| workspace.URLForApplicationToOpenContentType(kind).and_then(|url| url.to_file_path()).is_some_and(|other| other == place);
            let kinds = everyday_kinds(&raw);
            for kind in kinds.iter().filter(|kind| !ours(kind)) {
                let (tx, answered) = mpsc::channel();
                let done = RcBlock::new(move |_: *mut NSError| {
                    let _ = tx.send(());
                });
                workspace.setDefaultApplicationAtURL_toOpenContentType_completionHandler(&app, kind, Some(&done));
                // The question stays open for as long as the user likes.
                let _ = answered.recv();
            }
            match kinds.iter().filter(|kind| ours(kind)).count() {
                0 => MadeDefault::Failed,
                done => MadeDefault::Kinds(done, kinds.len()),
            }
        })
    };
    let _ = std::thread::Builder::new().name("default-app".into()).spawn(move || report(work()));
}

/// Whether the Finder shows this folder as if it were a file: an app, the
/// Photos library, and what else keeps its parts in a folder. Nobody expects
/// a program to go into one, and changing a photo in there could harm it.
pub fn looks_like_a_file(folder: &Path) -> bool {
    // All of them have an ending; other folders are not asked about.
    if folder.extension().is_none() {
        return false;
    }
    autoreleasepool(|_| {
        let Some(url) = NSURL::from_directory_path(folder) else {
            return false;
        };
        let mut value: Option<Retained<AnyObject>> = None;
        // SAFETY: `value` takes an object or stays empty.
        let known = unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsPackageKey) };
        known.is_ok() && value.and_then(|value| value.downcast::<NSNumber>().ok()).is_some_and(|value| value.boolValue())
    })
}

/// The font of the Mac's own windows and menus.
pub fn interface_font() -> io::Result<Vec<u8>> {
    std::fs::read("/System/Library/Fonts/SFNS.ttf")
}

/// A file from the web, through the Mac's own connection settings.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    download_within(url, 4 * 1024 * 1024, Duration::from_secs(15))
}
/// Gives up when nothing arrives for as long as `patience`, and in any case
/// after twice that.
fn download_within(url: &str, limit: usize, patience: Duration) -> Result<Vec<u8>, String> {
    autoreleasepool(|_| {
        let address = NSURL::URLWithString(&NSString::from_str(url)).ok_or("Not an address")?;
        let request = NSMutableURLRequest::requestWithURL(&address);
        request.setTimeoutInterval(patience.as_secs_f64());
        request.setValue_forHTTPHeaderField(Some(&NSString::from_str(crate::tiles::USER_AGENT)), &NSString::from_str("User-Agent"));
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
            // SAFETY: macOS hands over objects that live through this call, or null.
            let (data, response, error) = unsafe { (data.as_ref(), response.as_ref(), error.as_ref()) };
            let status = response.and_then(|response| response.downcast_ref::<NSHTTPURLResponse>()).map(|response| response.statusCode());
            let _ = tx.send(match (data, status, error) {
                (_, _, Some(error)) => Err(error.localizedDescription().to_string()),
                (Some(data), Some(200), _) if data.length() <= limit => Ok(data.to_vec()),
                (_, Some(200), _) => Err("The answer is too large".into()),
                (_, status, _) => Err(format!("HTTP {}", status.unwrap_or(0))),
            });
        });
        // SAFETY: the handler has the arguments this function asks for.
        let task = unsafe { web_session().dataTaskWithRequest_completionHandler(&request, &done) };
        task.resume();
        rx.recv_timeout(2 * patience).unwrap_or_else(|_| {
            task.cancel();
            Err("No answer in time".into())
        })
    })
}
/// One for the whole run, so that connections are used again. Nothing is kept
/// on disk, and no cookies.
fn web_session() -> &'static NSURLSession {
    struct Shared(Retained<NSURLSession>);
    // SAFETY: Apple states that a session may be used from any thread.
    unsafe impl Send for Shared {}
    unsafe impl Sync for Shared {}
    static SESSION: OnceLock<Shared> = OnceLock::new();
    let shared = SESSION.get_or_init(|| {
        let settings = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        settings.setHTTPShouldSetCookies(false);
        settings.setHTTPCookieStorage(None);
        settings.setURLCache(None);
        Shared(NSURLSession::sessionWithConfiguration(&settings))
    });
    &shared.0
}

/// The thread's class of work covers what it reads from the disk as well.
pub fn low_disk_priority(_file: &std::fs::File) {}
/// Lowers the calling thread below the window's: it goes first.
pub fn below_normal() {
    set_utility_class(0);
}
/// Less than that, for the thread that keeps the preparing going. Not the
/// Mac's lowest class: it would leave only the slow cores and stand still
/// while other programs are busy, though the app shows how far it is.
pub fn in_background() {
    set_utility_class(-15);
}
/// The class for long work with a progress, which gives way in processor
/// time and on the disk; `within` orders the threads inside it.
fn set_utility_class(within: c_int) {
    const QOS_CLASS_UTILITY: u32 = 0x11;
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(class: u32, within: c_int) -> c_int;
    }
    // SAFETY: changes only the calling thread; a refusal changes nothing.
    unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, within) };
}

/// Whether a place on the screen, in pixels as the window toolkit counts them
/// for a window of this `scale`, lies on a display that is connected now.
pub fn point_on_monitor(x: f32, y: f32, scale: f32) -> bool {
    let place = CGPoint { x: f64::from(x / scale), y: f64::from(y / scale) };
    let mut found = 0;
    // SAFETY: no list is asked for, only how many displays there are.
    let result = unsafe { CGGetDisplaysWithPoint(place, 0, std::ptr::null_mut(), &mut found) };
    result == CGError::Success && found > 0
}

/// Hands photos named on the command line to the window that is open. A start
/// without any may come from the Finder: then its photos arrive as an event,
/// and macOS itself has seen to it that only one copy runs.
pub fn try_forward(paths: &[PathBuf]) -> bool {
    !paths.is_empty() && unix::try_forward(paths)
}
/// Receives the photos that are opened later: from the Finder, and from
/// further starts on the command line.
pub fn start_instance(tx: Sender<Vec<PathBuf>>) -> io::Result<()> {
    listen_to_finder(tx.clone());
    match unix::start_instance(tx) {
        // Another copy hears about the command line; the Finder's still come here.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

static OPENED: OnceLock<Mutex<Sender<Vec<PathBuf>>>> = OnceLock::new();
static ASK_BEFORE_QUITTING: AtomicBool = AtomicBool::new(false);

/// Whether something has to be asked before the program may end. Then Quit
/// closes the window as its button does, and the window asks.
pub fn ask_before_quitting(ask: bool) {
    ASK_BEFORE_QUITTING.store(ask, Ordering::Relaxed);
}

/// The Finder does not start a program with the photos to open, it sends an
/// event, for the first ones before the window is there. The window toolkit
/// does not pass it on and cannot do with another delegate than its own, so
/// that one gets the missing answers: once it is in place, and before macOS
/// delivers the first event.
fn listen_to_finder(tx: Sender<Vec<PathBuf>>) {
    if OPENED.set(Mutex::new(tx)).is_err() {
        return;
    }
    let ready = RcBlock::new(|_: NonNull<NSNotification>| {
        if let Some(main_thread) = MainThreadMarker::new() {
            extend_delegate(&NSApplication::sharedApplication(main_thread));
        }
    });
    // SAFETY: the block takes the notification, as asked for.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
            None,
            &ready,
        )
    };
    // For as long as the program runs.
    std::mem::forget(observer);
}

/// The app shows itself: its main window out of the Dock, not hidden any
/// more, and in front.
pub fn come_forward() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    if let Some(window) = app_windows().as_ref().and_then(|windows| windows.first()).filter(|window| window.isMiniaturized()) {
        window.deminiaturize(None);
    }
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// The main window is not there yet, such as on its way out of the Dock:
/// then no panel can hang on it.
pub fn window_is_coming() -> bool {
    app_windows().as_ref().and_then(|windows| windows.first()).is_some_and(|window| window.isMiniaturized() || !window.isVisible())
}

fn extend_delegate(app: &NSApplication) {
    unsafe extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &NSApplication, urls: &NSArray<NSURL>) {
        let paths: Vec<PathBuf> = urls.iter().filter_map(|url| url.to_file_path()).collect();
        if let Some(tx) = OPENED.get().filter(|_| !paths.is_empty()) {
            let _ = tx.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send(paths);
            unix::wake();
        }
    }
    unsafe extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, app: &NSApplication) -> NSApplicationTerminateReply {
        if ASK_BEFORE_QUITTING.load(Ordering::Relaxed) {
            if let Some(window) = app_windows().as_ref().and_then(|windows| windows.first()) {
                come_forward();
                // Where macOS leaves another program in front, the app's icon
                // jumps: there is a question to answer.
                app.requestUserAttention(NSRequestUserAttentionType::CriticalRequest);
                window.performClose(None);
                return NSApplicationTerminateReply::TerminateCancel;
            }
        }
        NSApplicationTerminateReply::TerminateNow
    }
    let Some(delegate) = app.delegate() else {
        return;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let class = std::ptr::from_ref::<AnyClass>(object.class()).cast_mut();
    // SAFETY: the functions have the arguments and results that macOS states
    // for these methods, and the descriptions behind them say the same. The
    // class belongs to a program that ends with this one.
    unsafe {
        let open: unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>) = open_urls;
        let open = std::mem::transmute::<_, Imp>(open);
        objc2::ffi::class_addMethod(class, sel!(application:openURLs:), open, c"v@:@@".as_ptr());
        let terminate: unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply = should_terminate;
        let terminate = std::mem::transmute::<_, Imp>(terminate);
        objc2::ffi::class_addMethod(class, sel!(applicationShouldTerminate:), terminate, c"Q@:@".as_ptr());
    }
    // NSApplication looks at what a delegate can do when it is set.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_asked_for_everyday_photos_and_the_raw_kinds_at_hand() {
        let names = |raw: &[&str]| -> Vec<String> {
            let raw: Vec<String> = raw.iter().map(|ending| (*ending).to_owned()).collect();
            everyday_kinds(&raw).iter().map(|kind| kind.identifier().to_string()).collect()
        };
        assert_eq!(names(&[]), ["public.jpeg", "public.heic", "public.png", "public.tiff"]);
        assert_eq!(names(&["arw", "nobody-knows-this"])[4..], ["com.sony.arw-raw-image"]);
        for (app, there_later) in [
            ("/Applications/Photo Desk.app", true),
            ("/Volumes/Photo Desk/Photo Desk.app", false),
            ("/private/var/folders/x/T/AppTranslocation/1/d/Photo Desk.app", false),
            ("/usr/local/bin", false),
        ] {
            assert_eq!(stays(Path::new(app)), there_later, "{app}");
        }
    }
    #[test]
    fn files_come_from_the_web() {
        super::super::web_tests::downloads_as_the_map_needs_them(download_within);
    }

    #[test]
    fn what_the_finder_shows_as_a_file_is_no_folder() {
        let folder = std::env::temp_dir().join(format!("photo-desk-packages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for (name, file) in [("Holiday.photoslibrary", true), ("Viewer.app", true), ("2024.05.01", false), ("Rome", false), ("Photos.jpg", false)] {
            let path = folder.join(name);
            std::fs::create_dir_all(&path).unwrap();
            assert_eq!(looks_like_a_file(&path), file, "{name}");
        }
        assert!(!looks_like_a_file(&folder.join("missing.app")));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
