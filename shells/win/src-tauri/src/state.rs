use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn default_settings() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("theme".into(), json!("system"));
    m.insert("zoom".into(), json!(1.0));
    m.insert("sidebar".into(), json!(true));
    m.insert("outline".into(), json!(true));
    m.insert("sidebarWidth".into(), json!(260));
    m.insert("outlineWidth".into(), json!(240));
    m.insert("peekWidth".into(), json!(440));
    m.insert("readingWidth".into(), json!("normal"));
    m.insert("inlineMedia".into(), json!(true));
    m.insert("chatView".into(), json!(true));
    m.insert("refClick".into(), json!("peek"));
    m.insert("showAllFiles".into(), json!(false));
    m.insert("selfIds".into(), json!([]));
    m.insert("editLayout".into(), json!("split"));
    m.insert("editSplit".into(), json!(0.5));
    m
}

fn default_state() -> Value {
    json!({
        "version": 1,
        "settings": Value::Object(default_settings()),
        "recent": [],
        "rootFolder": Value::Null,
        "window": { "width": 1360, "height": 900, "maximized": false },
        "session": []
    })
}

struct Inner {
    file: PathBuf,
    data: Value,
    dirty_since: Option<Instant>,
    saver_running: bool,
}

/// Persisted app state compatible with Electron's `%APPDATA%\MD Viewer\state.json`.
#[derive(Clone)]
pub struct StateStore {
    inner: Arc<Mutex<Inner>>,
}

impl StateStore {
    pub fn load(user_data_dir: &Path) -> Self {
        let file = user_data_dir.join("state.json");
        let mut data = default_state();

        if let Ok(raw_text) = fs::read_to_string(&file) {
            if let Ok(Value::Object(raw_obj)) = serde_json::from_str::<Value>(&raw_text) {
                if let Some(dst) = data.as_object_mut() {
                    let mut merged_settings = default_settings();
                    if let Some(Value::Object(raw_settings)) = raw_obj.get("settings") {
                        for (k, v) in raw_settings {
                            merged_settings.insert(k.clone(), v.clone());
                        }
                    }
                    for (k, v) in raw_obj {
                        if k != "settings" {
                            dst.insert(k, v);
                        }
                    }
                    dst.insert("settings".into(), Value::Object(merged_settings));
                }
            }
        }

        Self {
            inner: Arc::new(Mutex::new(Inner {
                file,
                data,
                dirty_since: None,
                saver_running: false,
            })),
        }
    }

    pub fn snapshot(&self) -> Value {
        self.inner.lock().unwrap().data.clone()
    }

    pub fn theme(&self) -> String {
        self.inner.lock().unwrap().data["settings"]["theme"]
            .as_str()
            .unwrap_or("system")
            .to_string()
    }

    pub fn zoom(&self) -> f64 {
        self.inner.lock().unwrap().data["settings"]["zoom"]
            .as_f64()
            .unwrap_or(1.0)
    }

    pub fn recent(&self) -> Vec<String> {
        self.inner.lock().unwrap().data["recent"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn patch(&self, partial: &Value) -> (String, bool) {
        let mut g = self.inner.lock().unwrap();
        let before_theme = g.data["settings"]["theme"]
            .as_str()
            .unwrap_or("system")
            .to_string();
        let mut settings_changed = false;

        if let Value::Object(p_obj) = partial {
            if let Some(Value::Object(p_settings)) = p_obj.get("settings") {
                settings_changed = true;
                if let Some(Value::Object(dst_settings)) = g.data.get_mut("settings") {
                    for (k, v) in p_settings {
                        dst_settings.insert(k.clone(), v.clone());
                    }
                }
            }
            if let Some(dst) = g.data.as_object_mut() {
                for (k, v) in p_obj {
                    if k != "settings" {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }

        let after_theme = g.data["settings"]["theme"]
            .as_str()
            .unwrap_or("system")
            .to_string();
        let theme_changed = after_theme != before_theme;
        drop(g);
        self.schedule_save();
        (
            if theme_changed {
                after_theme
            } else {
                String::new()
            },
            settings_changed,
        )
    }

    pub fn add_recent(&self, p: &str) -> Value {
        let mut g = self.inner.lock().unwrap();
        let key = p.to_lowercase();
        let mut list: Vec<Value> = vec![Value::String(p.to_string())];
        if let Some(arr) = g.data["recent"].as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if s.to_lowercase() != key {
                        list.push(Value::String(s.to_string()));
                        if list.len() >= 30 {
                            break;
                        }
                    }
                }
            }
        }
        let val = Value::Array(list);
        g.data["recent"] = val.clone();
        drop(g);
        self.schedule_save();
        val
    }

    pub fn remove_recent(&self, p: &str) -> Value {
        let mut g = self.inner.lock().unwrap();
        let key = p.to_lowercase();
        let list: Vec<Value> = g.data["recent"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|v| v.as_str().map(|s| s.to_lowercase() != key).unwrap_or(false))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let val = Value::Array(list);
        g.data["recent"] = val.clone();
        drop(g);
        self.schedule_save();
        val
    }

    fn schedule_save(&self) {
        let mut g = self.inner.lock().unwrap();
        g.dirty_since = Some(Instant::now());
        if g.saver_running {
            return;
        }
        g.saver_running = true;
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(120));
            let maybe_write = {
                let mut g = inner.lock().unwrap();
                match g.dirty_since {
                    Some(t) if t.elapsed() >= Duration::from_millis(400) => {
                        g.dirty_since = None;
                        Some((g.file.clone(), g.data.clone()))
                    }
                    Some(_) => None,
                    None => {
                        g.saver_running = false;
                        return;
                    }
                }
            };
            if let Some((file, data)) = maybe_write {
                write_atomic(&file, &data);
            }
        });
    }

    pub fn save_now(&self) {
        let (file, data) = {
            let mut g = self.inner.lock().unwrap();
            g.dirty_since = None;
            (g.file.clone(), g.data.clone())
        };
        write_atomic(&file, &data);
    }
}

fn write_atomic(file: &Path, data: &Value) {
    if let Some(parent) = file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = file.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string_pretty(data) {
        if fs::write(&tmp, s).is_ok() {
            let _ = fs::rename(&tmp, file);
        }
    }
}

/// Resolve user data directory: MDV_USER_DATA -> selftest temp dir -> %APPDATA%\MD Viewer.
pub fn resolve_user_data_dir(is_selftest: bool) -> PathBuf {
    if let Ok(v) = std::env::var("MDV_USER_DATA") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    if is_selftest {
        return std::env::temp_dir().join(format!("mdview-selftest-{}", std::process::id()));
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("MD Viewer");
    }
    std::env::temp_dir().join("MD Viewer")
}
