//! How the command line hands an app to the localhostel that's already open: one line of JSON each
//! way over a named pipe. Only programs of the same Windows user can open the pipe. It isn't a
//! localhost port, since any web page could send requests to one of those.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::cli::{self, Add, Added};
use crate::store::AppEntry;
use crate::{win, AppState};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Request {
    List,
    Add(Box<Add>),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    Apps(Vec<AppEntry>),
    Added(Box<Added>),
    /// The open localhostel keeps its list in a private copy (see win.rs); this is where.
    Private(String),
    Error(String),
}

/// No request is near this big; an app's picture is the largest part.
const MAX_LINE: u64 = 4 * 1024 * 1024;
/// How long the open app gets to answer. Saving takes a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(10);

fn answer(handle: &AppHandle, line: &str) -> Reply {
    let request = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(e) => {
            return Reply::Error(format!(
                "The open localhostel doesn't understand this version's requests ({e})"
            ))
        }
    };
    let state = handle.state::<AppState>();
    if let Some(real) = state
        .registry_path
        .parent()
        .and_then(win::writes_go_private)
    {
        return Reply::Private(real);
    }
    match request {
        Request::List => Reply::Apps(state.apps.lock().unwrap().clone()),
        Request::Add(add) => match state.change(|apps| cli::register(apps, *add)) {
            Ok(added) => {
                state.recheck_ports();
                let _ = handle.emit("apps-changed", ());
                Reply::Added(Box::new(added))
            }
            Err(e) => Reply::Error(e),
        },
    }
}

fn read_line(from: &std::fs::File) -> std::io::Result<String> {
    let mut line = String::new();
    BufReader::new(from.take(MAX_LINE)).read_line(&mut line)?;
    Ok(line)
}

fn write_line(mut to: &std::fs::File, what: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line)
}

/// A connection to the open localhostel.
pub struct Link(std::fs::File);

impl Link {
    pub fn ask(self, request: Request) -> Result<Reply, String> {
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let reply = write_line(&self.0, &request).and_then(|_| read_line(&self.0));
            let _ = done.send(reply);
        });
        match answer.recv_timeout(PATIENCE) {
            Ok(Ok(line)) => {
                serde_json::from_str(&line).map_err(|_| "localhostel is open but broke off".into())
            }
            Ok(Err(e)) => Err(format!("localhostel is open but broke off ({e})")),
            Err(_) => Err("localhostel is open but isn't answering".into()),
        }
    }
}

#[cfg(windows)]
pub use windows::{connect, listen, serve};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::ptr::null_mut;
    use std::time::Instant;

    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Security::Authorization::*;
    use windows_sys::Win32::Security::*;
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Pipes::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use crate::win::wide;

    /// The pipe's name, and the user it's for.
    pub struct Pipe {
        name: String,
        user: String,
        /// The end the next command line connects to; None while another window has the pipe.
        next: Option<File>,
    }

    /// The Windows user this process runs as, like S-1-5-21-...
    fn user_sid() -> Option<String> {
        unsafe {
            let mut token = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            // u64s, to be aligned for the pointer inside.
            let mut buf = [0u64; 32];
            let mut len = 0;
            let size = std::mem::size_of_val(&buf) as u32;
            let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size, &mut len);
            CloseHandle(token);
            if ok == 0 {
                return None;
            }
            sid_text((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)
        }
    }

    unsafe fn sid_text(sid: PSID) -> Option<String> {
        let mut text = null_mut();
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return None;
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Some(out)
    }

    /// One pipe per user and list, so a test with its own list never reaches the real app.
    fn pipe_name(registry: &Path, user: &str) -> String {
        let key = format!("{user}|{}", registry.to_string_lossy().to_lowercase());
        // FNV-1a: short, and the same in every version of localhostel.
        let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        });
        format!(r"\\.\pipe\localhostel-{hash:016x}")
    }

    fn create(name: &str, user: &str, first: bool) -> Option<File> {
        // Owned by the user, and open to nobody else.
        let rules = wide(&format!("O:{user}D:P(A;;GA;;;{user})"));
        unsafe {
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return None;
            }
            let security = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let first = if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
            let pipe = CreateNamedPipeW(
                wide(name).as_ptr(),
                PIPE_ACCESS_DUPLEX | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                &security,
            );
            LocalFree(descriptor);
            (pipe != INVALID_HANDLE_VALUE).then(|| File::from_raw_handle(pipe))
        }
    }

    /// Claim the pipe. From here on, the command line waits for `serve` instead of writing the
    /// file itself.
    pub fn listen(registry: &Path) -> Option<Pipe> {
        let user = user_sid()?;
        let name = pipe_name(registry, &user);
        let next = create(&name, &user, true);
        Some(Pipe { name, user, next })
    }

    /// Answer the command line for as long as the window is open.
    pub fn serve(handle: AppHandle, pipe: Option<Pipe>) {
        let Some(mut pipe) = pipe else { return };
        loop {
            let Some(end) = pipe.next.take() else {
                // A second window: the first one answers. Take over when it closes, with the
                // list as it left it.
                std::thread::sleep(Duration::from_secs(1));
                let state = handle.state::<AppState>();
                let mut apps = state.apps.lock().unwrap();
                let Ok(lock) = crate::store::lock(&state.registry_path) else {
                    continue;
                };
                pipe.next = create(&pipe.name, &pipe.user, true);
                if pipe.next.is_some() {
                    if let Ok(Some(saved)) = crate::store::read(&state.registry_path) {
                        *apps = saved;
                    }
                    drop((lock, apps));
                    let _ = handle.emit("apps-changed", ());
                }
                continue;
            };
            let connected = unsafe { ConnectNamedPipe(end.as_raw_handle(), null_mut()) != 0 }
                || std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_PIPE_CONNECTED as i32);
            // The next end first, so the pipe never looks closed in between.
            pipe.next = create(&pipe.name, &pipe.user, false);
            if !connected {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let handle = handle.clone();
            std::thread::spawn(move || {
                let Ok(line) = read_line(&end) else { return };
                let _ = write_line(&end, &answer(&handle, &line));
                unsafe {
                    FlushFileBuffers(end.as_raw_handle());
                    DisconnectNamedPipe(end.as_raw_handle());
                }
            });
        }
    }

    /// Reach the localhostel that has this list open. None when none does.
    pub fn connect(registry: &Path) -> Result<Option<Link>, String> {
        let user = user_sid().ok_or("Windows didn't say who the current user is")?;
        let name = pipe_name(registry, &user);
        let started = Instant::now();
        loop {
            let opened = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                // Whoever is on the other end can see who we are, but not act as us.
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(&name);
            let error = match opened {
                Ok(pipe) if owner(&pipe).as_deref() == Some(&user) => return Ok(Some(Link(pipe))),
                Ok(_) => return Err("Another user's program is posing as localhostel".into()),
                Err(e) => e,
            };
            match error.raw_os_error().map(|c| c as u32) {
                Some(ERROR_FILE_NOT_FOUND) => return Ok(None),
                Some(ERROR_PIPE_BUSY) if started.elapsed() < Duration::from_secs(5) => unsafe {
                    WaitNamedPipeW(wide(&name).as_ptr(), 500);
                },
                _ => {
                    return Err(format!(
                        "localhostel is open but can't be reached ({error})"
                    ))
                }
            }
        }
    }

    fn owner(pipe: &File) -> Option<String> {
        unsafe {
            let (mut sid, mut descriptor) = (null_mut(), null_mut());
            let failed = GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut sid,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            );
            if failed != 0 {
                return None;
            }
            let text = sid_text(sid);
            LocalFree(descriptor);
            text
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_request_and_its_answer_cross_the_pipe() {
            let registry = std::env::temp_dir().join(format!("lh-{}", crate::store::new_id()));
            assert!(connect(&registry).unwrap().is_none());
            let mut pipe = listen(&registry).unwrap();
            // Only one window can have it.
            assert!(listen(&registry).unwrap().next.is_none());
            let end = pipe.next.take().unwrap();
            let server = std::thread::spawn(move || {
                unsafe { ConnectNamedPipe(end.as_raw_handle(), null_mut()) };
                let line = read_line(&end).unwrap();
                write_line(&end, &Reply::Error(format!("got {}", line.len()))).unwrap();
                unsafe { FlushFileBuffers(end.as_raw_handle()) };
            });
            let icon = "x".repeat(400_000);
            let add = Add {
                app: AppEntry {
                    icon,
                    ..Default::default()
                },
                ..Default::default()
            };
            let link = connect(&registry).unwrap().unwrap();
            match link.ask(Request::Add(Box::new(add))).unwrap() {
                Reply::Error(e) => assert!(e.starts_with("got 400")),
                _ => panic!("wrong reply"),
            }
            server.join().unwrap();
        }
    }
}

// The window is only built for Windows; elsewhere the command line just writes the file.
#[cfg(not(windows))]
pub fn listen(_: &Path) -> Option<()> {
    None
}
#[cfg(not(windows))]
pub fn serve(_: AppHandle, _: Option<()>) {}
#[cfg(not(windows))]
pub fn connect(_: &Path) -> Result<Option<Link>, String> {
    Ok(None)
}
