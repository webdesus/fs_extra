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

#[test]
fn zero_buffer_preserves_existing_files_and_does_not_create_new_files() {
    for moving in [false, true].iter().copied() {
        for existing in [false, true].iter().copied() {
            for contents in [SOURCE, &b""[..]].iter().copied() {
                let directory = Directory::new();
                let source = directory.0.join("source");
                let destination = directory.0.join("destination");
                std::fs::write(&source, contents).unwrap();
                if existing {
                    std::fs::write(&destination, ORIGINAL).unwrap();
                }
                let options = CopyOptions::new().buffer_size(0).overwrite(existing);
                let callbacks = Cell::new(0);
                let result = transfer(&source, &destination, &options, moving, true, &callbacks);
                assert!(matches!(result.unwrap_err().kind, ErrorKind::Other));
                assert_eq!(std::fs::read(&source).unwrap(), contents);
                if existing {
                    assert_eq!(std::fs::read(&destination).unwrap(), ORIGINAL);
                } else {
                    assert!(!destination.exists());
                }
                assert_eq!(callbacks.get(), 0);
            }
        }
    }
}

#[test]
fn zero_buffer_preserves_existing_skip_and_error_precedence() {
    let directory = Directory::new();
    let source = directory.0.join("source");
    let destination = directory.0.join("destination");
    std::fs::write(&source, SOURCE).unwrap();
    std::fs::write(&destination, ORIGINAL).unwrap();
    let callbacks = Cell::new(0);
    for moving in [false, true].iter().copied() {
        let options = CopyOptions::new().buffer_size(0).skip_exist(true);
        assert_eq!(
            transfer(&source, &destination, &options, moving, true, &callbacks).unwrap(),
            0
        );
        let options = CopyOptions::new().buffer_size(0);
        let result = transfer(&source, &destination, &options, moving, true, &callbacks);
        assert!(matches!(result.unwrap_err().kind, ErrorKind::AlreadyExists));
    }
    let missing = directory.0.join("missing");
    let result = file::copy_with_progress(
        &missing,
        &destination,
        &CopyOptions::new().buffer_size(0),
        |_| {},
    );
    assert!(matches!(result.unwrap_err().kind, ErrorKind::NotFound));
    assert_eq!(std::fs::read(&source).unwrap(), SOURCE);
    assert_eq!(std::fs::read(&destination).unwrap(), ORIGINAL);
    assert_eq!(callbacks.get(), 0);
}

#[test]
fn positive_and_default_buffers_copy_and_move_with_progress() {
    for moving in [false, true].iter().copied() {
        for size in [1, 64000].iter().copied() {
            let directory = Directory::new();
            let source = directory.0.join("source");
            let destination = directory.0.join("destination");
            std::fs::write(&source, SOURCE).unwrap();
            let callbacks = Cell::new(0);
            let options = CopyOptions::new().buffer_size(size);
            assert_eq!(
                transfer(&source, &destination, &options, moving, true, &callbacks).unwrap(),
                SOURCE.len() as u64
            );
            assert_eq!(std::fs::read(&destination).unwrap(), SOURCE);
            assert_eq!(source.exists(), !moving);
            assert!(callbacks.get() > 0);
        }
    }
}

#[test]
fn plain_copy_and_move_do_not_use_the_progress_buffer() {
    for moving in [false, true].iter().copied() {
        let directory = Directory::new();
        let source = directory.0.join("source");
        let destination = directory.0.join("destination");
        std::fs::write(&source, SOURCE).unwrap();
        let callbacks = Cell::new(0);
        let options = CopyOptions::new().buffer_size(0);
        assert_eq!(
            transfer(&source, &destination, &options, moving, false, &callbacks).unwrap(),
            SOURCE.len() as u64
        );
        assert_eq!(std::fs::read(&destination).unwrap(), SOURCE);
        assert_eq!(source.exists(), !moving);
        assert_eq!(callbacks.get(), 0);
    }
}

#[test]
fn zero_buffer_item_helpers_preserve_the_source() {
    for moving in [false, true].iter().copied() {
        let directory = Directory::new();
        let source = directory.0.join("source");
        let destination = directory.0.join("destination");
        std::fs::create_dir(&destination).unwrap();
        std::fs::write(&source, SOURCE).unwrap();
        let items = [&source];
        let options = fs_extra::dir::CopyOptions::new().buffer_size(0);
        let handler = |_| fs_extra::dir::TransitProcessResult::Abort;
        let result = if moving {
            fs_extra::move_items_with_progress(&items, &destination, &options, handler)
        } else {
            fs_extra::copy_items_with_progress(&items, &destination, &options, handler)
        };
        assert!(matches!(result.unwrap_err().kind, ErrorKind::Other));
        assert_eq!(std::fs::read(&source).unwrap(), SOURCE);
        assert!(!destination.join("source").exists());
    }
}

#[test]
fn zero_buffer_directory_helpers_preserve_the_source_tree() {
    for moving in [false, true].iter().copied() {
        let directory = Directory::new();
        let source = directory.0.join("source-directory");
        let destination = directory.0.join("destination");
        std::fs::create_dir(&source).unwrap();
        let source_file = source.join("source");
        std::fs::write(&source_file, SOURCE).unwrap();
        let options = fs_extra::dir::CopyOptions::new()
            .copy_inside(true)
            .buffer_size(0);
        let callbacks = Cell::new(0);
        let handler = |_| {
            callbacks.set(callbacks.get() + 1);
            fs_extra::dir::TransitProcessResult::Abort
        };
        let result = if moving {
            fs_extra::dir::move_dir_with_progress(&source, &destination, &options, handler)
        } else {
            fs_extra::dir::copy_with_progress(&source, &destination, &options, handler)
        };
        assert!(matches!(result.unwrap_err().kind, ErrorKind::Other));
        assert!(source.is_dir());
        assert_eq!(std::fs::read(&source_file).unwrap(), SOURCE);
        assert!(!destination.join("source").exists());
        assert_eq!(callbacks.get(), 0);
    }
}
