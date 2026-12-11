//! Moves every top-level entry of a source folder into a destination folder
//! on a background thread. The UI reads progress from the shared `Job`.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

pub enum Status {
    Queued,
    Moving,
    Done,
    Failed(String),
    Cancelled,
}

pub struct Item {
    pub path: PathBuf,
    pub is_dir: bool,
    pub bytes: u64,
    pub done: u64,
    pub status: Status,
}

#[derive(Default)]
pub struct Job {
    pub items: Mutex<Vec<Item>>,
    pub cancel: AtomicBool,
    pub finished: AtomicBool,
}

impl Job {
    /// Lists the source folder and starts moving its entries into `dst`.
    pub fn start(src: &Path, dst: &Path) -> io::Result<Arc<Job>> {
        let mut items = Vec::new();
        for entry in fs::read_dir(src)? {
            let path = entry?.path();
            let bytes = size_of(&path);
            let is_dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
            items.push(Item {
                path,
                is_dir,
                bytes,
                done: 0,
                status: Status::Queued,
            });
        }
        items.sort_by(|a, b| a.path.cmp(&b.path));

        let job = Arc::new(Job {
            items: Mutex::new(items),
            ..Default::default()
        });
        let (worker, dst) = (job.clone(), dst.to_path_buf());
        std::thread::spawn(move || {
            worker.run(&dst);
            worker.finished.store(true, SeqCst);
        });
        Ok(job)
    }

    /// (bytes moved, total bytes)
    pub fn totals(&self) -> (u64, u64) {
        let items = self.items.lock().unwrap();
        (
            items.iter().map(|i| i.done).sum(),
            items.iter().map(|i| i.bytes).sum(),
        )
    }

    fn run(&self, dst: &Path) {
        let count = self.items.lock().unwrap().len();
        for i in 0..count {
            let src = {
                let mut items = self.items.lock().unwrap();
                if self.cancel.load(SeqCst) {
                    items[i].status = Status::Cancelled;
                    continue;
                }
                items[i].status = Status::Moving;
                items[i].path.clone()
            };
            let target = dst.join(src.file_name().unwrap_or_default());
            log::info!("Moving {} -> {}", src.display(), target.display());

            let result = self.move_item(i, &src, &target);
            let mut items = self.items.lock().unwrap();
            items[i].status = match result {
                Ok(()) => {
                    log::info!("Moved {}", src.display());
                    items[i].done = items[i].bytes;
                    Status::Done
                }
                Err(_) if self.cancel.load(SeqCst) => {
                    log::warn!("Cancelled {}", src.display());
                    Status::Cancelled
                }
                Err(e) => {
                    log::error!("Failed to move {}: {e}", src.display());
                    Status::Failed(e.to_string())
                }
            };
        }
    }

    fn move_item(&self, i: usize, src: &Path, target: &Path) -> io::Result<()> {
        if target.symlink_metadata().is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "destination already exists",
            ));
        }
        match fs::rename(src, target) {
            Ok(()) => Ok(()),
            // Different filesystem: copy, then delete the original.
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                if let Err(e) = self.copy(i, src, target) {
                    let _ = remove(target); // don't leave a half-copied item behind
                    return Err(e);
                }
                remove(src)
            }
            Err(e) => Err(e),
        }
    }

    fn copy(&self, i: usize, src: &Path, target: &Path) -> io::Result<()> {
        let meta = fs::symlink_metadata(src)?;
        if meta.is_dir() {
            fs::create_dir(target)?;
            for entry in fs::read_dir(src)? {
                let path = entry?.path();
                self.copy(i, &path, &target.join(path.file_name().unwrap_or_default()))?;
            }
        } else if meta.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(src)?, target)?;
        } else {
            let (mut from, mut to) = (File::open(src)?, File::create(target)?);
            let mut buf = vec![0; 1 << 20];
            loop {
                if self.cancel.load(SeqCst) {
                    return Err(io::Error::other("cancelled"));
                }
                let n = from.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                to.write_all(&buf[..n])?;
                self.items.lock().unwrap()[i].done += n as u64;
            }
            to.set_permissions(meta.permissions())?;
        }
        Ok(())
    }
}

/// Total size of a file, or of everything inside a folder.
fn size_of(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::read_dir(path)
            .map(|dir| dir.flatten().map(|e| size_of(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}
