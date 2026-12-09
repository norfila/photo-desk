#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod app;
mod charts;
mod chrome;
mod decode;
mod dialogs;
mod filters;
mod icons;
mod lang;
mod library;
mod loading;
mod measurement;
mod metadata;
mod persistence;
mod platform;
mod presets;
#[cfg(test)]
mod regression;
mod review_xmp;
mod selection;
mod shortcuts;
mod theme;
mod tiles;
mod transfer;
mod types;
mod view;
mod world;
fn main() {
    app::run();
}
