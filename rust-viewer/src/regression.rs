//! End-to-end loader regressions: real PNG files, real native workers, and the
//! same token/path contract used when the user holds down a navigation key.
use crate::loading::{Completion, Loader, Stage};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Fixtures(PathBuf);
impl Fixtures {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "photo-viewer-rust-regression-{}-{epoch}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn photo(&self, index: u8, width: u32, height: u32) -> PathBuf {
        let path = self.0.join(format!("夏 vacation {index}.png"));
        write_photo(&path, index, width, height);
        path
    }
}
impl Drop for Fixtures {
    fn drop(&mut self) {
        // Loader drop is intentionally non-blocking. Allow a current native
        // decode to release its file handle before removing isolated fixtures.
        for _ in 0..30 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn pixel(index: u8) -> [u8; 4] {
    [20 + index * 11, 210 - index * 9, 30 + index * 7, 255]
}
fn write_photo(path: &Path, index: u8, width: u32, height: u32) {
    image::RgbaImage::from_pixel(width, height, image::Rgba(pixel(index)))
        .save(path)
        .unwrap();
}

fn wait_for(loader: &Loader, path: &Path, token: u64, stage: Stage) -> Completion {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let completion = loader
            .receiver
            .recv_timeout(remaining)
            .unwrap_or_else(|error| {
                panic!("Waiting for {path:?}, token {token}, {stage:?}: {error}")
            });
        if completion.path == path && completion.token == token && completion.stage == stage {
            return completion;
        }
    }
}

#[test]
fn rapid_navigation_delivers_latest_preview_and_retains_source_identity() {
    let fixtures = Fixtures::new();
    let paths: Vec<_> = (0..12).map(|i| fixtures.photo(i, 1300, 900)).collect();
    let loader = Loader::new(egui::Context::default());
    // A 48-key burst deliberately overtakes current work in all selection lanes.
    // Preview/full jobs queued for earlier photos must not delay the last photo.
    for token in 1..=48u64 {
        let path = &paths[(token as usize - 1) % paths.len()];
        let _ = loader.select(path, token, &paths);
        loader.request_preview(path, token);
        if token < 48 {
            loader.request_full(path, token);
        }
    }
    let final_path = paths.last().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut got_final_preview = false;
    while Instant::now() < deadline {
        let completion = loader
            .receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let index = paths
            .iter()
            .position(|p| p == &completion.path)
            .expect("known source photo");
        let data = completion.result.unwrap();
        assert_eq!(
            &data.pixels[..4],
            &pixel(index as u8),
            "completion carries its source photo's pixels"
        );
        assert_eq!(data.original_size, [1300, 900]);
        if completion.token != 0 {
            assert_eq!(
                (completion.token as usize - 1) % paths.len(),
                index,
                "selected completions retain the request token even after a newer selection"
            );
        }
        if completion.token == 48
            && completion.path == *final_path
            && completion.stage == Stage::Preview
        {
            got_final_preview = true;
            break;
        }
    }
    assert!(
        got_final_preview,
        "the final photo refines after a rapid navigation burst"
    );
    let (stage, cached) = loader.cached(final_path).expect("final preview cached");
    assert_eq!(stage, Stage::Preview);
    assert_eq!(&cached.pixels[..4], &pixel(11));
    drop(loader);
}

#[test]
fn warm_selection_is_immediate_and_replaced_files_invalidate_cached_pixels() {
    let fixtures = Fixtures::new();
    let path = fixtures.photo(1, 800, 600);
    let loader = Loader::new(egui::Context::default());
    loader.select(&path, 1, &[]);
    assert!(wait_for(&loader, &path, 1, Stage::Thumbnail).result.is_ok());
    loader.request_preview(&path, 1);
    let original = wait_for(&loader, &path, 1, Stage::Preview).result.unwrap();
    assert_eq!(&original.pixels[..4], &pixel(1));
    let (stage, warm) = loader
        .select(&path, 2, &[])
        .expect("warm navigation returns synchronously");
    assert_eq!(stage, Stage::Preview);
    assert!(
        std::sync::Arc::ptr_eq(&original, &warm),
        "warm navigation reuses the decoded image"
    );

    let old_size = path.metadata().unwrap().len();
    write_photo(&path, 6, 1100, 750);
    assert_ne!(
        old_size,
        path.metadata().unwrap().len(),
        "fixture replacement changes the file signature"
    );
    assert!(
        loader.cached(&path).is_none(),
        "an edited file cannot reuse its old pixels"
    );
    loader.select(&path, 3, &[]);
    loader.request_preview(&path, 3);
    let replacement = wait_for(&loader, &path, 3, Stage::Preview).result.unwrap();
    assert_eq!(replacement.original_size, [1100, 750]);
    assert_eq!(&replacement.pixels[..4], &pixel(6));
    drop(loader);
}

#[test]
fn an_unreadable_photo_does_not_stall_later_navigation() {
    let fixtures = Fixtures::new();
    let bad = fixtures.0.join("broken.png");
    std::fs::write(&bad, b"not an image").unwrap();
    let good = fixtures.photo(4, 1200, 800);
    let loader = Loader::new(egui::Context::default());
    loader.select(&bad, 1, &[]);
    loader.request_preview(&bad, 1);
    assert!(wait_for(&loader, &bad, 1, Stage::Preview).result.is_err());
    loader.select(&good, 2, &[]);
    loader.request_preview(&good, 2);
    let data = wait_for(&loader, &good, 2, Stage::Preview).result.unwrap();
    assert_eq!(data.original_size, [1200, 800]);
    assert_eq!(&data.pixels[..4], &pixel(4));
    drop(loader);
}
