//! The registry of apps, saved as apps.json in the app's config folder.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct AppEntry {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Folder the command runs in.
    pub dir: String,
    /// e.g. "npm run dev" or "python manage.py runserver".
    pub command: String,
    /// e.g. "http://localhost:5173". Optional.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// A small picture shown next to the app, as a data: URL. Optional; the list falls back to
    /// the app's first letter.
    #[serde(default)]
    pub icon: String,
}

#[derive(Serialize, Deserialize, Default)]
struct RegistryFile {
    apps: Vec<AppEntry>,
}

pub fn load(path: &Path) -> Vec<AppEntry> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<RegistryFile>(&s).ok())
        .map(|r| r.apps)
        .unwrap_or_default()
}

pub fn save(path: &Path, apps: &[AppEntry]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&RegistryFile {
        apps: apps.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    // Write to a temp file first so a crash can't leave a half-written registry.
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The time, plus the process and a counter: the clock alone repeats when two are made at once.
pub fn new_id() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{:x}-{n:x}", std::process::id())
}

/// The app used to be called localhotel, and its config folder was named after it. On the first run
/// under the new name, copy the old registry over so every registered app is still there. The old
/// file stays where it was, untouched.
pub fn migrate(path: &Path, old: &Path) {
    if path.exists() || !old.is_file() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::copy(old, path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_the_old_registry_once() {
        let root = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let old = root.join("com.linnathoncode.localhotel").join("apps.json");
        let new = root.join("com.linnathoncode.localhostel").join("apps.json");
        let apps = vec![AppEntry {
            id: "a".into(),
            name: "A".into(),
            dir: "/tmp".into(),
            command: "echo hi".into(),
            ..Default::default()
        }];
        save(&old, &apps).unwrap();
        migrate(&new, &old);
        assert_eq!(load(&new).len(), 1);
        // Once the new one exists, the old one never overwrites it.
        save(&new, &[]).unwrap();
        migrate(&new, &old);
        assert_eq!(load(&new).len(), 0);
        assert!(old.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn saves_and_loads() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        let mut env = BTreeMap::new();
        env.insert("PORT".to_string(), "4000".to_string());
        let apps = vec![AppEntry {
            id: "a".into(),
            name: "A".into(),
            dir: "/tmp".into(),
            command: "echo hi".into(),
            url: "http://localhost:4000".into(),
            env,
            icon: "data:image/png;base64,AA==".into(),
        }];
        save(&path, &apps).unwrap();
        let back = load(&path);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].env.get("PORT").map(String::as_str), Some("4000"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
