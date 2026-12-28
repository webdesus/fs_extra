// macOS filesystems may reject non-UTF-8 filenames before a copy is attempted.
#![cfg(all(unix, not(target_os = "macos")))]

use fs_extra::error::ErrorKind;
use fs_extra::file::{self, CopyOptions};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "fs-extra-copy-controls-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("could not create test directory: {}", error),
            }
        }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &[u8] = b"synthetic-source";
const ORIGINAL: &[u8] = b"preserve-marker";

fn transfer(
    from: &Path,
    to: &Path,
    options: &CopyOptions,
    moving: bool,
    progress: bool,
    callbacks: &Cell<usize>,
) -> fs_extra::error::Result<u64> {
    let handler = |_| callbacks.set(callbacks.get() + 1);
    match (moving, progress) {
        (false, false) => file::copy(from, to, options),
        (false, true) => file::copy_with_progress(from, to, options, handler),
        (true, false) => file::move_file(from, to, options),
        (true, true) => file::move_file_with_progress(from, to, options, handler),
    }
}

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

fn check_destination(non_utf8_parent: bool, options: CopyOptions, succeeds: bool) {
    for moving in [false, true].iter().copied() {
        for progress in [false, true].iter().copied() {
            let directory = Directory::new();
            let source = directory.0.join("source");
            let invalid_name = OsString::from_vec(b"destination-\xff".to_vec());
            let destination = if non_utf8_parent {
                let parent = directory.0.join(invalid_name);
                std::fs::create_dir(&parent).unwrap();
                parent.join("destination")
            } else {
                directory.0.join(invalid_name)
            };
            std::fs::write(&source, SOURCE).unwrap();
            std::fs::write(&destination, ORIGINAL).unwrap();
            assert!(destination.to_str().is_none());
            let callbacks = Cell::new(0);
            let result = transfer(
                &source,
                &destination,
                &options,
                moving,
                progress,
                &callbacks,
            );
            if succeeds {
                assert_eq!(result.unwrap(), SOURCE.len() as u64);
                assert_eq!(std::fs::read(&destination).unwrap(), SOURCE);
                assert_eq!(source.exists(), !moving);
                assert_eq!(callbacks.get() > 0, progress);
            } else {
                if options.skip_exist {
                    assert_eq!(result.unwrap(), 0);
                } else {
                    assert!(matches!(result.unwrap_err().kind, ErrorKind::AlreadyExists));
                }
                assert_eq!(std::fs::read(&destination).unwrap(), ORIGINAL);
                assert_eq!(std::fs::read(&source).unwrap(), SOURCE);
                assert_eq!(callbacks.get(), 0);
            }
        }
    }
}

#[test]
fn non_utf8_destination_basename_preserves_existing_files() {
    check_destination(false, CopyOptions::new(), false);
}

#[test]
fn non_utf8_destination_parent_preserves_existing_files() {
    check_destination(true, CopyOptions::new(), false);
}

#[test]
fn non_utf8_destination_can_be_skipped() {
    check_destination(false, CopyOptions::new().skip_exist(true), false);
    check_destination(true, CopyOptions::new().skip_exist(true), false);
}

#[test]
fn non_utf8_destination_can_be_explicitly_overwritten() {
    check_destination(false, CopyOptions::new().overwrite(true), true);
    check_destination(
        true,
        CopyOptions::new().overwrite(true).skip_exist(true),
        true,
    );
}
