//! The Windows-only corners of being a window and a command line in one exe: consoles, files that
//! Windows quietly puts somewhere else, and noticing an open localhostel that can't be asked.

use std::fs;
use std::path::Path;

/// For the window: don't stay tied to the terminal it was typed in. The shell would wait for it,
/// and closing the terminal would take localhostel and every app it runs down with it. So start a
/// second copy that has no console, and say so, for this one to end.
#[cfg(windows)]
pub fn relaunched_without_console() -> bool {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

    let mut pids = [0u32; 2];
    let sharing = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 2) };
    if sharing == 0 || cfg!(debug_assertions) {
        // No console, the usual case. Or `tauri dev`, which needs this process to stay.
        return false;
    }
    if sharing > 1 {
        // The copy mustn't hold on to a pipe someone is reading our output from.
        for std in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            unsafe { SetHandleInformation(GetStdHandle(std), HANDLE_FLAG_INHERIT, 0) };
        }
        let copy = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .creation_flags(DETACHED_PROCESS)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
        });
        if copy.is_ok() {
            return true;
        }
    }
    // A console of our own: a Windows that doesn't know the setting in app.manifest made one.
    unsafe { FreeConsole() };
    false
}

#[cfg(not(windows))]
pub fn relaunched_without_console() -> bool {
    false
}

/// Programs started by an app from the Microsoft Store or an MSIX package (the Claude desktop app
/// is one) can have their files under AppData kept in a private folder of that app, while every
/// path still looks normal. Nothing about the process shows it: it has no package identity of its
/// own. What does tell is asking Windows where an open file really is.
#[cfg(windows)]
fn private_path(file: &fs::File, asked: &Path) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

    let mut buf = vec![0u16; 32768];
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    let real = String::from_utf16_lossy(buf.get(..len)?);
    let private = |p: &str| {
        let p = p.to_lowercase();
        p.contains("\\packages\\") && p.contains("\\localcache\\")
    };
    if !private(&real) || private(&asked.to_string_lossy()) {
        return None;
    }
    let folder = Path::new(real.trim_start_matches(r"\\?\")).parent()?;
    Some(folder.to_string_lossy().to_string())
}

#[cfg(not(windows))]
fn private_path(_file: &fs::File, _asked: &Path) -> Option<String> {
    None
}

/// Is what we read at `path` a private copy? Gives the private folder.
pub fn reads_private_copy(path: &Path) -> Option<String> {
    private_path(&fs::File::open(path).ok()?, path)
}

/// Would a new file in `dir` land in a private copy? Tries it with an empty file, and leaves
/// nothing behind.
pub fn writes_go_private(dir: &Path) -> Option<String> {
    let had_dir = dir.is_dir();
    fs::create_dir_all(dir).ok()?;
    let probe = dir.join(format!("probe-{}.tmp", crate::store::new_id()));
    let real = fs::File::create(&probe)
        .ok()
        .and_then(|f| private_path(&f, &probe));
    let _ = fs::remove_file(&probe);
    if real.is_some() && !had_dir {
        let _ = fs::remove_dir(dir);
    }
    real
}

/// Is a localhostel window open? Asked only when nothing answers on the pipe: it's then a version
/// from before the command line, which would overwrite whatever is written behind its back.
#[cfg(windows)]
pub fn window_open() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};

    let title = wide("localhostel");
    let mut window = std::ptr::null_mut();
    loop {
        window = unsafe {
            FindWindowExW(
                std::ptr::null_mut(),
                window,
                std::ptr::null(),
                title.as_ptr(),
            )
        };
        if window.is_null() {
            return false;
        }
        // Other programs' windows can have that title too, like Explorer in a folder named so.
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let known = unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            !process.is_null() && {
                let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
                CloseHandle(process);
                ok != 0
            }
        };
        let exe = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let file = exe.rsplit('\\').next().unwrap_or_default();
        if known && file.contains("localhostel") {
            return true;
        }
    }
}

#[cfg(not(windows))]
pub fn window_open() -> bool {
    false
}

#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_cleans_up() {
        // Not under AppData, so it's never private.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("probe-test-{}", crate::store::new_id()));
        assert_eq!(writes_go_private(&dir), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(&dir).unwrap();
    }
}
