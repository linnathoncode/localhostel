//! Light or dark. The choice is in the window's own menu, the one behind the icon in its title bar,
//! so the page has no switch. Light until someone picks another.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::utils::config::{Color, WindowConfig};

/// The page's dark --bg, shown until the page is there, so opening doesn't flash white.
const DARK: Color = Color(18, 18, 18, 255);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
    /// The same as Windows.
    System,
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    theme: Theme,
}

impl Theme {
    fn fixed(self) -> Option<tauri::Theme> {
        match self {
            Theme::Light => Some(tauri::Theme::Light),
            Theme::Dark => Some(tauri::Theme::Dark),
            Theme::System => None,
        }
    }

    fn background(self) -> Option<Color> {
        let dark = self == Theme::Dark || self == Theme::System && windows_is_dark();
        dark.then_some(DARK)
    }

    /// Before the window is made, so it's right from the start.
    pub fn set_up(self, window: &mut WindowConfig) {
        window.theme = self.fixed();
        window.background_color = self.background();
    }
}

fn file(registry_path: &Path) -> PathBuf {
    registry_path.with_file_name("settings.json")
}

pub fn load(registry_path: &Path) -> Theme {
    fs::read_to_string(file(registry_path))
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default()
        .theme
}

fn save(registry_path: &Path, theme: Theme) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Settings { theme }).map_err(|e| e.to_string())?;
    fs::write(file(registry_path), text).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn windows_is_dark() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let key = crate::win::wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = crate::win::wide("AppsUseLightTheme");
    let (mut light, mut size) = (1u32, 4u32);
    // Left at 1, light, when Windows has no such setting.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    light == 0
}

#[cfg(not(windows))]
fn windows_is_dark() -> bool {
    false
}

/// Add the choice to the window's menu. Call it on the thread the window lives on.
#[cfg(windows)]
pub fn add_to_menu(window: tauri::WebviewWindow, registry_path: PathBuf, now: Theme) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, GetSystemMenu, MF_POPUP, MF_SEPARATOR, MF_STRING,
    };

    let Ok(hwnd) = window.hwnd() else { return };
    let text = crate::win::wide;
    unsafe {
        let menu = GetSystemMenu(hwnd.0, 0);
        let themes = CreatePopupMenu();
        if menu.is_null() || themes.is_null() {
            return;
        }
        for (id, _, label) in CHOICES {
            AppendMenuW(themes, MF_STRING, id, text(label).as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_POPUP, themes as usize, text("Theme").as_ptr());
        // Lives as long as the window, which is as long as localhostel runs.
        let menu = Box::into_raw(Box::new(Menu {
            window,
            registry_path,
            themes,
        }));
        (*menu).check(now);
        SetWindowSubclass(hwnd.0, Some(on_message), 1, menu as usize);
    }
}

#[cfg(not(windows))]
pub fn add_to_menu(_window: tauri::WebviewWindow, _registry_path: PathBuf, _now: Theme) {}

/// Windows keeps the last four bits of these numbers, and everything from 0xF000, for itself.
#[cfg(windows)]
const CHOICES: [(usize, Theme, &str); 3] = [
    (0x1010, Theme::Light, "Light"),
    (0x1020, Theme::Dark, "Dark"),
    (0x1030, Theme::System, "Same as Windows"),
];

#[cfg(windows)]
struct Menu {
    window: tauri::WebviewWindow,
    registry_path: PathBuf,
    themes: windows_sys::Win32::UI::WindowsAndMessaging::HMENU,
}

#[cfg(windows)]
impl Menu {
    fn check(&self, theme: Theme) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CheckMenuRadioItem, MF_BYCOMMAND};
        let (first, last) = (CHOICES[0].0 as u32, CHOICES[2].0 as u32);
        for (id, choice, _) in CHOICES {
            if choice == theme {
                unsafe { CheckMenuRadioItem(self.themes, first, last, id as u32, MF_BYCOMMAND) };
            }
        }
    }

    fn pick(&self, theme: Theme) {
        self.check(theme);
        let (window, path) = (self.window.clone(), self.registry_path.clone());
        // Not from inside the window's own message: changing the theme sends it more.
        std::thread::spawn(move || {
            let _ = window.set_background_color(theme.background());
            let _ = window.set_theme(theme.fixed());
            if let Err(e) = save(&path, theme) {
                eprintln!("The theme couldn't be saved: {e}");
            }
        });
    }
}

#[cfg(windows)]
unsafe extern "system" fn on_message(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    menu: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND;

    if message == WM_SYSCOMMAND {
        if let Some((_, theme, _)) = CHOICES.iter().find(|(id, ..)| *id == wparam & 0xfff0) {
            (*(menu as *const Menu)).pick(*theme);
            return 0;
        }
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_theme_and_starts_light() {
        let dir = std::env::temp_dir().join(format!("theme-test-{}", crate::store::new_id()));
        fs::create_dir_all(&dir).unwrap();
        let registry = dir.join("apps.json");
        assert_eq!(load(&registry), Theme::Light);
        for theme in [Theme::Dark, Theme::System, Theme::Light] {
            save(&registry, theme).unwrap();
            assert_eq!(load(&registry), theme);
        }
        for broken in ["", "{}", r#"{"theme":"pink"}"#] {
            fs::write(file(&registry), broken).unwrap();
            assert_eq!(load(&registry), Theme::Light, "{broken}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_dark_window_is_dark_before_the_page_is() {
        let mut window = WindowConfig::default();
        Theme::Dark.set_up(&mut window);
        assert_eq!(window.theme, Some(tauri::Theme::Dark));
        assert_eq!(window.background_color, Some(DARK));
        Theme::Light.set_up(&mut window);
        assert_eq!(window.theme, Some(tauri::Theme::Light));
        assert_eq!(window.background_color, None);
    }
}
