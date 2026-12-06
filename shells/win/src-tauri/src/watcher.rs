use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct PendingEvent {
    orig_path: String,
    at: Instant,
}

struct WatchState {
    /// lowercased file path -> (ref_count, original path string)
    files: HashMap<String, (usize, String)>,
    /// lowercased parent dir -> set of lowercased file keys under it
    parents: HashMap<String, HashSet<String>>,
    /// debounced pending emissions: lowercased file path -> PendingEvent
    pending: HashMap<String, PendingEvent>,
    flusher_running: bool,
}

/// Reference-counted file watcher watching parent directories so atomic saves
/// (write temp + rename/replace) are always captured, with 120 ms debounce.
pub struct FileWatchers {
    watcher: Mutex<Option<RecommendedWatcher>>,
    state: Arc<Mutex<WatchState>>,
    callback: Arc<dyn Fn(String, &'static str) + Send + Sync>,
}

fn key_of(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl FileWatchers {
    pub fn new<F>(cb: F) -> Self
    where
        F: Fn(String, &'static str) + Send + Sync + 'static,
    {
        let state = Arc::new(Mutex::new(WatchState {
            files: HashMap::new(),
            parents: HashMap::new(),
            pending: HashMap::new(),
            flusher_running: false,
        }));
        let callback: Arc<dyn Fn(String, &'static str) + Send + Sync> = Arc::new(cb);

        let st_clone = Arc::clone(&state);
        let cb_clone = Arc::clone(&callback);
        let watcher = RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| {
                if let Ok(ev) = res {
                    handle_fs_event(&st_clone, &cb_clone, ev);
                }
            },
            Config::default(),
        )
        .ok();

        Self {
            watcher: Mutex::new(watcher),
            state,
            callback,
        }
    }

    pub fn add(&self, path_str: &str) {
        let p = Path::new(path_str);
        let Some(parent) = p.parent() else { return };
        let fkey = key_of(p);
        let pkey = key_of(parent);

        let need_watch_parent = {
            let mut g = self.state.lock().unwrap();
            let entry = g
                .files
                .entry(fkey.clone())
                .or_insert_with(|| (0, path_str.to_string()));
            entry.0 += 1;
            let set = g.parents.entry(pkey.clone()).or_default();
            let was_empty = set.is_empty();
            set.insert(fkey);
            was_empty
        };

        if need_watch_parent {
            if let Some(ref mut w) = *self.watcher.lock().unwrap() {
                let _ = w.watch(parent, RecursiveMode::NonRecursive);
            }
        }
    }

    pub fn remove(&self, path_str: &str) {
        let p = Path::new(path_str);
        let Some(parent) = p.parent() else { return };
        let fkey = key_of(p);
        let pkey = key_of(parent);

        let need_unwatch_parent = {
            let mut g = self.state.lock().unwrap();
            let remove_file = match g.files.get_mut(&fkey) {
                Some((cnt, _)) => {
                    *cnt = cnt.saturating_sub(1);
                    *cnt == 0
                }
                None => false,
            };
            if !remove_file {
                return;
            }
            g.files.remove(&fkey);
            g.pending.remove(&fkey);
            let mut unwatch = false;
            if let Some(set) = g.parents.get_mut(&pkey) {
                set.remove(&fkey);
                if set.is_empty() {
                    g.parents.remove(&pkey);
                    unwatch = true;
                }
            }
            unwatch
        };

        if need_unwatch_parent {
            if let Some(ref mut w) = *self.watcher.lock().unwrap() {
                let _ = w.unwatch(parent);
            }
        }
    }

    pub fn clear(&self) {
        let parents: Vec<PathBuf> = {
            let mut g = self.state.lock().unwrap();
            let keys: Vec<PathBuf> = g.parents.keys().map(PathBuf::from).collect();
            g.files.clear();
            g.parents.clear();
            g.pending.clear();
            keys
        };
        if let Some(ref mut w) = *self.watcher.lock().unwrap() {
            for p in parents {
                let _ = w.unwatch(&p);
            }
        }
        let _ = &self.callback;
    }
}

fn handle_fs_event(
    state: &Arc<Mutex<WatchState>>,
    cb: &Arc<dyn Fn(String, &'static str) + Send + Sync>,
    ev: Event,
) {
    // Whether it was a change or a removal is decided when the events settle (see the flusher).
    if !matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)) {
        return;
    }

    let mut start_flusher = false;
    {
        let mut g = state.lock().unwrap();
        let now = Instant::now();
        for p in &ev.paths {
            let k = key_of(p);
            if let Some(orig) = g.files.get(&k).map(|(_, o)| o.clone()) {
                g.pending.insert(
                    k,
                    PendingEvent {
                        orig_path: orig,
                        at: now,
                    },
                );
                if !g.flusher_running {
                    g.flusher_running = true;
                    start_flusher = true;
                }
            }
        }
    }

    if start_flusher {
        let st = Arc::clone(state);
        let cb = Arc::clone(cb);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(40));
            let ready: Vec<(String, &'static str)> = {
                let mut g = st.lock().unwrap();
                let mut out = Vec::new();
                let mut keep = HashMap::new();
                for (k, pev) in g.pending.drain() {
                    if pev.at.elapsed() >= Duration::from_millis(120) {
                        // What counts is where the file stands once events settle: an atomic swap
                        // that just finished is a "change"; a file renamed away (reported as a
                        // modify of the old name) or deleted is gone.
                        let final_kind = if Path::new(&pev.orig_path).exists() {
                            "change"
                        } else {
                            "unlink"
                        };
                        out.push((pev.orig_path, final_kind));
                    } else {
                        keep.insert(k, pev);
                    }
                }
                g.pending = keep;
                if g.pending.is_empty() && out.is_empty() {
                    g.flusher_running = false;
                    return;
                }
                out
            };
            for (path, kind) in ready {
                cb(path, kind);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn next(rx: &mpsc::Receiver<(String, &'static str)>) -> Option<(String, &'static str)> {
        rx.recv_timeout(Duration::from_secs(3)).ok()
    }

    #[test]
    fn rename_away_is_unlink_and_atomic_save_is_change() {
        let dir = std::env::temp_dir().join(format!("mdv-watch-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("note.md");
        std::fs::write(&file, "a").unwrap();
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let w = FileWatchers::new(move |p, k| {
            let _ = tx.lock().unwrap().send((p, k));
        });
        let fp = file.to_string_lossy().into_owned();
        w.add(&fp);
        std::thread::sleep(Duration::from_millis(200));

        // Atomic save: write a temp file, then replace the original.
        let tmp = dir.join("note.md.tmp");
        std::fs::write(&tmp, "b").unwrap();
        std::fs::rename(&tmp, &file).unwrap();
        assert_eq!(next(&rx), Some((fp.clone(), "change")));

        // Renamed away: the watched path no longer exists.
        std::fs::rename(&file, dir.join("moved.md")).unwrap();
        assert_eq!(next(&rx), Some((fp.clone(), "unlink")));

        w.clear();
        let _ = std::fs::remove_dir_all(&dir);
    }
}