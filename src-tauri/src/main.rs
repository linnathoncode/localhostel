// No console window behind the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod runner;
mod store;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use runner::Runner;
use store::AppEntry;

struct AppState {
    registry_path: PathBuf,
    apps: Mutex<Vec<AppEntry>>,
    runner: Runner,
    /// Which URLs answered on the last port check. Kept up to date by `watch_ports`, so
    /// listing the apps never waits on the network.
    listening: Mutex<HashMap<String, bool>>,
    /// Wakes `watch_ports` early, after something that may change a port's state.
    recheck: Mutex<Sender<()>>,
}

impl AppState {
    fn recheck_ports(&self) {
        let _ = self.recheck.lock().unwrap().send(());
    }
}

/// How often the ports are checked when nothing else asks for it.
const PORT_CHECK_EVERY: Duration = Duration::from_millis(1000);

/// Check every app's port in the background, all at once, and tell the window when anything
/// changes. Runs from startup, so the first answers are usually in before the window asks.
fn watch_ports(handle: AppHandle, wake: mpsc::Receiver<()>) {
    let mut first = true;
    loop {
        let state = handle.state::<AppState>();
        let mut urls: Vec<String> = state
            .apps
            .lock()
            .unwrap()
            .iter()
            .filter(|a| !a.url.is_empty())
            .map(|a| a.url.clone())
            .collect();
        urls.sort();
        urls.dedup();
        let found = runner::probe_all(&urls);
        let changed = {
            let mut listening = state.listening.lock().unwrap();
            let changed = *listening != found;
            *listening = found;
            changed
        };
        if changed || first {
            let _ = handle.emit("apps-changed", ());
        }
        first = false;
        match wake.recv_timeout(PORT_CHECK_EVERY) {
            Ok(()) => while wake.try_recv().is_ok() {},
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[derive(Serialize)]
struct AppStatus {
    #[serde(flatten)]
    app: AppEntry,
    running: bool,
    pid: Option<u32>,
    /// Something answers on the app's URL port (started by us or not).
    listening: bool,
}

type Res<T> = Result<T, String>;

fn find(state: &AppState, id: &str) -> Res<AppEntry> {
    state
        .apps
        .lock()
        .unwrap()
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or_else(|| "That app is no longer registered".to_string())
}

fn clean(mut app: AppEntry) -> Res<AppEntry> {
    app.name = app.name.trim().to_string();
    app.dir = app.dir.trim().to_string();
    app.command = app.command.trim().to_string();
    app.url = app.url.trim().to_string();
    if app.name.is_empty() {
        return Err("Give the app a name".into());
    }
    if app.dir.is_empty() {
        return Err("Pick the app's folder".into());
    }
    if app.command.is_empty() {
        return Err("Add a start command, like npm run dev".into());
    }
    if !app.url.is_empty() && !app.url.contains("://") {
        app.url = format!("http://{}", app.url);
    }
    Ok(app)
}

#[tauri::command]
async fn list_apps(state: State<'_, AppState>) -> Res<Vec<AppStatus>> {
    let apps = state.apps.lock().unwrap().clone();
    let listening = state.listening.lock().unwrap().clone();
    Ok(apps
        .into_iter()
        .map(|app| {
            let running = state.runner.is_running(&app.id);
            AppStatus {
                pid: state.runner.pid(&app.id),
                listening: listening.get(&app.url).copied().unwrap_or(false),
                running,
                app,
            }
        })
        .collect())
}

#[tauri::command]
async fn save_app(state: State<'_, AppState>, app: AppEntry) -> Res<AppEntry> {
    let mut app = clean(app)?;
    let mut apps = state.apps.lock().unwrap();
    if app.id.is_empty() {
        app.id = store::new_id();
        apps.push(app.clone());
    } else if let Some(slot) = apps.iter_mut().find(|a| a.id == app.id) {
        *slot = app.clone();
    } else {
        apps.push(app.clone());
    }
    store::save(&state.registry_path, &apps)?;
    drop(apps);
    state.recheck_ports();
    Ok(app)
}

#[tauri::command]
async fn remove_app(state: State<'_, AppState>, id: String) -> Res<()> {
    state.runner.stop(&id)?;
    state.runner.clear_logs(&id);
    let mut apps = state.apps.lock().unwrap();
    apps.retain(|a| a.id != id);
    store::save(&state.registry_path, &apps)?;
    drop(apps);
    state.recheck_ports();
    Ok(())
}

#[tauri::command]
async fn start_app(state: State<'_, AppState>, id: String) -> Res<()> {
    let app = find(&state, &id)?;
    state.runner.start(&app)?;
    state.recheck_ports();
    Ok(())
}

#[tauri::command]
async fn stop_app(state: State<'_, AppState>, id: String) -> Res<()> {
    state.runner.stop(&id)?;
    state.recheck_ports();
    Ok(())
}

#[tauri::command]
async fn app_logs(state: State<'_, AppState>, id: String) -> Res<Vec<String>> {
    Ok(state.runner.logs_for(&id))
}

#[tauri::command]
async fn open_in_browser(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let entry = find(&state, &id)?;
    if entry.url.is_empty() {
        return Err("This app has no URL yet. Edit it to add one.".into());
    }
    app.opener()
        .open_url(entry.url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_folder(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let entry = find(&state, &id)?;
    app.opener()
        .open_path(entry.dir, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Ask for a folder, then suggest a name, command and URL from what's in it.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Res<Option<AppEntry>> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    Ok(Some(store::detect(&path)))
}

#[tauri::command]
async fn detect_folder(dir: String) -> Res<AppEntry> {
    let path = Path::new(dir.trim());
    if !path.is_dir() {
        return Err(format!("Folder not found: {dir}"));
    }
    Ok(store::detect(path))
}

#[tauri::command]
async fn registry_location(state: State<'_, AppState>) -> Res<String> {
    Ok(state.registry_path.to_string_lossy().to_string())
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let registry_path = dir.join("apps.json");
            let apps = store::load(&registry_path);
            let (recheck, wake) = mpsc::channel();
            app.manage(AppState {
                registry_path,
                apps: Mutex::new(apps),
                runner: Runner::default(),
                listening: Mutex::new(HashMap::new()),
                recheck: Mutex::new(recheck),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || watch_ports(handle, wake));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_apps,
            save_app,
            remove_app,
            start_app,
            stop_app,
            app_logs,
            open_in_browser,
            open_folder,
            pick_folder,
            detect_folder,
            registry_location,
        ])
        .build(tauri::generate_context!())
        .expect("error while building localhotel");

    app.run(|handle, event| {
        // Don't leave dev servers running after localhotel closes.
        if let RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                state.runner.stop_all();
            }
        }
    });
}
