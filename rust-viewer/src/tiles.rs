//! Online map tiles, only when the user switches them on: OpenStreetMap's
//! street map, or EOX's Sentinel-2 cloudless satellite images. Following
//! the providers' tile policies: an honest User-Agent, only the tiles in
//! view (no bulk or ahead-of-time downloads), two connections at most, and a
//! disk cache kept for 30 days.
//!
//! Downloads use Windows' own internet functions (WinINet), so the system's
//! proxy settings apply and no extra HTTP library is needed.

use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, SystemTime},
};

const USER_AGENT: &str = "PhotoDesk/2.0 (Windows photo viewer; tiles cached locally)";
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const WORKERS: usize = 2;

/// Where the tiles come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileSource {
    /// OpenStreetMap's street map (ODbL).
    Streets,
    /// Sentinel-2 cloudless 2024 by EOX (CC BY-NC-SA 4.0): 10 m per pixel,
    /// so tiles past level 15 would only be enlarged on the server.
    Satellite,
}
impl TileSource {
    /// The credit the provider asks to show on the map.
    pub fn attribution(self) -> &'static str {
        match self {
            Self::Streets => "© OpenStreetMap contributors",
            Self::Satellite => {
                "Sentinel-2 cloudless – s2maps.eu by EOX IT Services GmbH (contains modified Copernicus Sentinel data 2024)"
            }
        }
    }
    /// Where the credit leads.
    pub fn credit_url(self) -> &'static str {
        match self {
            Self::Streets => "https://www.openstreetmap.org/copyright",
            Self::Satellite => "https://s2maps.eu",
        }
    }
    /// The finest level the source has; closer in, its tiles are enlarged.
    pub fn max_level(self) -> u8 {
        match self {
            Self::Streets => 19,
            Self::Satellite => 15,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub source: TileSource,
    pub level: u8,
    pub x: u32,
    pub y: u32,
}
impl TileKey {
    fn url(&self) -> String {
        let (level, x, y) = (self.level, self.x, self.y);
        match self.source {
            TileSource::Streets => format!("https://tile.openstreetmap.org/{level}/{x}/{y}.png"),
            TileSource::Satellite => {
                format!("https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2024_3857/default/g/{level}/{y}/{x}.jpg")
            }
        }
    }
    /// Street tiles at the cache's top (as before satellite images came),
    /// satellite images in a folder of their own.
    fn file(&self, root: &std::path::Path) -> PathBuf {
        let (root, extension) = match self.source {
            TileSource::Streets => (root.to_path_buf(), "png"),
            TileSource::Satellite => (root.join("satellite-2024"), "jpg"),
        };
        root.join(self.level.to_string()).join(self.x.to_string()).join(format!("{}.{extension}", self.y))
    }
}

/// A finished tile: its pixels, or why it could not be had.
pub struct Fetched {
    pub key: TileKey,
    pub result: Result<image::RgbaImage, String>,
}

struct Shared {
    wanted: Mutex<VecDeque<TileKey>>,
    wake: Condvar,
    closed: std::sync::atomic::AtomicBool,
}

pub struct TileLoader {
    shared: Arc<Shared>,
    in_flight: Arc<Mutex<HashSet<TileKey>>>,
    pub results: Receiver<Fetched>,
}

impl TileLoader {
    pub fn new(cache: PathBuf, repaint: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            wanted: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            closed: false.into(),
        });
        let in_flight = Arc::new(Mutex::new(HashSet::new()));
        let (sender, results) = mpsc::channel();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        for index in 0..WORKERS {
            let shared = shared.clone();
            let in_flight = in_flight.clone();
            let sender: Sender<Fetched> = sender.clone();
            let cache = cache.clone();
            let repaint = repaint.clone();
            let _ = thread::Builder::new().name(format!("map-tiles-{index}")).spawn(move || {
                while let Some(key) = next(&shared) {
                    in_flight.lock().unwrap().insert(key);
                    let result = load(&cache, key);
                    in_flight.lock().unwrap().remove(&key);
                    if sender.send(Fetched { key, result }).is_err() {
                        break;
                    }
                    repaint();
                }
            });
        }
        Self { shared, in_flight, results }
    }
    /// The tiles the view needs and does not have yet, most important first.
    /// Replaces earlier wishes: tiles scrolled out of view are not fetched.
    pub fn want(&self, keys: impl IntoIterator<Item = TileKey>) {
        let busy = self.in_flight.lock().unwrap().clone();
        let mut wanted = self.shared.wanted.lock().unwrap();
        wanted.clear();
        wanted.extend(keys.into_iter().filter(|k| !busy.contains(k)).take(64));
        self.shared.wake.notify_all();
    }
}
impl Drop for TileLoader {
    fn drop(&mut self) {
        self.shared.closed.store(true, std::sync::atomic::Ordering::Relaxed);
        self.shared.wanted.lock().unwrap().clear();
        self.shared.wake.notify_all();
    }
}

fn next(shared: &Shared) -> Option<TileKey> {
    let mut wanted = shared.wanted.lock().unwrap();
    loop {
        if shared.closed.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        if let Some(key) = wanted.pop_front() {
            return Some(key);
        }
        wanted = shared.wake.wait(wanted).unwrap();
    }
}

/// The disk cache of the online map, beside the app's other data.
pub fn cache_dir() -> PathBuf {
    crate::library::app_data_dir().join("map-tiles")
}

/// Deletes cached tiles older than `MAX_AGE`, and the folders that leaves
/// empty: the map keeps the places looked at for 30 days, no longer. The
/// store's upkeep calls it, so it runs only for the real app. Returns how
/// many tiles went. A tile written meanwhile is new and stays; one read
/// while it goes is downloaded again.
pub fn forget_old(cache: &std::path::Path) -> usize {
    forget_older_than(cache, MAX_AGE, SystemTime::now())
}
fn forget_older_than(dir: &std::path::Path, age: Duration, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            removed += forget_older_than(&path, age, now);
            // Fails, as it should, while the folder still holds a tile.
            let _ = std::fs::remove_dir(&path);
        } else if kind.is_file() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|time| now.duration_since(time).ok())
                .is_some_and(|tile_age| tile_age >= age);
            if old && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// From the disk cache while it is fresh; otherwise downloaded and cached.
/// A stale cached tile still serves when the download fails (offline),
/// until `forget_old` deletes it.
fn load(cache: &std::path::Path, key: TileKey) -> Result<image::RgbaImage, String> {
    let file = key.file(cache);
    let cached = std::fs::read(&file).ok();
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age < MAX_AGE);
    let bytes = match (cached, fresh) {
        (Some(bytes), true) => bytes,
        (cached, _) => match download(&key.url()) {
            Ok(bytes) => {
                if let Some(parent) = file.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&file, &bytes);
                bytes
            }
            Err(error) => cached.ok_or(error)?,
        },
    };
    image::load_from_memory(&bytes).map(|i| i.to_rgba8()).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn download(url: &str) -> Result<Vec<u8>, String> {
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
#[cfg(not(windows))]
fn download(_url: &str) -> Result<Vec<u8>, String> {
    Err("street maps need Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_are_named_and_cached_like_their_source() {
        let key = TileKey { source: TileSource::Streets, level: 12, x: 1803, y: 1061 };
        assert_eq!(key.url(), "https://tile.openstreetmap.org/12/1803/1061.png");
        assert_eq!(key.file(std::path::Path::new("cache")), std::path::Path::new("cache/12/1803/1061.png"));
        // EOX's tile matrix names the row before the column.
        let key = TileKey { source: TileSource::Satellite, ..key };
        assert_eq!(key.url(), "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2024_3857/default/g/12/1061/1803.jpg");
        assert_eq!(
            key.file(std::path::Path::new("cache")),
            std::path::Path::new("cache/satellite-2024/12/1803/1061.jpg")
        );
    }

    #[test]
    fn a_cached_tile_is_used_without_downloading() {
        let root = std::env::temp_dir().join(format!("photo-desk-tiles-{}", std::process::id()));
        let key = TileKey { source: TileSource::Streets, level: 1, x: 0, y: 1 };
        let file = key.file(&root);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&file, png).unwrap();
        let tile = load(&root, key).unwrap();
        assert_eq!(tile.get_pixel(0, 0).0, [1, 2, 3, 255]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tiles_older_than_30_days_are_forgotten_with_their_empty_folders() {
        let root = std::env::temp_dir().join(format!("photo-desk-tiles-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tile = |level: u8, x: u32, days: u64| {
            let file = TileKey { source: TileSource::Streets, level, x, y: 1 }.file(&root);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"tile").unwrap();
            let written = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(written).unwrap();
            file
        };
        let old = tile(3, 1, 31);
        let old_beside_new = tile(4, 2, 40);
        let new = tile(4, 2 + 1, 2);
        let recent = tile(5, 1, 29);

        assert_eq!(forget_old(&root), 2);
        assert!(!old.exists() && !old_beside_new.exists());
        assert!(new.exists() && recent.exists());
        // The old tile's folders went with it; folders still holding a tile stayed.
        assert!(!root.join("3").exists());
        assert!(root.join("4").exists() && root.join("5").exists());
        // Nothing to do, or no cache at all, is not an error.
        assert_eq!(forget_old(&root), 0);
        assert_eq!(forget_old(&root.join("missing")), 0);
        let _ = std::fs::remove_dir_all(root);
    }
}
