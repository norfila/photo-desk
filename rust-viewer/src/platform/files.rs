//! Copying, moving and replacing the user's photos on macOS and Linux.

use std::fs;
use std::io;
use std::path::Path;

/// Puts `replacement` in the place of the photo `destination`.
pub fn replace_existing(destination: &Path, replacement: &Path) -> io::Result<()> {
    fs::rename(replacement, destination)
}
/// Copies a photo; one that is already at `to` stays as it is.
pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::copy(from, to).map(|_| ())
}
/// Moves a photo; one that is already at `to` stays as it is.
pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}
