//! The registry of apps, saved as apps.json in the app's config folder.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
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

pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("{nanos:x}")
}

/// Suggest a name, start command and URL from what's in a project folder.
pub fn detect(dir: &Path) -> AppEntry {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut entry = AppEntry {
        name,
        dir: dir.to_string_lossy().to_string(),
        ..Default::default()
    };

    let pkg = dir.join("package.json");
    if let Ok(text) = fs::read_to_string(&pkg) {
        let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let pm = if dir.join("pnpm-lock.yaml").exists() {
            "pnpm"
        } else if dir.join("yarn.lock").exists() {
            "yarn"
        } else if dir.join("bun.lockb").exists() || dir.join("bun.lock").exists() {
            "bun"
        } else {
            "npm"
        };
        let scripts = json.get("scripts");
        let script = ["dev", "start", "serve", "preview"]
            .into_iter()
            .find(|s| scripts.and_then(|x| x.get(*s)).is_some());
        if let Some(s) = script {
            entry.command = if pm == "npm" && s != "start" {
                format!("npm run {s}")
            } else {
                format!("{pm} {s}")
            };
        }
        let has_dep = |d: &str| {
            ["dependencies", "devDependencies"]
                .iter()
                .any(|k| json.get(k).and_then(|x| x.get(d)).is_some())
        };
        entry.url = if has_dep("vite") {
            "http://localhost:5173".into()
        } else if has_dep("@angular/core") {
            "http://localhost:4200".into()
        } else if has_dep("astro") {
            "http://localhost:4321".into()
        } else {
            "http://localhost:3000".into()
        };
        if let Some(n) = json.get("name").and_then(|n| n.as_str()) {
            if !n.is_empty() {
                entry.name = n.to_string();
            }
        }
        return entry;
    }

    let python = python_for(dir);
    if dir.join("manage.py").exists() {
        entry.command = format!("{python} manage.py runserver");
        entry.url = "http://localhost:8000".into();
    } else if let Some(f) = ["app.py", "main.py", "server.py"]
        .into_iter()
        .find(|f| dir.join(f).exists())
    {
        entry.command = format!("{python} {f}");
        entry.url = if f == "app.py" {
            "http://localhost:5000".into()
        } else {
            "http://localhost:8000".into()
        };
    } else if dir.join("index.html").exists() {
        entry.command = format!("{python} -m http.server 8080");
        entry.url = "http://localhost:8080".into();
    }
    entry
}

/// Use the project's own virtualenv if it has one.
fn python_for(dir: &Path) -> String {
    for venv in [".venv", "venv"] {
        let win: PathBuf = [venv, "Scripts", "python.exe"].iter().collect();
        let unix: PathBuf = [venv, "bin", "python"].iter().collect();
        if cfg!(windows) && dir.join(&win).exists() {
            return win.to_string_lossy().to_string();
        }
        if !cfg!(windows) && dir.join(&unix).exists() {
            return unix.to_string_lossy().to_string();
        }
    }
    if cfg!(windows) { "python" } else { "python3" }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_vite_project() {
        let dir = std::env::temp_dir().join(format!("lh-test-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"name":"my-site","scripts":{"dev":"vite"},"devDependencies":{"vite":"^6"}}"#,
        )
        .unwrap();
        let e = detect(&dir);
        assert_eq!(e.name, "my-site");
        assert_eq!(e.command, "npm run dev");
        assert_eq!(e.url, "http://localhost:5173");
        fs::remove_dir_all(&dir).unwrap();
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
        }];
        save(&path, &apps).unwrap();
        let back = load(&path);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].env.get("PORT").map(String::as_str), Some("4000"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
