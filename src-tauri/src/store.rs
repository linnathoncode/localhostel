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
    /// How `icon` came to be: "found" in the project, "picked" by hand, or "removed" by hand, which
    /// keeps it empty. Empty in files from before this: an icon there counts as picked, and an app
    /// without one gets looked at.
    #[serde(default)]
    pub icon_choice: String,
}

/// Give an app the icon that was found for it, unless it has one by now, the user removed it, or
/// its folder changed since the look. Says whether anything changed.
pub fn set_found_icon(apps: &mut [AppEntry], id: &str, dir: &str, icon: &str) -> bool {
    let Some(app) = apps.iter_mut().find(|a| a.id == id) else {
        return false;
    };
    if !app.icon.is_empty()
        || app.icon_choice == "removed"
        || app.dir != dir
        || !icon.starts_with("data:image/")
    {
        return false;
    }
    app.icon = icon.to_string();
    app.icon_choice = "found".into();
    true
}

/// Fit a found icon to an edit that is about to be saved over `old`.
pub fn settle_icon(new: &mut AppEntry, old: &AppEntry) {
    if old.icon_choice != "found" {
        return;
    }
    if new.dir != old.dir {
        // It belonged to the old folder. Emptied, the new folder gets looked at.
        if new.icon_choice == "found" && new.icon == old.icon {
            new.icon.clear();
            new.icon_choice.clear();
        }
    } else if new.icon.is_empty() && new.icon_choice != "removed" {
        // It arrived while the form was open.
        new.icon = old.icon.clone();
        new.icon_choice = old.icon_choice.clone();
    }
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
            icon_choice: "picked".into(),
        }];
        save(&path, &apps).unwrap();
        let back = load(&path);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].env.get("PORT").map(String::as_str), Some("4000"));
        fs::remove_dir_all(&dir).unwrap();
    }

    const ICON: &str = "data:image/png;base64,AA==";

    #[test]
    fn loads_a_registry_from_before_icon_choices() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            &path,
            r#"{"apps":[
                {"id":"a","name":"A","dir":"C:\\a","command":"npm start","url":"http://localhost:1","env":{"K":"v"}},
                {"id":"b","name":"B","dir":"C:\\b","command":"npm start","url":"","env":{},"icon":"data:image/png;base64,Qg=="}
            ]}"#,
        )
        .unwrap();
        let mut apps = load(&path);
        assert_eq!(apps.len(), 2);
        assert!(set_found_icon(&mut apps, "a", "C:\\a", ICON));
        // An icon that was already there is never replaced.
        assert!(!set_found_icon(&mut apps, "b", "C:\\b", ICON));
        save(&path, &apps).unwrap();
        let back = load(&path);
        assert_eq!(
            (back[0].icon.as_str(), back[0].icon_choice.as_str()),
            (ICON, "found")
        );
        assert_eq!(
            (
                back[0].name.as_str(),
                back[0].dir.as_str(),
                back[0].command.as_str(),
                back[0].url.as_str()
            ),
            ("A", "C:\\a", "npm start", "http://localhost:1")
        );
        assert_eq!(back[0].env.get("K").map(String::as_str), Some("v"));
        assert_eq!(back[1].icon, "data:image/png;base64,Qg==");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_removed_icon_stays_removed() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        let app = AppEntry {
            id: "a".into(),
            dir: "C:\\a".into(),
            icon_choice: "removed".into(),
            ..Default::default()
        };
        save(&path, &[app]).unwrap();
        let mut apps = load(&path);
        assert!(!set_found_icon(&mut apps, "a", "C:\\a", ICON));
        assert_eq!(apps[0].icon, "");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn found_icons_follow_the_folder() {
        let old = AppEntry {
            dir: "C:\\a".into(),
            icon: ICON.into(),
            icon_choice: "found".into(),
            ..Default::default()
        };
        // Moved to another folder: look again.
        let mut moved = AppEntry {
            dir: "C:\\b".into(),
            ..old.clone()
        };
        settle_icon(&mut moved, &old);
        assert_eq!((moved.icon.as_str(), moved.icon_choice.as_str()), ("", ""));
        // Saved from a form that was opened before the icon was found.
        let mut stale = AppEntry {
            icon: String::new(),
            icon_choice: String::new(),
            ..old.clone()
        };
        settle_icon(&mut stale, &old);
        assert_eq!(stale.icon, ICON);
        // Removed or picked by hand: as the user left it.
        let mut removed = AppEntry {
            icon: String::new(),
            icon_choice: "removed".into(),
            ..old.clone()
        };
        settle_icon(&mut removed, &old);
        assert_eq!(removed.icon, "");
        let mut picked = AppEntry {
            dir: "C:\\b".into(),
            icon_choice: "picked".into(),
            ..old.clone()
        };
        settle_icon(&mut picked, &old);
        assert_eq!(picked.icon, ICON);
        // A look that finished after the folder changed.
        let mut apps = [moved];
        assert!(!set_found_icon(&mut apps, "", "C:\\a", ICON));
    }
}
