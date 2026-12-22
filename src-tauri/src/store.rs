//! The registry of apps, saved as apps.json in the app's config folder.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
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

/// The folder name Tauri gives the app, from `identifier` in tauri.conf.json.
const IDENTIFIER: &str = "com.linnathoncode.localhostel";

/// Another folder for apps.json, for tests: everything that touches the list, the open app and
/// the command line alike, then uses that folder and leaves the real list alone.
pub fn data_dir_override() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALHOSTEL_DATA_DIR").filter(|d| !d.is_empty())?;
    std::path::absolute(dir).ok()
}

pub fn registry_path() -> Result<PathBuf, String> {
    let dir = match data_dir_override() {
        Some(dir) => dir,
        None => dirs::config_dir()
            .ok_or("Windows didn't say where the AppData folder is")?
            .join(IDENTIFIER),
    };
    Ok(dir.join("apps.json"))
}

pub fn load(path: &Path) -> Vec<AppEntry> {
    read(path).ok().flatten().unwrap_or_default()
}

/// The saved list: None when there's no file yet, an error when there is one that can't be read.
pub fn read(path: &Path) -> Result<Option<Vec<AppEntry>>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Can't read {}: {e}", path.display())),
    };
    // Some editors put a byte order mark in front.
    serde_json::from_str::<RegistryFile>(text.trim_start_matches('\u{feff}'))
        .map(|r| Some(r.apps))
        .map_err(|e| format!("{} isn't valid: {e}", path.display()))
}

/// Held while the list is read, changed and written, so two writers take turns. Released when
/// dropped, or by the system if the process dies.
pub struct Lock(#[allow(dead_code)] Option<fs::File>);

pub fn lock(path: &Path) -> Result<Lock, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|e| format!("Can't write next to {}: {e}", path.display()))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock(Some(file))),
            Err(fs::TryLockError::WouldBlock) if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err("Another program has been changing the list for too long".into())
            }
            // A drive that can't lock files.
            Err(fs::TryLockError::Error(_)) => return Ok(Lock(None)),
        }
    }
}

/// Read the list, change it and save it, as the holder of the lock. `known` is used when the file
/// is missing or broken; without it, a broken file is left as it is.
pub fn change<T>(
    _lock: &Lock,
    path: &Path,
    known: Option<&[AppEntry]>,
    edit: impl FnOnce(&mut Vec<AppEntry>) -> Result<T, String>,
) -> Result<(Vec<AppEntry>, T), String> {
    let on_disk = match (read(path), known) {
        (Err(e), None) => return Err(e),
        (found, _) => found.ok().flatten(),
    };
    let mut apps = match &on_disk {
        Some(apps) => apps.clone(),
        None => known.unwrap_or_default().to_vec(),
    };
    let out = edit(&mut apps)?;
    if on_disk.as_ref() != Some(&apps) {
        save(path, &apps)?;
    }
    Ok((apps, out))
}

/// Put a new app at the end of the list, or an edited one back in its place.
pub fn upsert(apps: &mut Vec<AppEntry>, mut app: AppEntry) -> AppEntry {
    if app.id.is_empty() {
        app.id = new_id();
    }
    match apps.iter_mut().find(|a| a.id == app.id) {
        Some(slot) => *slot = app.clone(),
        None => apps.push(app.clone()),
    }
    app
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

/// `migrate` from where the old name kept its list, which is only ever next to the real folder.
pub fn migrate_old_name(path: &Path) {
    if data_dir_override().is_some() {
        return;
    }
    if let Some(root) = path.parent().and_then(Path::parent) {
        let old = root.join("com.linnathoncode.localhotel").join("apps.json");
        migrate(path, &old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> AppEntry {
        AppEntry {
            id: id.into(),
            name: id.into(),
            dir: "/tmp".into(),
            command: "echo hi".into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_folder_name_is_the_one_tauri_uses() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
    }

    #[test]
    fn a_change_keeps_what_others_wrote() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        save(&path, &[entry("a"), entry("b")]).unwrap();
        // Our copy is behind the file: it has never seen "b".
        let held = lock(&path).unwrap();
        let known = [entry("a")];
        let (now, _) = change(&held, &path, Some(&known), |apps| {
            Ok(upsert(apps, entry("c")))
        })
        .unwrap();
        drop(held);
        let ids: Vec<_> = now.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(load(&path), now);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_not_overwritten_from_outside() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        let held = lock(&path).unwrap();
        fs::write(&path, "{ oops").unwrap();
        assert!(change(&held, &path, None, |apps| Ok(upsert(apps, entry("a")))).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ oops");
        // With a byte order mark it's still fine.
        fs::write(&path, "\u{feff}{\"apps\":[]}").unwrap();
        assert_eq!(read(&path), Ok(Some(vec![])));
        drop(held);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn many_writers_lose_nothing() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        let path = dir.join("apps.json");
        std::thread::scope(|s| {
            for i in 0..12 {
                let path = &path;
                s.spawn(move || {
                    let held = lock(path).unwrap();
                    let app = entry(&i.to_string());
                    change(&held, path, None, |apps| Ok(upsert(apps, app))).unwrap();
                });
            }
        });
        assert_eq!(load(&path).len(), 12);
        fs::remove_dir_all(&dir).unwrap();
    }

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
