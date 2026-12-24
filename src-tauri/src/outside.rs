//! A project's port is answering, but localhostel didn't start it. Who did, and is it this project?
//! If it is, it can be stopped: the server and the npm-like commands around it, never the program
//! or terminal that started them. Windows only; elsewhere nothing is found.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::runner;

/// Who holds a project's port.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Owner {
    /// It runs from the project's folder, so it's the project.
    pub yours: bool,
    /// Who started it, like "Claude" or "a terminal".
    pub by: String,
    /// The program on the port, like "python".
    pub program: String,
    /// This one process. Asked for again before stopping, so a yes never counts for another one.
    pub token: String,
}

#[derive(Clone, Debug, Default)]
struct Proc {
    pid: u32,
    parent: u32,
    /// The exe without its folder and ".exe", in lower case.
    name: String,
    /// When it started, 0 if Windows won't say.
    started: u64,
    command: String,
    folder: String,
}

impl Proc {
    fn token(&self) -> String {
        format!("{}-{}", self.pid, self.started)
    }
}

/// Programs that start dev servers for people.
fn known_starter(p: &Proc) -> Option<&'static str> {
    let command = p.command.to_lowercase();
    let node = p.name == "node" || p.name == "bun";
    Some(match p.name.as_str() {
        "claude" => "Claude",
        "codex" => "Codex",
        "code" | "code - insiders" => "VS Code",
        "cursor" => "Cursor",
        "windsurf" => "Windsurf",
        "agy" | "antigravity" => "Antigravity",
        "windowsterminal" | "openconsole" | "conhost" => "a terminal",
        _ if node && command.contains("claude-code") => "Claude",
        _ if node && command.contains("@openai") && command.contains("codex") => "Codex",
        _ if node && command.contains("gemini-cli") => "Gemini",
        _ => return None,
    })
}

fn is_shell(p: &Proc) -> bool {
    [
        "cmd",
        "powershell",
        "pwsh",
        "bash",
        "sh",
        "zsh",
        "fish",
        "nu",
        "wsl",
    ]
    .contains(&p.name.as_str())
}

/// A shell that was started for one command and ends with it, as npm does. Not one that someone
/// types in.
fn one_command_shell(p: &Proc) -> bool {
    let flag = if p.name == "cmd" { "/c" } else { "-c" };
    is_shell(p)
        && p.command
            .to_lowercase()
            .split_whitespace()
            .any(|w| w == flag)
}

/// npm and the like, which only wait for the server they started. Tools that may run several
/// projects at once count only when they work in this project's folder.
fn is_wrapper(p: &Proc, dir: &Path) -> bool {
    let command = p.command.to_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| command.contains(n));
    match p.name.as_str() {
        "node" | "bun" => {
            has(&[
                "npm-cli.js",
                "npx-cli.js",
                "pnpm.cjs",
                "pnpm.mjs",
                "yarn.js",
                "corepack",
            ]) || has(&["nodemon", "concurrently", "npm-run-all", "turbo"])
                && inside(&p.folder, dir)
        }
        "pnpm" | "yarn" => true,
        // Python and others that reload run the server in a second copy of themselves.
        "python" | "python3" | "py" | "uv" | "uvicorn" | "flask" | "ruby" | "php" | "deno"
        | "dotnet" | "cargo" | "go" | "air" => inside(&p.folder, dir),
        _ => false,
    }
}

/// The real path, for comparing: links followed, lower case.
fn real(path: &str) -> PathBuf {
    let path = Path::new(path.trim_end_matches(['\\', '/']));
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

fn inside(folder: &str, dir: &Path) -> bool {
    !folder.is_empty() && real(folder).starts_with(dir)
}

/// `chain` is the process on the port, then its parent and so on. Returns who holds the port, and
/// the process to stop to end the project.
fn judge(chain: &[Proc], dir: &str) -> Option<(Owner, u32)> {
    let server = chain.first()?;
    let dir = real(dir);
    let yours = inside(&server.folder, &dir);
    let mut top = 0;
    let mut i = 1;
    while let Some(p) = chain.get(i) {
        if known_starter(p).is_some() {
            break;
        }
        if is_wrapper(p, &dir) {
            top = i;
        } else if !one_command_shell(p) {
            break;
        }
        i += 1;
    }
    let mut by = None;
    let mut typed = false;
    for p in &chain[top + 1..] {
        by = known_starter(p).map(String::from);
        if by.is_some() {
            break;
        }
        if is_shell(p) {
            typed = true;
        } else if ["explorer", "svchost", "services", "wininit", "winlogon"]
            .contains(&p.name.as_str())
        {
            break;
        } else if !typed && !p.name.is_empty() {
            by = Some(p.name.clone());
            break;
        }
    }
    let other = if typed {
        "a terminal"
    } else {
        "another program"
    };
    let owner = Owner {
        yours,
        by: by.unwrap_or_else(|| other.into()),
        program: server.name.clone(),
        token: server.token(),
    };
    Some((owner, chain[top].pid))
}

/// What runs on this computer right now.
pub struct Look {
    listeners: Vec<(u16, u32)>,
    parents: HashMap<u32, (u32, String)>,
}

impl Look {
    pub fn now() -> Look {
        Look {
            listeners: sys::listeners(),
            parents: sys::processes(),
        }
    }

    fn chain(&self, pid: u32) -> Vec<Proc> {
        let mut chain: Vec<Proc> = Vec::new();
        let mut next = pid;
        while let Some((parent, name)) = self.parents.get(&next).filter(|_| next > 4) {
            let mut p = sys::details(next);
            (p.pid, p.parent, p.name) = (next, *parent, name.clone());
            // Windows gives numbers out again: a "parent" that is younger isn't one.
            let stranger = chain
                .last()
                .is_some_and(|c| c.started != 0 && p.started > c.started);
            if stranger || chain.iter().any(|c| c.pid == p.pid) || chain.len() > 30 {
                break;
            }
            next = p.parent;
            chain.push(p);
        }
        chain
    }

    /// Who holds this URL's port. None when nobody does, or when localhostel itself started it for
    /// another project.
    fn find(&self, url: &str, dir: &str) -> Option<(Owner, u32)> {
        let port = runner::local_port(url)?;
        let me = std::process::id();
        let mut found: Vec<(Owner, u32)> = self
            .listeners
            .iter()
            .filter(|(p, _)| *p == port)
            .map(|(_, pid)| self.chain(*pid))
            .filter(|chain| chain.iter().all(|p| p.pid != me))
            .filter_map(|chain| judge(&chain, dir))
            .collect();
        // One server can answer on 127.0.0.1 and another on ::1.
        found.sort_by_key(|(owner, _)| !owner.yours);
        found.into_iter().next()
    }

    pub fn owner(&self, url: &str, dir: &str) -> Option<Owner> {
        self.find(url, dir).map(|(owner, _)| owner)
    }
}

/// Stop a project that something else started. `token` is the process the user was asked about.
pub fn stop(name: &str, url: &str, dir: &str, token: &str) -> Result<(), String> {
    let Some((owner, top)) = Look::now().find(url, dir) else {
        return Ok(());
    };
    if !owner.yours || owner.token != token {
        return Err(format!(
            "Something else is running {name} by now, so nothing was stopped"
        ));
    }
    runner::end_tree(top);
    let started = Instant::now();
    let mut gone: Option<Instant> = None;
    loop {
        match Look::now().owner(url, dir) {
            // Some tools start it again at once, so look a little longer.
            None if gone.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1) => {
                return Ok(())
            }
            Some(now) if now.token != token => return Err(format!(
                "{name} was stopped, but something started it again. Stop it where it was started"
            )),
            Some(_) if started.elapsed() > Duration::from_secs(4) => {
                return Err(format!(
                    "Windows wouldn't stop {name}. Stop it where it was started"
                ))
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::Proc;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_VM_READ,
    };

    /// Every port something listens on, with the process.
    pub fn listeners() -> Vec<(u16, u32)> {
        let port = |p: u32| u16::from_be(p as u16);
        let mut all = rows::<MIB_TCPROW_OWNER_PID, _>(AF_INET as u32, |r| {
            (port(r.dwLocalPort), r.dwOwningPid)
        });
        all.extend(rows::<MIB_TCP6ROW_OWNER_PID, _>(AF_INET6 as u32, |r| {
            (port(r.dwLocalPort), r.dwOwningPid)
        }));
        all
    }

    /// The table is a count, then the rows.
    fn rows<R: Copy, T>(family: u32, read: impl Fn(R) -> T) -> Vec<T> {
        let mut size = 32 * 1024u32;
        for _ in 0..4 {
            let mut table = vec![0u32; size as usize / 4 + 1];
            let status = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    family,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if status == 0 {
                let fits = (table.len() - 1) * 4 / size_of::<R>();
                let first = unsafe { table.as_ptr().add(1) }.cast::<R>();
                return (0..(table[0] as usize).min(fits))
                    .map(|i| read(unsafe { first.add(i).read_unaligned() }))
                    .collect();
            }
        }
        Vec::new()
    }

    /// Every process: its parent and its name.
    pub fn processes() -> HashMap<u32, (u32, String)> {
        let mut all = HashMap::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return all;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
                all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        all
    }

    /// When it started, its command line and its folder. Empty where Windows won't say, as for
    /// programs run as administrator.
    pub fn details(pid: u32) -> Proc {
        let mut p = Proc::default();
        unsafe {
            let limited = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if limited.is_null() {
                return p;
            }
            let mut t: [FILETIME; 4] = std::mem::zeroed();
            let [made, gone, kernel, user] = &mut t;
            if GetProcessTimes(limited, made, gone, kernel, user) != 0 {
                p.started = (made.dwHighDateTime as u64) << 32 | made.dwLowDateTime as u64;
            }
            CloseHandle(limited);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if !process.is_null() {
                if let Some((folder, command)) = start_info(process) {
                    (p.folder, p.command) = (folder, command);
                }
                CloseHandle(process);
            }
        }
        p
    }

    /// The folder and command line, from the process's own memory. The places are the same in every
    /// 64-bit Windows.
    #[cfg(target_pointer_width = "64")]
    unsafe fn start_info(process: HANDLE) -> Option<(String, String)> {
        let mut info: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
        let size = size_of::<PROCESS_BASIC_INFORMATION>() as u32;
        let status = NtQueryInformationProcess(
            process,
            ProcessBasicInformation,
            (&raw mut info).cast(),
            size,
            null_mut(),
        );
        if status != 0 || info.PebBaseAddress.is_null() {
            return None;
        }
        let word =
            |at: usize| Some(u64::from_le_bytes(memory(process, at, 8)?.try_into().ok()?) as usize);
        let params = word(info.PebBaseAddress as usize + 0x20)?;
        let text = |at: usize| {
            let bytes = (word(at)? & 0xffff) & !1;
            let chars = memory(process, word(at + 8)?, bytes)?;
            let chars: Vec<u16> = chars
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Some(String::from_utf16_lossy(&chars))
        };
        Some((text(params + 0x38)?, text(params + 0x70)?))
    }

    #[cfg(not(target_pointer_width = "64"))]
    unsafe fn start_info(_: HANDLE) -> Option<(String, String)> {
        None
    }

    fn memory(process: HANDLE, at: usize, size: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; size];
        let mut got = 0;
        let ok = unsafe {
            ReadProcessMemory(
                process,
                at as *const c_void,
                out.as_mut_ptr().cast(),
                size,
                &mut got,
            )
        };
        (ok != 0 && got == size).then_some(out)
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Proc;
    use std::collections::HashMap;

    pub fn listeners() -> Vec<(u16, u32)> {
        Vec::new()
    }
    pub fn processes() -> HashMap<u32, (u32, String)> {
        HashMap::new()
    }
    pub fn details(_: u32) -> Proc {
        Proc::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Name, command and folder, from the server upward. The numbers are 100, 101 and so on.
    fn chain(list: &[(&str, &str, &str)]) -> Vec<Proc> {
        let make = |(i, (name, command, folder)): (usize, &(&str, &str, &str))| Proc {
            pid: 100 + i as u32,
            name: name.to_string(),
            command: command.to_string(),
            folder: folder.to_string(),
            ..Proc::default()
        };
        list.iter().enumerate().map(make).collect()
    }

    fn judged(list: &[(&str, &str, &str)]) -> (bool, String, u32) {
        let (owner, stop) = judge(&chain(list), r"C:\code\shop").unwrap();
        (owner.yours, owner.by, stop)
    }

    const NPM: &str =
        r#""node.exe" "C:\nodejs\node_modules\npm\bin\npm-cli.js" --prefix shop start"#;

    #[test]
    fn stops_npm_but_not_claude() {
        let got = judged(&[
            ("node", "node server.mjs", r"C:\code\shop\"),
            ("cmd", "cmd.exe /d /s /c node server.mjs", r"C:\code\shop\"),
            ("node", NPM, r"C:\code\"),
            ("cmd", "cmd.exe /d /c npm --prefix shop start", r"C:\code\"),
            ("claude", "claude.exe", r"C:\"),
            ("explorer", "explorer.exe", r"C:\"),
        ]);
        assert_eq!(got, (true, "Claude".into(), 102));
    }

    #[test]
    fn never_reaches_an_agent_that_runs_in_node() {
        let agent = r"node C:\npm\node_modules\@anthropic-ai\claude-code\cli.js";
        let got = judged(&[
            ("node", "node server.mjs", r"C:\code\shop"),
            ("bash", "bash -c node server.mjs", r"C:\code\shop"),
            ("node", agent, r"C:\code\shop"),
            ("node", NPM, r"C:\code\shop"),
        ]);
        assert_eq!(got, (true, "Claude".into(), 100));
    }

    #[test]
    fn leaves_the_terminal_someone_types_in() {
        let got = judged(&[
            ("python", "python app.py", r"C:\code\shop"),
            ("python", "python app.py", r"C:\code\shop"),
            ("powershell", "powershell.exe", r"C:\code\shop"),
            ("explorer", "explorer.exe", r"C:\"),
        ]);
        assert_eq!(got, (true, "a terminal".into(), 101));
    }

    #[test]
    fn a_tool_that_runs_several_projects_is_left_alone() {
        let got = judged(&[
            ("node", "node vite", r"C:\code\shop"),
            ("node", NPM, r"C:\code\shop"),
            (
                "node",
                r"node C:\code\node_modules\turbo\bin\turbo dev",
                r"C:\code",
            ),
            ("webstorm64", "webstorm64.exe", r"C:\"),
        ]);
        assert_eq!((got.0, got.2), (true, 101));
    }

    #[test]
    fn another_folder_is_another_program() {
        for folder in [r"C:\code", r"C:\code\shop-two", ""] {
            assert!(
                !judged(&[("python", "python -m http.server", folder)]).0,
                "{folder:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn finds_and_stops_a_real_server() {
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("localhostel-outside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let script = format!(
            "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,{port});$l.Start();Start-Sleep 60"
        );
        let mut child = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .current_dir(&dir)
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let url = format!("http://127.0.0.1:{port}");
        let since = Instant::now();
        while !runner::is_listening(&url) && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let look = Look::now();
        // Started from here, so for the app it would be one of its own.
        assert_eq!(look.owner(&url, &dir.to_string_lossy()), None);
        let mut chain = look.chain(child.id());
        assert!(chain.iter().any(|p| p.pid == std::process::id()));
        chain.truncate(1);
        let (owner, stop) = judge(&chain, &dir.to_string_lossy()).unwrap();
        assert!(owner.yours && owner.program == "powershell", "{owner:?}");
        assert!(chain[0].command.contains("TcpListener"));
        assert!(look.listeners.contains(&(port, child.id())));
        assert_eq!(stop, child.id());
        runner::end_tree(stop);
        assert!(!child.wait().unwrap().success());
        let _ = std::fs::remove_dir_all(dir);
    }
}
