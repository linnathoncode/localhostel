//! Starting, stopping and watching the registered apps' processes.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::store::AppEntry;

const MAX_LOG_LINES: usize = 1000;
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type Logs = Arc<Mutex<HashMap<String, VecDeque<String>>>>;

#[derive(Default)]
pub struct Runner {
    procs: Mutex<HashMap<String, Child>>,
    pub logs: Logs,
}

impl Runner {
    /// Is this app's process still alive? Reaps it (and logs the exit) if not.
    pub fn is_running(&self, id: &str) -> bool {
        let mut procs = self.procs.lock().unwrap();
        let exited = match procs.get_mut(id) {
            None => return false,
            Some(child) => match child.try_wait() {
                Ok(None) => None,
                Ok(Some(status)) => Some(match status.code() {
                    Some(code) => format!("■ exited with code {code}"),
                    None => "■ exited".to_string(),
                }),
                Err(e) => Some(format!("■ lost track of the process: {e}")),
            },
        };
        match exited {
            None => true,
            Some(line) => {
                procs.remove(id);
                drop(procs);
                push_line(&self.logs, id, line);
                false
            }
        }
    }

    pub fn pid(&self, id: &str) -> Option<u32> {
        self.procs.lock().unwrap().get(id).map(|c| c.id())
    }

    pub fn start(&self, app: &AppEntry) -> Result<(), String> {
        if self.is_running(&app.id) {
            return Err(format!("{} is already running", app.name));
        }
        let dir = Path::new(app.dir.trim());
        if !dir.is_dir() {
            return Err(format!("Folder not found: {}", app.dir));
        }
        if app.command.trim().is_empty() {
            return Err("The start command is empty".into());
        }

        let mut cmd = shell_command(app.command.trim());
        cmd.current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Most dev servers print plain text when this is set.
            .env("FORCE_COLOR", "0")
            .env("NO_COLOR", "1")
            .env("PYTHONUNBUFFERED", "1");
        for (k, v) in &app.env {
            if !k.trim().is_empty() {
                cmd.env(k.trim(), v);
            }
        }

        {
            let mut logs = self.logs.lock().unwrap();
            let buf = logs.entry(app.id.clone()).or_default();
            buf.clear();
            buf.push_back(format!("▶ {}  (in {})", app.command.trim(), app.dir.trim()));
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start {}: {e}", app.name))?;
        if let Some(out) = child.stdout.take() {
            pipe_to_log(out, self.logs.clone(), app.id.clone());
        }
        if let Some(err) = child.stderr.take() {
            pipe_to_log(err, self.logs.clone(), app.id.clone());
        }
        self.procs.lock().unwrap().insert(app.id.clone(), child);
        Ok(())
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        let child = self.procs.lock().unwrap().remove(id);
        let Some(mut child) = child else {
            return Ok(());
        };
        kill_tree(&mut child);
        push_line(&self.logs, id, "■ stopped".to_string());
        Ok(())
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.stop(&id);
        }
    }

    pub fn logs_for(&self, id: &str) -> Vec<String> {
        self.logs
            .lock()
            .unwrap()
            .get(id)
            .map(|b| b.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logs(&self, id: &str) {
        self.logs.lock().unwrap().remove(id);
    }
}

/// Run the command through the system shell, so it behaves like typing it in a terminal.
fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.arg("/D")
            .arg("/S")
            .arg("/C")
            .raw_arg(format!("\"{command}\""));
        c.creation_flags(CREATE_NO_WINDOW);
        c
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        // Own process group, so stop() can take down the whole tree.
        c.process_group(0);
        c
    }
}

/// End a process and everything it started, by its number.
pub fn end_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Stop the process and everything it started (npm -> node -> vite, etc.).
fn kill_tree(child: &mut Child) {
    let pid = child.id();
    end_tree(pid);
    #[cfg(not(windows))]
    {
        let group = format!("-{pid}");
        let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
        for _ in 0..30 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn pipe_to_log<R: Read + Send + 'static>(stream: R, logs: Logs, id: String) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&buf);
                    let line = strip_ansi(text.trim_end_matches(['\r', '\n']));
                    push_line(&logs, &id, line);
                }
            }
        }
    });
}

fn push_line(logs: &Logs, id: &str, line: String) {
    let mut logs = logs.lock().unwrap();
    let buf = logs.entry(id.to_string()).or_default();
    buf.push_back(line);
    while buf.len() > MAX_LOG_LINES {
        buf.pop_front();
    }
}

/// Remove terminal color codes like ESC[32m.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                // Skip parameters until the final letter.
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() || n == '~' {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Pull "host:port" out of a URL like http://localhost:5173/app.
pub fn host_port(url: &str) -> Option<(String, u16)> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("http".to_string(), url),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let default_port = if scheme == "https" { 443 } else { 80 };
    // [::1]:3000
    if let Some(stripped) = authority.strip_prefix('[') {
        let (host, after) = stripped.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default_port,
        };
        return Some((host.to_string(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host.to_string(), port.parse().ok()?)),
        None if !authority.is_empty() => Some((authority.to_string(), default_port)),
        None => None,
    }
}

/// The addresses to try for a URL. "localhost" is both 127.0.0.1 and ::1 without asking the
/// resolver, since a dev server may listen on either one.
fn addrs_for(url: &str) -> Vec<SocketAddr> {
    let Some((host, port)) = host_port(url) else {
        return Vec::new();
    };
    if host.eq_ignore_ascii_case("localhost") {
        return vec![
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
        ];
    }
    (host.as_str(), port)
        .to_socket_addrs()
        .map(|a| a.collect())
        .unwrap_or_default()
}

/// Is something answering on this URL's port? Tries every address at once, so a port that
/// nobody listens on costs one timeout, not one per address. (On Windows a refused local
/// connection isn't reported right away, so each try waits the full timeout.)
pub fn is_listening(url: &str) -> bool {
    let addrs = addrs_for(url);
    let probe = |a: &SocketAddr| TcpStream::connect_timeout(a, PROBE_TIMEOUT).is_ok();
    match addrs.as_slice() {
        [] => false,
        [one] => probe(one),
        many => std::thread::scope(|s| {
            let tries: Vec<_> = many.iter().map(|a| s.spawn(move || probe(a))).collect();
            tries
                .into_iter()
                .fold(false, |up, t| t.join().unwrap_or(false) || up)
        }),
    }
}

/// Check many URLs at once. The whole sweep takes about one timeout however many apps there are.
pub fn probe_all(urls: &[String]) -> HashMap<String, bool> {
    std::thread::scope(|s| {
        let tries: Vec<_> = urls
            .iter()
            .map(|u| (u, s.spawn(move || is_listening(u))))
            .collect();
        tries
            .into_iter()
            .map(|(u, t)| (u.clone(), t.join().unwrap_or(false)))
            .collect()
    })
}

/// Is the URL on this computer (localhost, 127.0.0.1, ::1, 0.0.0.0)? Only those ports can be
/// checked or moved.
pub fn local_port(url: &str) -> Option<u16> {
    let (host, port) = host_port(url)?;
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    local.then_some(port)
}

/// Could a dev server listen on this port right now? Binding shows most ports in use straight
/// away; a server bound to only one loopback address can slip past that on Windows, so the
/// caller also asks `is_listening` for the few ports it offers.
fn binds(port: u16) -> bool {
    let addrs: [IpAddr; 4] = [
        Ipv4Addr::LOCALHOST.into(),
        Ipv4Addr::UNSPECIFIED.into(),
        Ipv6Addr::LOCALHOST.into(),
        Ipv6Addr::UNSPECIFIED.into(),
    ];
    // In use, or (on Windows) in a range the system has reserved. Any other error, like a
    // computer with no IPv6, isn't a reason to call the port taken.
    addrs.iter().all(|ip| match TcpListener::bind((*ip, port)) {
        Ok(_) => true,
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
        ),
    })
}

/// Is anything on this computer using the port?
pub fn port_in_use(port: u16) -> bool {
    !binds(port) || is_listening(&format!("http://localhost:{port}"))
}

/// Up to `count` free ports from `near` upward, leaving out the ones in `avoid`. The bind check
/// runs on each in turn (it's instant); the slower connect check runs on the short list at once.
pub fn free_ports(near: u16, count: usize, avoid: &[u16]) -> Vec<u16> {
    let start = if near < 1024 { 3000 } else { near };
    let mut out = Vec::new();
    let mut next = start;
    while out.len() < count && next < start.saturating_add(400) {
        let batch: Vec<u16> = (next..=start.saturating_add(400))
            .filter(|p| !avoid.contains(p) && binds(*p))
            .take(count - out.len())
            .collect();
        let Some(&last) = batch.last() else { break };
        next = last.saturating_add(1);
        let urls: Vec<String> = batch
            .iter()
            .map(|p| format!("http://localhost:{p}"))
            .collect();
        let answered = probe_all(&urls);
        out.extend(
            batch
                .iter()
                .zip(&urls)
                .filter(|(_, u)| !answered[*u])
                .map(|(p, _)| *p),
        );
        if last == u16::MAX {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls() {
        assert_eq!(
            host_port("http://localhost:5173/"),
            Some(("localhost".into(), 5173))
        );
        assert_eq!(
            host_port("localhost:3000"),
            Some(("localhost".into(), 3000))
        );
        assert_eq!(
            host_port("https://example.test"),
            Some(("example.test".into(), 443))
        );
        assert_eq!(host_port("http://[::1]:8000/x"), Some(("::1".into(), 8000)));
        assert_eq!(host_port(""), None);
    }

    #[test]
    fn localhost_means_both_loopbacks() {
        let addrs = addrs_for("http://localhost:5173");
        assert_eq!(addrs.len(), 2);
        assert!(addrs
            .iter()
            .all(|a| a.ip().is_loopback() && a.port() == 5173));
        assert!(addrs_for("").is_empty());
    }

    #[test]
    fn probes_many_urls_at_once() {
        let open = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let up = format!("http://127.0.0.1:{}", open.local_addr().unwrap().port());
        // Unroutable, so these hang until the timeout, like a closed port on Windows does.
        let slow: Vec<String> = (0..8)
            .map(|i| format!("http://10.255.255.1:{}", 18000 + i))
            .collect();
        let mut urls = slow.clone();
        urls.push(up.clone());
        let t = std::time::Instant::now();
        let got = probe_all(&urls);
        assert!(t.elapsed() < PROBE_TIMEOUT * 4, "took {:?}", t.elapsed());
        assert!(got[&up]);
        assert!(slow.iter().all(|u| !got[u]));
    }

    #[test]
    fn finds_free_ports_and_skips_taken_ones() {
        let taken = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(port_in_use(port));
        let near = port.min(65000);
        let free = free_ports(near, 3, &[port.wrapping_add(1)]);
        assert_eq!(free.len(), 3);
        assert!(!free.contains(&port) && !free.contains(&port.wrapping_add(1)));
        assert_eq!(local_port("http://localhost:5173/app"), Some(5173));
        assert_eq!(local_port("http://127.0.0.1:8000"), Some(8000));
        assert_eq!(local_port("https://example.com"), None);
    }

    #[test]
    fn strips_colors() {
        assert_eq!(
            strip_ansi("\u{1b}[32mready\u{1b}[39m in 300ms"),
            "ready in 300ms"
        );
    }
}

#[cfg(test)]
mod process_tests {
    use super::*;

    #[test]
    fn starts_serves_and_stops_a_real_server() {
        let dir = std::env::temp_dir();
        let app = AppEntry {
            id: "srv".into(),
            name: "srv".into(),
            dir: dir.to_string_lossy().to_string(),
            // A shell that starts a child server, like npm -> node does.
            command: if cfg!(windows) {
                "echo booting&& python -m http.server 18765 --bind 127.0.0.1"
            } else {
                "echo booting && python3 -m http.server 18765 --bind 127.0.0.1"
            }
            .into(),
            url: "http://127.0.0.1:18765".into(),
            ..Default::default()
        };
        let r = Runner::default();
        r.start(&app).unwrap();
        assert!(r.start(&app).is_err(), "second start should be refused");
        let mut up = false;
        for _ in 0..100 {
            if is_listening(&app.url) {
                up = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(up, "server never started");
        assert!(r.is_running("srv"));
        r.stop("srv").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!r.is_running("srv"));
        assert!(!is_listening(&app.url), "child server survived stop");
        let logs = r.logs_for("srv");
        assert!(logs.iter().any(|l| l == "booting"), "{logs:?}");
        assert_eq!(logs.last().map(String::as_str), Some("■ stopped"));
    }

    #[test]
    fn notices_when_the_app_exits_by_itself() {
        let app = AppEntry {
            id: "x".into(),
            name: "x".into(),
            dir: std::env::temp_dir().to_string_lossy().to_string(),
            command: if cfg!(windows) {
                "echo bye& exit 3"
            } else {
                "echo bye; exit 3"
            }
            .into(),
            ..Default::default()
        };
        let r = Runner::default();
        r.start(&app).unwrap();
        let mut done = false;
        for _ in 0..50 {
            if !r.is_running("x") {
                done = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(done);
        let logs = r.logs_for("x");
        assert_eq!(
            logs.last().map(String::as_str),
            Some("■ exited with code 3"),
            "{logs:?}"
        );
    }
}
