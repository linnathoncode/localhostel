//! Notices a newer release on GitHub, and installs it when it can. The page of the latest release
//! forwards to the page of its version, so one small request says enough.
//!
//! Installing needs the release to be signed: `plugins.updater.pubkey` in tauri.conf.json, and its
//! private half in the repo's secrets. Without them, and for a copy the installer didn't put there,
//! it opens the release page.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;

/// Where to ask. A build for tests can ask its own server instead.
const SITE: &str = match option_env!("LOCALHOSTEL_TEST_RELEASES") {
    Some(site) => site,
    None => "https://github.com",
};
const PATH: &str = "/linnathoncode/localhostel/releases/latest";
const PAGE: &str = "https://github.com/linnathoncode/localhostel/releases/latest";

const AGAIN: Duration = Duration::from_secs(24 * 60 * 60);
const AFTER_FAILURE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Serialize)]
pub struct Newer {
    version: String,
    /// It can be installed from here. Otherwise the release page opens.
    installs: bool,
}

#[derive(Default)]
pub struct Found(Mutex<Option<Newer>>);

/// Look now and then in the background, until there is something to show.
pub fn watch(app: AppHandle) {
    loop {
        let pause = match latest_page() {
            Some(page) => {
                let current = app.package_info().version.to_string();
                if let Some(version) = version_in(&page).filter(|v| is_newer(v, &current)) {
                    let newer = Newer {
                        version: version.to_string(),
                        installs: installs(&app),
                    };
                    *app.state::<Found>().0.lock().unwrap() = Some(newer);
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || add_to_menu(&handle));
                    return;
                }
                AGAIN
            }
            None => AFTER_FAILURE,
        };
        std::thread::sleep(pause);
    }
}

/// Its number in the window's menu, next to the ones in theme.rs.
#[cfg(windows)]
const IN_MENU: usize = 0x1040;

/// Add it to the window's menu, below Theme. Call it on the thread the window lives on.
#[cfg(windows)]
fn add_to_menu(app: &AppHandle) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{AppendMenuW, GetSystemMenu, MF_STRING};

    let Some(Ok(hwnd)) = app.get_webview_window("main").map(|window| window.hwnd()) else {
        return;
    };
    let Some(newer) = app.state::<Found>().0.lock().unwrap().clone() else {
        return;
    };
    let label = crate::win::wide(&format!("Update to {}", newer.version));
    unsafe {
        AppendMenuW(GetSystemMenu(hwnd.0, 0), MF_STRING, IN_MENU, label.as_ptr());
        // Lives as long as the window, which is as long as localhostel runs.
        let app = Box::into_raw(Box::new(app.clone()));
        SetWindowSubclass(hwnd.0, Some(on_message), 2, app as usize);
    }
}

#[cfg(not(windows))]
fn add_to_menu(_app: &AppHandle) {}

#[cfg(windows)]
unsafe extern "system" fn on_message(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    app: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND;

    if message == WM_SYSCOMMAND && wparam & 0xfff0 == IN_MENU {
        let _ = (*(app as *const AppHandle)).emit("update-picked", ());
        return 0;
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

#[tauri::command]
pub async fn newer_version(app: AppHandle) -> Option<Newer> {
    app.state::<Found>().0.lock().unwrap().clone()
}

#[tauri::command]
pub async fn update(app: AppHandle) -> Result<(), String> {
    if installs(&app) {
        match install(&app).await {
            // Not reached after an install: the installer closes localhostel and opens the new one.
            Ok(true) => return Ok(()),
            // That release has no signed files, so get it by hand.
            Ok(false) => {}
            Err(e) => return Err(format!("Couldn't install the update: {e}")),
        }
    }
    app.opener()
        .open_url(PAGE, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Download the signed installer and run it. False when the release has none.
async fn install(app: &AppHandle) -> tauri_plugin_updater::Result<bool> {
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .on_before_exit(move || {
            // This way out skips RunEvent::Exit, which is where the running projects are stopped.
            handle.state::<crate::AppState>().runner.stop_all();
            handle.cleanup_before_exit();
        })
        .build()?;
    let found = match updater.check().await {
        Ok(found) => found,
        Err(tauri_plugin_updater::Error::ReleaseNotFound) => None,
        Err(e) => return Err(e),
    };
    let Some(update) = found else {
        return Ok(false);
    };
    update.download_and_install(|_, _| {}, || {}).await?;
    Ok(true)
}

fn installs(app: &AppHandle) -> bool {
    let signed = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater["pubkey"].as_str())
        .is_some_and(|key| !key.is_empty());
    // The installer leaves its uninstaller next to the exe. The exe on its own has none.
    signed && std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

/// The version at the end of a release page's address. None when there is no release yet.
fn version_in(page: &str) -> Option<&str> {
    let version = page.split_once("/releases/tag/v")?.1;
    numbers(version).map(|_| version)
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// Where the latest release's address forwards to. None when GitHub can't be reached.
#[cfg(windows)]
fn latest_page() -> Option<String> {
    use crate::win::wide;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;

    /// Closes itself. The calls below take a missing one and just fail.
    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    let (secure, host) = match SITE.split_once("://")? {
        ("https", host) => (WINHTTP_FLAG_SECURE, host),
        (_, host) => (0, host),
    };
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host, 443),
    };
    let (agent, host, verb, path) = (wide("localhostel"), wide(host), wide("HEAD"), wide(PATH));
    let mut text = [0u16; 512];
    let mut size = std::mem::size_of_val(&text) as u32;
    let found = unsafe {
        let session = Handle(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000);
        let connection = Handle(WinHttpConnect(session.0, host.as_ptr(), port, 0));
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            secure,
        ));
        let stay = WINHTTP_DISABLE_REDIRECTS;
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const stay).cast(),
            4,
        );
        WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(request.0, null_mut()) != 0
            && WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                text.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            ) != 0
    };
    found.then(|| String::from_utf16_lossy(&text[..size as usize / 2]))
}

#[cfg(not(windows))]
fn latest_page() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_from_a_release_page() {
        let page =
            |tag: &str| format!("https://github.com/linnathoncode/localhostel/releases/tag/{tag}");
        assert_eq!(version_in(&page("v0.2.0")), Some("0.2.0"));
        for other in ["nightly", "v1.2", "v1.2.3-beta", "v1.2.3.4", "v"] {
            assert_eq!(version_in(&page(other)), None, "{other}");
        }
        // Where it goes while there is no release.
        assert_eq!(
            version_in("https://github.com/linnathoncode/localhostel/releases"),
            None
        );
    }

    #[test]
    fn only_a_higher_version_is_newer() {
        for (version, than) in [("0.1.1", "0.1.0"), ("0.1.10", "0.1.9"), ("1.0.0", "0.9.9")] {
            assert!(is_newer(version, than));
            assert!(!is_newer(than, version));
        }
        assert!(!is_newer("0.1.0", "0.1.0"));
    }
}
