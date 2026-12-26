#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod app;
#[cfg(windows)]
mod caption;
#[cfg(not(windows))]
#[path = "caption_none.rs"]
mod caption;
mod charts;
mod chrome;
mod decode;
mod exif_gps;
mod dialogs;
mod filters;
mod gps;
mod icons;
mod iptc;
mod keyword_list;
mod keywords;
mod lang;
mod library;
mod loading;
mod measurement;
mod metadata;
mod nearby;
mod persistence;
mod platform;
mod prepare;
mod presets;
mod record_store;
mod records;
mod thumb_store;
#[cfg(test)]
mod regression;
mod review_xmp;
mod selection;
mod shortcuts;
mod store_keeper;
mod theme;
mod tiles;
mod transfer;
mod tree_lines;
mod types;
mod view;
mod world;
mod xp_keywords;
fn main() {
    app::run();
}
