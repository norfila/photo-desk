//! A file from the web through the system's libcurl, so that certificates,
//! proxies, and corrections come from the system. Loaded when the first
//! street map is asked for.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::sync::OnceLock;

#[cfg(target_os = "macos")]
const LIBRARIES: &[&str] = &["/usr/lib/libcurl.4.dylib"];
#[cfg(not(target_os = "macos"))]
const LIBRARIES: &[&str] = &["libcurl.so.4", "libcurl-gnutls.so.4"];

// From curl.h; these numbers never change.
const URL: c_int = 10_002;
const USER_AGENT: c_int = 10_018;
const WRITE_FUNCTION: c_int = 20_011;
const WRITE_DATA: c_int = 10_001;
const TIMEOUT_MS: c_int = 155;
const CONNECT_TIMEOUT_MS: c_int = 156;
const NO_SIGNAL: c_int = 99;
const FOLLOW: c_int = 52;
const MAX_REDIRECTS: c_int = 68;
const PROTOCOLS: c_int = 181;
const REDIRECT_PROTOCOLS: c_int = 182;
const RESPONSE_CODE: c_int = 0x20_0002;
const HTTP_AND_HTTPS: c_long = 1 | 2;
const EVERYTHING: c_long = 3;

type Handle = *mut c_void;
/// Takes what arrived: where it is, 1, how many bytes, and `WRITE_DATA`.
type Write = unsafe extern "C" fn(*const u8, usize, usize, *mut c_void) -> usize;

struct Curl {
    _library: Library,
    begin: unsafe extern "C" fn() -> Handle,
    set: unsafe extern "C" fn(Handle, c_int, ...) -> c_int,
    perform: unsafe extern "C" fn(Handle) -> c_int,
    get: unsafe extern "C" fn(Handle, c_int, ...) -> c_int,
    end: unsafe extern "C" fn(Handle),
    text: unsafe extern "C" fn(c_int) -> *const c_char,
}

fn curl() -> Result<&'static Curl, String> {
    static CURL: OnceLock<Result<Curl, String>> = OnceLock::new();
    // SAFETY: the names and what they take and give are those of curl.h.
    let load = || unsafe {
        let library = LIBRARIES
            .iter()
            .find_map(|name| Library::new(name).ok())
            .ok_or("Street maps need the library libcurl")?;
        macro_rules! function {
            ($name:literal) => {
                *library.get(concat!($name, "\0").as_bytes()).map_err(|error| error.to_string())?
            };
        }
        let prepare: unsafe extern "C" fn(c_long) -> c_int = function!("curl_global_init");
        prepare(EVERYTHING);
        Ok(Curl {
            begin: function!("curl_easy_init"),
            set: function!("curl_easy_setopt"),
            perform: function!("curl_easy_perform"),
            get: function!("curl_easy_getinfo"),
            end: function!("curl_easy_cleanup"),
            text: function!("curl_easy_strerror"),
            _library: library,
        })
    };
    CURL.get_or_init(load).as_ref().map_err(Clone::clone)
}

/// One per thread: it keeps its connection for the next file.
struct Connection {
    curl: &'static Curl,
    handle: Handle,
}
impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: made by `begin`, and used by this thread only.
        unsafe { (self.curl.end)(self.handle) }
    }
}

struct Answer {
    bytes: Vec<u8>,
    limit: usize,
}
/// Anything but the number of bytes it was given ends the transfer.
unsafe extern "C" fn take(from: *const u8, one: usize, length: usize, answer: *mut c_void) -> usize {
    // SAFETY: `answer` is the `Answer` that `download` keeps while it waits,
    // and curl says how many bytes there are.
    let (answer, bytes) = unsafe { (&mut *answer.cast::<Answer>(), std::slice::from_raw_parts(from, one * length)) };
    if answer.bytes.len() + bytes.len() > answer.limit {
        return 0;
    }
    answer.bytes.extend_from_slice(bytes);
    bytes.len()
}

pub fn download(url: &str, user_agent: &str, limit: usize, patience: std::time::Duration) -> Result<Vec<u8>, String> {
    thread_local! {
        static CONNECTION: std::cell::RefCell<Option<Connection>> = const { std::cell::RefCell::new(None) };
    }
    let curl = curl()?;
    let (url, user_agent) = (CString::new(url).map_err(|e| e.to_string())?, CString::new(user_agent).map_err(|e| e.to_string())?);
    let patience = patience.as_millis() as c_long;
    let mut answer = Answer { bytes: Vec::new(), limit };
    CONNECTION.with_borrow_mut(|connection| {
        if connection.is_none() {
            // SAFETY: `curl()` has prepared the library.
            let handle = unsafe { (curl.begin)() };
            if handle.is_null() {
                return Err("libcurl could not start".into());
            }
            *connection = Some(Connection { curl, handle });
        }
        let handle = connection.as_ref().map(|connection| connection.handle).unwrap_or(std::ptr::null_mut());
        // SAFETY: every option gets the kind of value curl.h asks for. The
        // texts and `answer` live until `perform` has returned.
        unsafe {
            (curl.set)(handle, URL, url.as_ptr());
            (curl.set)(handle, USER_AGENT, user_agent.as_ptr());
            (curl.set)(handle, NO_SIGNAL, 1 as c_long);
            (curl.set)(handle, CONNECT_TIMEOUT_MS, patience);
            (curl.set)(handle, TIMEOUT_MS, patience);
            (curl.set)(handle, FOLLOW, 1 as c_long);
            (curl.set)(handle, MAX_REDIRECTS, 5 as c_long);
            (curl.set)(handle, PROTOCOLS, HTTP_AND_HTTPS);
            (curl.set)(handle, REDIRECT_PROTOCOLS, HTTP_AND_HTTPS);
            (curl.set)(handle, WRITE_FUNCTION, take as Write);
            (curl.set)(handle, WRITE_DATA, std::ptr::from_mut(&mut answer).cast::<c_void>());
            let result = (curl.perform)(handle);
            if result == 23 {
                // What `take` says when it has had enough.
                return Err("The answer is too large".into());
            }
            if result != 0 {
                return Err(CStr::from_ptr((curl.text)(result)).to_string_lossy().into_owned());
            }
            let mut status: c_long = 0;
            (curl.get)(handle, RESPONSE_CODE, &mut status as *mut c_long);
            if status != 200 {
                return Err(format!("HTTP {status}"));
            }
        }
        Ok(())
    })?;
    Ok(answer.bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn files_come_from_the_web() {
        super::super::web_tests::downloads_as_the_map_needs_them(|url, limit, patience| {
            super::download(url, crate::tiles::USER_AGENT, limit, patience)
        });
    }
}
