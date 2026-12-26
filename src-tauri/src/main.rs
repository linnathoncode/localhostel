// A console program on purpose: PowerShell and cmd don't wait for a "windows" one, so its command
// line (cli.rs) couldn't answer them. app.manifest and win.rs keep the console window away.

mod cli;
mod discover;
mod git;
mod handoff;
mod icons;
mod output;
mod outside;
mod runner;
mod store;
mod theme;
mod update;
mod win;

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
    /// The git branch of each app's folder, by folder. Kept up to date by `watch_ports` too.
    branches: Mutex<HashMap<String, String>>,
    /// Who runs the apps whose port answers though localhostel didn't start them, by app id.
    outside: Mutex<HashMap<String, outside::Owner>>,
    /// Wakes `watch_ports` early, after something that may change a port's state.
    recheck: Mutex<Sender<()>>,
}

impl AppState {
    fn recheck_ports(&self) {
        let _ = self.recheck.lock().unwrap().send(());
    }

    /// Change the list and save it. Starts from what's in the file, so nothing another writer
    /// added is lost.
    fn change<T>(&self, edit: impl FnOnce(&mut Vec<AppEntry>) -> Res<T>) -> Res<T> {
        let mut apps = self.apps.lock().unwrap();
        let lock = store::lock(&self.registry_path)?;
        let (now, out) = store::change(&lock, &self.registry_path, Some(&apps), edit)?;
        *apps = now;
        Ok(out)
    }
}

/// How often the ports are checked when nothing else asks for it.
const PORT_CHECK_EVERY: Duration = Duration::from_millis(1000);

/// Check every app's port and git branch in the background, and tell the window when anything
/// changes. Runs from startup, so the first answers are usually in before the window asks.
fn watch_ports(handle: AppHandle, wake: mpsc::Receiver<()>) {
    let mut first = true;
    loop {
        let state = handle.state::<AppState>();
        let apps = state.apps.lock().unwrap().clone();
        let on: HashMap<String, String> = apps
            .iter()
            .filter_map(|a| Some((a.dir.clone(), git::branch(Path::new(&a.dir))?)))
            .collect();
        let switched = {
            let mut branches = state.branches.lock().unwrap();
            let switched = *branches != on;
            *branches = on;
            switched
        };
        let mut urls: Vec<String> = apps
            .iter()
            .filter(|a| !a.url.is_empty())
            .map(|a| a.url.clone())
            .collect();
        urls.sort();
        urls.dedup();
        let found = runner::probe_all(&urls);
        let strangers: Vec<&AppEntry> = apps
            .iter()
            .filter(|a| found.get(&a.url) == Some(&true) && !state.runner.is_running(&a.id))
            .collect();
        let owners: HashMap<String, outside::Owner> = if strangers.is_empty() {
            HashMap::new()
        } else {
            let look = outside::Look::now();
            strangers
                .iter()
                .filter_map(|a| Some((a.id.clone(), look.owner(&a.url, &a.dir)?)))
                .collect()
        };
        let handed_over = {
            let mut outside = state.outside.lock().unwrap();
            let handed_over = *outside != owners;
            *outside = owners;
            handed_over
        };
        let changed = {
            let mut listening = state.listening.lock().unwrap();
            let changed = *listening != found;
            *listening = found;
            changed
        };
        if changed || switched || handed_over || first {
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
    /// The git branch its folder is on. None without git.
    branch: Option<String>,
    /// Who runs it, when its port answers and localhostel didn't start it.
    outside: Option<outside::Owner>,
    /// It stopped by itself with an error, and its logs haven't been opened since.
    failed: bool,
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
    let branches = state.branches.lock().unwrap().clone();
    let outside = state.outside.lock().unwrap().clone();
    Ok(apps
        .into_iter()
        .map(|app| {
            let running = state.runner.is_running(&app.id);
            AppStatus {
                pid: state.runner.pid(&app.id),
                listening: listening.get(&app.url).copied().unwrap_or(false),
                branch: branches.get(&app.dir).cloned(),
                outside: outside.get(&app.id).filter(|_| !running).cloned(),
                failed: state.runner.failed(&app.id),
                running,
                app,
            }
        })
        .collect())
}

#[tauri::command]
async fn save_app(state: State<'_, AppState>, app: AppEntry) -> Res<AppEntry> {
    let mut app = clean(app)?;
    let app = state.change(move |apps| {
        if let Some(old) = apps.iter().find(|a| a.id == app.id) {
            store::settle_icon(&mut app, old);
        }
        Ok(store::upsert(apps, app))
    })?;
    state.recheck_ports();
    Ok(app)
}

#[tauri::command]
async fn remove_app(state: State<'_, AppState>, id: String) -> Res<()> {
    state.runner.stop(&id)?;
    state.runner.forget_logs(&id);
    state.change(|apps| {
        apps.retain(|a| a.id != id);
        Ok(())
    })?;
    state.recheck_ports();
    Ok(())
}

/// The ports that the other registered apps use, with their names.
fn ports_of_others(apps: &[AppEntry], except: &str) -> Vec<(u16, String, String)> {
    apps.iter()
        .filter(|a| a.id != except)
        .filter_map(|a| Some((runner::local_port(&a.url)?, a.name.clone(), a.id.clone())))
        .collect()
}

#[derive(Serialize)]
struct PortCheck {
    port: u16,
    /// Nothing listens there and no other registered app uses it.
    free: bool,
    /// The registered app that uses it, if one does.
    app: String,
    /// Something is listening on it right now.
    busy: bool,
    /// Free ports from the asked-for one upward, for the user to pick from.
    suggestions: Vec<u16>,
}

fn check(apps: &[AppEntry], port: u16, near: u16, except: &str) -> PortCheck {
    let others = ports_of_others(apps, except);
    let app = others
        .iter()
        .find(|(p, ..)| *p == port)
        .map(|(_, n, _)| n.clone())
        .unwrap_or_default();
    let busy = port != 0 && runner::port_in_use(port);
    let avoid: Vec<u16> = others.iter().map(|(p, ..)| *p).collect();
    PortCheck {
        port,
        free: port != 0 && app.is_empty() && !busy,
        app,
        busy,
        suggestions: runner::free_ports(near.max(1), 5, &avoid),
    }
}

/// Is `port` free for the app being registered or edited (`id`, empty for a new one)? Also lists
/// free ports from `near` (the framework's default) upward.
#[tauri::command]
async fn check_port(
    state: State<'_, AppState>,
    port: u16,
    near: u16,
    id: String,
) -> Res<PortCheck> {
    let apps = state.apps.lock().unwrap().clone();
    Ok(check(&apps, port, near, &id))
}

#[tauri::command]
async fn start_app(state: State<'_, AppState>, id: String) -> Res<()> {
    let app = find(&state, &id)?;
    // Check the port again first: something may have taken it since the app was registered.
    if let Some(port) = runner::local_port(&app.url) {
        let apps = state.apps.lock().unwrap().clone();
        let running_twin = ports_of_others(&apps, &id)
            .into_iter()
            .find(|(p, _, other)| *p == port && state.runner.is_running(other));
        if let Some((_, name, _)) = running_twin {
            let c = check(&apps, port, port, &id);
            return Err(format!(
                "Port {port} is in use by {name}, which is running. Stop {name}, or edit {} to use a free port{}.",
                app.name,
                list_ports(&c.suggestions)
            ));
        }
        if runner::port_in_use(port) {
            let c = check(&apps, port, port, &id);
            return Err(format!(
                "Something else on this computer is already using port {port}, so {} can't start there. Edit it to use a free port{}.",
                app.name,
                list_ports(&c.suggestions)
            ));
        }
    }
    state.runner.start(&app)?;
    state.recheck_ports();
    Ok(())
}

fn list_ports(ports: &[u16]) -> String {
    match ports {
        [] => String::new(),
        [one] => format!(", like {one}"),
        many => format!(
            ", like {}",
            many.iter()
                .take(3)
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[tauri::command]
async fn stop_app(state: State<'_, AppState>, id: String) -> Res<()> {
    state.runner.stop(&id)?;
    state.recheck_ports();
    Ok(())
}

/// Stop an app that something else started. The window asks the user first; `token` says which
/// process they were asked about.
#[tauri::command]
async fn stop_outside(state: State<'_, AppState>, id: String, token: String) -> Res<()> {
    let app = find(&state, &id)?;
    let done = outside::stop(&app.name, &app.url, &app.dir, &token);
    state.recheck_ports();
    done
}

#[tauri::command]
async fn app_logs(state: State<'_, AppState>, id: String, after: u64) -> Res<runner::Page> {
    Ok(state.runner.logs_after(&id, after))
}

#[tauri::command]
async fn clear_logs(state: State<'_, AppState>, id: String) -> Res<u64> {
    Ok(state.runner.clear_logs(&id))
}

/// Open a link from an app's output. The output can say anything, so only web pages.
#[tauri::command]
async fn open_link(app: tauri::AppHandle, url: String) -> Res<()> {
    if !is_web_link(&url) {
        return Err("Only http and https links can be opened from here".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

fn is_web_link(url: &str) -> bool {
    let rest = url.split_once("://").filter(|(scheme, _)| {
        ["http", "https"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
    });
    rest.is_some_and(|(_, rest)| !rest.is_empty())
        && !url.contains(|c: char| c.is_control() || c.is_whitespace() || c == '"')
}

/// Show a file from an app's output in its folder. Never opens the file itself.
#[tauri::command]
async fn show_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Res<()> {
    let file = local_file(&find(&state, &id)?.dir, &path)
        .ok_or_else(|| format!("Couldn't find {path}"))?;
    app.opener()
        .reveal_item_in_dir(file)
        .map_err(|e| e.to_string())
}

/// The file a path in the output means, seen from the app's folder, if it's there. Not one on
/// another computer (\\server\share): only looking for it would sign in to that server.
fn local_file(dir: &str, path: &str) -> Option<PathBuf> {
    let remote = |p: &str| p.starts_with(['/', '\\']) && p[1..].starts_with(['/', '\\']);
    if remote(path) {
        return None;
    }
    let file = std::path::absolute(Path::new(dir).join(path)).ok()?;
    file.exists().then_some(file)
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

/// Ask for a folder, then look for the ways to start what's in it.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Res<Option<discover::Discovery>> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    Ok(Some(discover::discover(&path)))
}

#[tauri::command]
async fn detect_folder(dir: String) -> Res<discover::Discovery> {
    let path = Path::new(dir.trim());
    if !path.is_dir() {
        return Err(format!("Folder not found: {dir}"));
    }
    Ok(discover::discover(path))
}

/// Look for a project's own icon. It comes back as it is on disk: the window makes it small, then
/// hands it to `set_found_icon`.
#[tauri::command]
async fn find_icon(dir: String, command: String) -> Res<icons::Icon> {
    Ok(icons::find(Path::new(dir.trim()), &command))
}

/// Keep an icon found in the background. Changes nothing when the app has one by now, the user
/// removed it, or the app's folder is no longer the one that was looked in.
#[tauri::command]
async fn set_found_icon(
    state: State<'_, AppState>,
    id: String,
    dir: String,
    icon: String,
) -> Res<()> {
    state.change(|apps| {
        store::set_found_icon(apps, &id, &dir, &icon);
        Ok(())
    })
}

#[tauri::command]
async fn registry_location(state: State<'_, AppState>) -> Res<String> {
    Ok(state.registry_path.to_string_lossy().to_string())
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        std::process::exit(cli::run(args));
    }
    if win::relaunched_without_console() {
        return;
    }
    if let Some(dir) = store::data_dir_override() {
        // Tests with their own list get their own browser profile too.
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir.join("webview"));
    }
    let theme = store::registry_path().map_or(theme::Theme::Light, |path| theme::load(&path));
    let mut context = tauri::generate_context!();
    for window in &mut context.config_mut().app.windows {
        theme.set_up(window);
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Found::default())
        .setup(move |app| {
            let registry_path = store::registry_path()?;
            // Listen for the command line before reading the list, both under the lock, so an
            // app it registers right now is either in the file already or handed to us.
            let lock = store::lock(&registry_path);
            let pipe = handoff::listen(&registry_path);
            store::migrate_old_name(&registry_path);
            let apps = store::load(&registry_path);
            drop(lock);
            if let Some(window) = app.get_webview_window("main") {
                theme::add_to_menu(window, registry_path.clone(), theme);
            }
            let (recheck, wake) = mpsc::channel();
            app.manage(AppState {
                registry_path,
                apps: Mutex::new(apps),
                runner: Runner::default(),
                listening: Mutex::new(HashMap::new()),
                branches: Mutex::new(HashMap::new()),
                outside: Mutex::new(HashMap::new()),
                recheck: Mutex::new(recheck),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || watch_ports(handle, wake));
            let handle = app.handle().clone();
            std::thread::spawn(move || handoff::serve(handle, pipe));
            let handle = app.handle().clone();
            std::thread::spawn(move || update::watch(handle));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_apps,
            save_app,
            remove_app,
            start_app,
            stop_app,
            stop_outside,
            app_logs,
            clear_logs,
            open_link,
            show_file,
            open_in_browser,
            open_folder,
            pick_folder,
            detect_folder,
            find_icon,
            set_found_icon,
            check_port,
            registry_location,
            update::newer_version,
            update::update,
        ])
        .build(context)
        .expect("error while building localhostel");

    app.run(|handle, event| {
        // Don't leave dev servers running after localhostel closes.
        if let RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<AppState>() {
                state.runner.stop_all();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_links_open() {
        for ok in ["http://localhost:5173/", "HTTPS://example.com/a?b=c#d"] {
            assert!(is_web_link(ok), "{ok}");
        }
        for bad in [
            "file:///C:/Windows/notepad.exe",
            "ms-settings:",
            "http://",
            "C:\\a.exe",
            "http://a b",
            "http://a\"b",
        ] {
            assert!(!is_web_link(bad), "{bad}");
        }
    }

    #[test]
    fn finds_files_from_the_apps_folder() {
        let dir = env!("CARGO_MANIFEST_DIR");
        let main = Path::new(dir).join("src").join("main.rs");
        assert_eq!(local_file(dir, "src/main.rs"), Some(main.clone()));
        assert_eq!(
            local_file(dir, "./icons/../src/main.rs"),
            Some(main.clone())
        );
        assert_eq!(local_file("elsewhere", &main.to_string_lossy()), Some(main));
        assert_eq!(local_file(dir, "src/gone.rs"), None);
        for remote in ["\\\\server\\share\\a", "//server/share/a", "\\/server/a"] {
            assert_eq!(local_file(dir, remote), None);
        }
    }
}
