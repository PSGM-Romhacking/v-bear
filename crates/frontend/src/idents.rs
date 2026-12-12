//! Reads the library's games in the background, so the window never waits for the disk: a
//! folder with large archives (Downloads, on Windows) took minutes and gigabytes of memory on
//! the interface's thread. The files arrive one at a time; until then a game shows its file name.
//! Files over `rom::MAX_IDENTIFY` (by the archive's directory, before unpacking) are not read.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct Reader {
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<Vec<u8>>)>,
    /// Queued and not back yet: each file is asked once.
    asked: HashSet<PathBuf>,
}

impl Reader {
    /// `multi`: `SystemInfo::multi_file_roms`. `ctx` is repainted when a file has been read.
    pub fn start(multi: bool, ctx: egui::Context) -> Self {
        let (tx, jobs) = channel::<PathBuf>();
        let (done, rx) = channel();
        let _ = std::thread::Builder::new().name("library".into()).spawn(move || {
            for path in jobs {
                let small = crate::rom::size(&path, multi).is_some_and(|n| n <= crate::rom::MAX_IDENTIFY);
                let rom = if small { crate::rom::read(&path, multi).ok() } else { None };
                if done.send((path, rom)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { tx, rx, asked: HashSet::new() }
    }

    /// Queues the file, unless it is already waiting.
    pub fn ask(&mut self, path: &Path) {
        if self.asked.insert(path.to_path_buf()) {
            let _ = self.tx.send(path.to_path_buf());
        }
    }

    /// Files read since the last call: the ROM, or `None` when it is too large or unreadable.
    pub fn done(&mut self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let v: Vec<_> = self.rx.try_iter().collect();
        for (p, _) in &v {
            self.asked.remove(p);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file comes back with its bytes; one past the limit comes back without them.
    #[test]
    fn reads_small_files_and_skips_large_ones() {
        let dir = std::env::temp_dir().join(format!("emu-idents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.bin");
        std::fs::write(&small, b"rom").unwrap();
        let large = dir.join("large.bin");
        std::fs::File::create(&large).unwrap().set_len(crate::rom::MAX_IDENTIFY + 1).unwrap();
        let mut r = Reader::start(false, egui::Context::default());
        r.ask(&small);
        r.ask(&large);
        r.ask(&small); // already waiting: not queued again
        let mut got = Vec::new();
        let t0 = std::time::Instant::now();
        while got.len() < 2 && t0.elapsed().as_secs() < 10 {
            got.extend(r.done());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        got.sort();
        assert_eq!(got, vec![(large, None), (small, Some(b"rom".to_vec()))]);
        assert!(r.done().is_empty(), "each file read once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
