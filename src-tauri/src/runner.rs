//! Starting, stopping and watching the registered apps' processes.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::output::{Line, Style};
use crate::store::AppEntry;

/// Kept for each app, over all its runs.
const MAX_LOG_LINES: usize = 2000;
/// A longer line is shown as several.
const MAX_LINE_BYTES: usize = 4096;
/// How long to wait for the last output of an app that ended.
const DRAIN_TIMEOUT: Duration = Duration::from_millis(300);
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type Logs = Arc<Mutex<HashMap<String, Log>>>;

#[derive(Default)]
pub struct Log {
    lines: VecDeque<Line>,
    /// How many lines there have ever been, so the window can ask for the ones it doesn't have.
    count: u64,
    /// The app stopped by itself with an error, and nobody has looked since.
    failed: bool,
}

impl Log {
    fn push(&mut self, line: Line) {
        self.count += 1;
        self.lines.push_back(line);
        if self.lines.len() > MAX_LOG_LINES {
            self.lines.pop_front();
        }
    }
}

/// The lines the window doesn't have yet.
#[derive(Debug, Default, Serialize)]
pub struct Page {
    pub lines: Vec<Line>,
    /// What to ask from next time.
    pub next: u64,
    /// How many lines are kept in all.
    pub kept: usize,
}

struct Proc {
    child: Child,
    readers: Vec<JoinHandle<()>>,
}

impl Proc {
    /// Let the last output in, so what's logged next comes after it. Something the app left
    /// running can hold its output open, so don't wait for long.
    fn drain(&self) {
        let start = Instant::now();
        while self.readers.iter().any(|r| !r.is_finished()) && start.elapsed() < DRAIN_TIMEOUT {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[derive(Default)]
pub struct Runner {
    procs: Mutex<HashMap<String, Proc>>,
    pub logs: Logs,
}

impl Runner {
    /// Is this app's process still alive? Reaps it (and logs the exit) if not.
    pub fn is_running(&self, id: &str) -> bool {
        let mut procs = self.procs.lock().unwrap();
        let Some(proc) = procs.get_mut(id) else {
            return false;
        };
        let line = match proc.child.try_wait() {
            Ok(None) => return true,
            Ok(Some(status)) => match status.code() {
                Some(0) => Line::note("■ exited with code 0"),
                Some(code) => Line::error_note(format!("■ exited with code {code}")),
                None => Line::error_note("■ exited"),
            },
            Err(e) => Line::error_note(format!("■ lost track of the process: {e}")),
        };
        proc.drain();
        procs.remove(id);
        // Still holding `procs`, so a new run can't start in between and get the mark.
        let mut logs = self.logs.lock().unwrap();
        let log = logs.entry(id.to_string()).or_default();
        log.failed = line.is_error();
        log.push(line);
        false
    }

    pub fn pid(&self, id: &str) -> Option<u32> {
        self.procs.lock().unwrap().get(id).map(|p| p.child.id())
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
            .env("PYTHONUNBUFFERED", "1");
        // Programs leave colors out when they don't print to a terminal, unless asked. Someone who
        // set NO_COLOR, for this app or for the whole computer, doesn't want them.
        if std::env::var_os("NO_COLOR").is_none() && !app.env.contains_key("NO_COLOR") {
            cmd.env("FORCE_COLOR", "1").env("CLICOLOR_FORCE", "1");
        }
        for (k, v) in &app.env {
            if !k.trim().is_empty() {
                cmd.env(k.trim(), v);
            }
        }

        {
            let mut logs = self.logs.lock().unwrap();
            let log = logs.entry(app.id.clone()).or_default();
            log.failed = false;
            if !log.lines.is_empty() {
                log.push(Line::divider(now_ms()));
            }
            log.push(Line::note(format!(
                "▶ {}  (in {})",
                app.command.trim(),
                app.dir.trim()
            )));
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start {}: {e}", app.name))?;
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(pipe_to_log(out, self.logs.clone(), app.id.clone()));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(pipe_to_log(err, self.logs.clone(), app.id.clone()));
        }
        self.procs
            .lock()
            .unwrap()
            .insert(app.id.clone(), Proc { child, readers });
        Ok(())
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        let proc = self.procs.lock().unwrap().remove(id);
        let Some(mut proc) = proc else {
            return Ok(());
        };
        kill_tree(&mut proc.child);
        proc.drain();
        push_line(&self.logs, id, Line::note("■ stopped"));
        Ok(())
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.stop(&id);
        }
    }

    /// The lines after the first `after` ones, for the window to add to those it has. Asking for
    /// them counts as looking at the logs.
    pub fn logs_after(&self, id: &str, after: u64) -> Page {
        let mut logs = self.logs.lock().unwrap();
        let Some(log) = logs.get_mut(id) else {
            return Page::default();
        };
        log.failed = false;
        let kept = log.lines.len();
        let new = log.count.saturating_sub(after).min(kept as u64) as usize;
        Page {
            lines: log.lines.range(kept - new..).cloned().collect(),
            next: log.count,
            kept,
        }
    }

    /// Did the app stop by itself with an error since its logs were last looked at?
    pub fn failed(&self, id: &str) -> bool {
        self.logs.lock().unwrap().get(id).is_some_and(|l| l.failed)
    }

    /// Empty an app's logs. Gives what to ask from next.
    pub fn clear_logs(&self, id: &str) -> u64 {
        let mut logs = self.logs.lock().unwrap();
        logs.get_mut(id).map_or(0, |log| {
            log.lines.clear();
            log.count
        })
    }

    pub fn forget_logs(&self, id: &str) {
        self.logs.lock().unwrap().remove(id);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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

fn pipe_to_log<R: Read + Send + 'static>(stream: R, logs: Logs, id: String) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut style = Style::default();
        let mut buf = Vec::new();
        loop {
            let room = (MAX_LINE_BYTES - buf.len()) as u64;
            match reader.by_ref().take(room).read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let too_long = buf.len() >= MAX_LINE_BYTES && !buf.ends_with(b"\n");
            let rest = buf.split_off(if too_long { safe_cut(&buf) } else { buf.len() });
            push_line(&logs, &id, read_line(&buf, &mut style));
            buf = rest;
        }
        if !buf.is_empty() {
            push_line(&logs, &id, read_line(&buf, &mut style));
        }
    })
}

fn read_line(raw: &[u8], style: &mut Style) -> Line {
    let text = String::from_utf8_lossy(raw);
    Line::parse(text.trim_end_matches(['\r', '\n']), style)
}

/// Where to cut a line that's too long, without splitting a color code or a letter in two.
fn safe_cut(buf: &[u8]) -> usize {
    let tail = buf.len().saturating_sub(32);
    let code = buf[tail..].iter().rposition(|b| *b == 0x1b);
    let letter = buf[tail..].iter().rposition(|b| b & 0xc0 != 0x80);
    match code.or(letter.filter(|i| buf[tail + i] >= 0xc0)) {
        Some(i) if tail + i > 0 => tail + i,
        _ => buf.len(),
    }
}

fn push_line(logs: &Logs, id: &str, line: Line) {
    let mut logs = logs.lock().unwrap();
    logs.entry(id.to_string()).or_default().push(line);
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
fn texts(page: &Page) -> Vec<String> {
    page.lines.iter().map(Line::text).collect()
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

    /// What the reader makes of some output.
    fn piped(out: impl Into<Vec<u8>>) -> Vec<String> {
        let runner = Runner::default();
        let stream = std::io::Cursor::new(out.into());
        pipe_to_log(stream, runner.logs.clone(), "a".into())
            .join()
            .unwrap();
        texts(&runner.logs_after("a", 0))
    }

    #[test]
    fn reads_lines_and_the_unfinished_last_one() {
        assert_eq!(piped("a\r\n\nb\u{1b}[0mc"), ["a", "", "bc"]);
    }

    #[test]
    fn cuts_very_long_lines_between_letters_and_codes() {
        for pad in 0..8 {
            let line = "x".repeat(pad) + &"\u{1b}[31mş€\u{1b}[0m".repeat(2000);
            let got = piped(line.clone());
            assert!(got.len() > 3);
            assert_eq!(got.concat(), "x".repeat(pad) + &"ş€".repeat(2000));
        }
    }

    #[test]
    fn hands_out_only_new_lines_and_keeps_the_newest() {
        let r = Runner::default();
        let add = |n: std::ops::Range<usize>| {
            n.for_each(|i| push_line(&r.logs, "a", Line::note(i.to_string())))
        };
        add(0..3);
        let page = r.logs_after("a", 0);
        assert_eq!((texts(&page).join(" ").as_str(), page.next), ("0 1 2", 3));
        add(3..5);
        assert_eq!(texts(&r.logs_after("a", 3)), ["3", "4"]);
        assert!(r.logs_after("a", 5).lines.is_empty());

        add(5..MAX_LOG_LINES + 10);
        let page = r.logs_after("a", 5);
        assert_eq!(
            (page.lines.len(), page.kept),
            (MAX_LOG_LINES, MAX_LOG_LINES)
        );
        assert_eq!(texts(&page)[0], "10");

        // After a clear the count goes on, so only what comes later is new.
        let next = r.clear_logs("a");
        add(0..1);
        let page = r.logs_after("a", next);
        assert_eq!((texts(&page), page.kept), (vec!["0".to_string()], 1));
        assert_eq!(r.logs_after("unknown", 7).next, 0);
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
        assert!(!r.failed("srv"), "a normal stop leaves no mark");
        let logs = texts(&r.logs_after("srv", 0));
        assert!(logs.iter().any(|l| l == "booting"), "{logs:?}");
        assert_eq!(logs.last().map(String::as_str), Some("■ stopped"));
    }

    #[test]
    fn notices_when_the_app_exits_by_itself() {
        let r = Runner::default();
        run_to_end(&r, &exits_with(3));
        let logs = texts(&r.logs_after("x", 0));
        assert_eq!(
            logs.last().map(String::as_str),
            Some("■ exited with code 3"),
            "{logs:?}"
        );
    }

    fn exits_with(code: u8) -> AppEntry {
        let and = if cfg!(windows) { "&" } else { ";" };
        AppEntry {
            id: "x".into(),
            name: "x".into(),
            dir: std::env::temp_dir().to_string_lossy().to_string(),
            command: format!("echo bye{and} exit {code}"),
            ..Default::default()
        }
    }

    fn run_to_end(r: &Runner, app: &AppEntry) {
        r.start(app).unwrap();
        for _ in 0..500 {
            if !r.is_running(&app.id) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it never ended");
    }

    #[test]
    fn a_restart_keeps_the_last_run_above_a_divider() {
        let r = Runner::default();
        let app = exits_with(0);
        let before = now_ms();
        run_to_end(&r, &app);
        run_to_end(&r, &app);
        let page = r.logs_after("x", 0);
        let logs = texts(&page);
        assert_eq!(logs.len(), 7, "{logs:?}");
        assert!(logs[0].starts_with("▶ echo bye"));
        assert_eq!(logs[..3], logs[4..]);
        assert_eq!(logs[2], "■ exited with code 0");
        let at: Vec<_> = page.lines.iter().filter_map(Line::divided_at).collect();
        assert_eq!(at.len(), 1);
        assert_eq!(page.lines[3].divided_at(), Some(at[0]));
        assert!(at[0] >= before && at[0] <= now_ms());

        // Nothing to divide from after a clear.
        r.clear_logs("x");
        run_to_end(&r, &app);
        assert_eq!(texts(&r.logs_after("x", 0)).len(), 3);
    }

    #[test]
    fn an_error_leaves_a_mark_until_it_is_seen() {
        let r = Runner::default();
        run_to_end(&r, &exits_with(0));
        assert!(!r.failed("x"), "ending well leaves no mark");
        run_to_end(&r, &exits_with(1));
        assert!(r.failed("x"));
        r.logs_after("x", 0);
        assert!(!r.failed("x"), "opening the logs takes it away");
        run_to_end(&r, &exits_with(1));
        assert!(r.failed("x"));
        r.start(&exits_with(0)).unwrap();
        assert!(!r.failed("x"), "so does starting it again");
        r.stop("x").unwrap();
        assert!(!r.failed("x"));
    }
}
