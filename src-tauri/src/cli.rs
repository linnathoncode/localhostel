//! The command line: lets a coding agent that has only the exe put an app in the list. help.txt is
//! everything such an agent gets to read. It only ever adds and lists; nothing is started.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::discover::{self, Discovery, Way};
use crate::handoff::{self, Link, Reply, Request};
use crate::store::{self, AppEntry};
use crate::{icons, runner, win};

const HELP: &str = include_str!("help.txt");

// ---------- what goes wrong ----------

#[derive(Debug, PartialEq, Clone, Copy)]
enum Kind {
    Failed,
    Usage,
    SeveralWays,
    NothingFound,
    PortTaken,
    NoFolder,
    OutOfReach,
}

impl Kind {
    fn code(self) -> i32 {
        match self {
            Kind::Failed => 1,
            Kind::Usage => 2,
            Kind::SeveralWays => 3,
            Kind::NothingFound => 4,
            Kind::PortTaken => 5,
            Kind::NoFolder => 6,
            Kind::OutOfReach => 7,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Failed => "failed",
            Kind::Usage => "usage",
            Kind::SeveralWays => "several_ways",
            Kind::NothingFound => "nothing_found",
            Kind::PortTaken => "port_taken",
            Kind::NoFolder => "no_folder",
            Kind::OutOfReach => "out_of_reach",
        }
    }
}

/// Why nothing was registered, and what to do next.
#[derive(Debug)]
struct Fail {
    kind: Kind,
    message: String,
    next: String,
    choices: Vec<Choice>,
}

/// One thing the caller can pass back, with what it means.
#[derive(Debug, Serialize)]
struct Choice {
    args: Vec<String>,
    #[serde(flatten)]
    about: Value,
    #[serde(skip)]
    text: String,
}

fn fail<T>(kind: Kind, message: impl Into<String>, next: impl Into<String>) -> Result<T, Fail> {
    Err(Fail {
        kind,
        message: message.into(),
        next: next.into(),
        choices: vec![],
    })
}

// ---------- arguments ----------

#[derive(Debug, Default, PartialEq)]
struct AddArgs {
    folder: String,
    pick: Option<usize>,
    command: Option<String>,
    port: Option<u16>,
    url: Option<String>,
    name: Option<String>,
    env: BTreeMap<String, String>,
    icon: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Verb {
    Help,
    Version,
    List,
    Add(Box<AddArgs>),
}

fn usage<T>(message: impl Into<String>) -> Result<T, Fail> {
    fail(
        Kind::Usage,
        message,
        "Run localhostel.exe --help for the options and examples.",
    )
}

fn parse(args: &[String]) -> Result<Verb, Fail> {
    let mut words: Vec<&str> = vec![];
    let mut add = AddArgs::default();
    let mut options: Vec<&str> = vec![];
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        if ["--help", "-h", "-?", "/?"].contains(&arg) {
            return Ok(Verb::Help);
        }
        if arg == "--json" {
            continue;
        }
        if !arg.starts_with('-') {
            words.push(arg);
            continue;
        }
        let (flag, joined) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        };
        if flag == "--version" || flag == "-V" {
            return Ok(Verb::Version);
        }
        let known = [
            "--pick",
            "--command",
            "--port",
            "--url",
            "--name",
            "--env",
            "--icon",
        ];
        if !known.contains(&flag) {
            return usage(format!("There is no option {flag}."));
        }
        // A forgotten value would otherwise swallow the next option.
        let value = match joined.or_else(|| rest.next()) {
            Some(v) if !v.trim().is_empty() && (joined.is_some() || !v.starts_with("--")) => v,
            _ => return usage(format!("{flag} needs a value after it.")),
        };
        if flag != "--env" && options.contains(&flag) {
            return usage(format!("{flag} is given twice."));
        }
        options.push(flag);
        match flag {
            "--pick" => match value.parse() {
                Ok(n) if n > 0 => add.pick = Some(n),
                _ => return usage(format!("--pick takes a number from the list, not {value}.")),
            },
            "--port" => match value.parse() {
                Ok(n) if n > 0 => add.port = Some(n),
                _ => {
                    return usage(format!(
                        "--port takes a number from 1 to 65535, not {value}."
                    ))
                }
            },
            "--url" => add.url = Some(web_address(value)?),
            "--command" => add.command = Some(value.trim().to_string()),
            "--name" => add.name = Some(value.trim().to_string()),
            "--icon" => add.icon = Some(value.to_string()),
            _ => match value.split_once('=') {
                Some((k, v)) if !k.trim().is_empty() => {
                    add.env.insert(k.trim().to_string(), v.to_string());
                }
                _ => return usage(format!("--env takes KEY=value, not {value}.")),
            },
        }
    }
    match words.as_slice() {
        [] if options.is_empty() => Ok(Verb::Help),
        [] => usage("The command is missing: add or list, before the options."),
        ["help", ..] => Ok(Verb::Help),
        ["list"] if options.is_empty() => Ok(Verb::List),
        ["list", ..] => usage("list takes no options other than --json."),
        ["add"] => usage("add needs the project's folder, like: localhostel.exe add \"C:\\code\\my site\""),
        ["add", folder] => {
            if folder.contains('"') {
                return usage(
                    "The folder has a quote in it. A backslash right before the closing quote does that: write \"C:\\my site\", not \"C:\\my site\\\".",
                );
            }
            if add.port.is_some() && add.url.is_some() {
                return usage("Give --port or --url, not both. The URL already has the port in it.");
            }
            if add.pick.is_some() && add.command.is_some() {
                return usage("Give --pick or --command, not both.");
            }
            add.folder = folder.to_string();
            Ok(Verb::Add(Box::new(add)))
        }
        ["add", _, extra, ..] => usage(format!(
            "add takes one folder, and there is also \"{extra}\". Put quotes around a folder or value with spaces in it."
        )),
        [other, ..] => usage(format!("There is no command {other}. There are add and list.")),
    }
}

/// An http address, with "http://" added when it's left out.
fn web_address(value: &str) -> Result<String, Fail> {
    let value = value.trim();
    let url = if value.contains("://") {
        value.to_string()
    } else {
        format!("http://{value}")
    };
    let lower = url.to_lowercase();
    let web = lower.starts_with("http://") || lower.starts_with("https://");
    if !web || runner::host_port(&url).is_none_or(|(host, _)| host.is_empty()) {
        return usage(format!(
            "--url takes an address like http://localhost:3000, not {value}."
        ));
    }
    Ok(url)
}

// ---------- registering ----------

/// An app to register, as worked out from the folder and the options. Goes over the pipe as is.
#[derive(Serialize, Deserialize, Default)]
pub struct Add {
    pub app: AppEntry,
    /// Other forms of the same start command, with {port} for the port. A registered app with one
    /// of these is this app, moved to another port.
    pub same: Vec<String>,
    /// What was asked for by name, and so is changed when the app is already there.
    pub set_name: bool,
    pub set_url: bool,
    pub set_icon: bool,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Added {
    pub app: AppEntry,
    pub is_new: bool,
    /// For an app that was there: what changed, in words.
    pub changes: Vec<String>,
}

/// Put the app in the list, or find it there. Used by the open window and, when there is none,
/// by the command line itself.
pub fn register(apps: &mut Vec<AppEntry>, add: Add) -> Result<Added, String> {
    let Some(old) = find(apps, &add.app.dir, &add.app.command, &add.same).cloned() else {
        let app = store::upsert(apps, crate::clean(add.app)?);
        return Ok(Added {
            app,
            is_new: true,
            changes: vec![],
        });
    };
    let mut app = old.clone();
    if add.set_name {
        app.name = add.app.name;
    }
    if add.set_url {
        app.url = add.app.url;
        app.command = add.app.command;
    }
    if add.set_icon {
        app.icon = add.app.icon;
        app.icon_choice = add.app.icon_choice;
    }
    app.env.extend(add.app.env);
    let app = crate::clean(app)?;
    let mut changes = vec![];
    for (what, was, now) in [
        ("name", &old.name, &app.name),
        ("command", &old.command, &app.command),
        ("url", &old.url, &app.url),
    ] {
        if was != now {
            let was = if was.is_empty() { "empty" } else { was };
            changes.push(format!("{what} is now {now} (was {was})"));
        }
    }
    for (key, value) in &app.env {
        if old.env.get(key) != Some(value) {
            changes.push(format!("environment variable {key} is set"));
        }
    }
    if old.icon != app.icon {
        changes.push("the icon is new".into());
    }
    if !changes.is_empty() {
        store::upsert(apps, app.clone());
    }
    Ok(Added {
        app,
        is_new: false,
        changes,
    })
}

fn find<'a>(
    apps: &'a [AppEntry],
    dir: &str,
    command: &str,
    same: &[String],
) -> Option<&'a AppEntry> {
    let here = |a: &&AppEntry| same_dir(&a.dir, dir);
    let exact = apps
        .iter()
        .filter(here)
        .find(|a| a.command.trim() == command.trim());
    exact.or_else(|| {
        apps.iter()
            .filter(here)
            .find(|a| same.iter().any(|s| is_form_of(&a.command, s)))
    })
}

/// Is `command` this template with some port in it?
fn is_form_of(command: &str, template: &str) -> bool {
    let command = command.trim();
    let Some((before, _)) = template.split_once("{port}") else {
        return command == template.trim();
    };
    let Some(rest) = command.strip_prefix(before) else {
        return false;
    };
    let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
    !port.is_empty() && template.replace("{port}", &port) == command
}

/// The same folder, however it's written: upper or lower case, slashes, a link to it.
fn same_dir(a: &str, b: &str) -> bool {
    let plain = |p: &str| {
        let p = p.trim().replace('/', "\\").to_lowercase();
        p.trim_end_matches('\\').to_string()
    };
    if plain(a) == plain(b) {
        return true;
    }
    match (
        Path::new(a.trim()).canonicalize(),
        Path::new(b.trim()).canonicalize(),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

// ---------- from a folder to an app ----------

fn full_folder(given: &str) -> Result<PathBuf, Fail> {
    let path = std::path::absolute(given.trim()).unwrap_or_else(|_| given.into());
    // "C:\site\" and "C:\site" are one folder; the parts put back together have no end slash.
    let path: PathBuf = path.components().collect();
    if path.is_dir() {
        return Ok(path);
    }
    let shown = path.display();
    if path.exists() {
        return fail(
            Kind::NoFolder,
            format!("{shown} is a file."),
            "Give the project's folder.",
        );
    }
    fail(
        Kind::NoFolder,
        format!("There is no folder {shown}."),
        "Check the path. Give a full Windows path, in quotes if it has spaces.",
    )
}

fn icon_file(given: &str) -> Result<String, Fail> {
    let ext = Path::new(given)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => {
            return usage(format!(
                "--icon takes a png, jpg, svg, ico, webp or gif, not {given}."
            ))
        }
    };
    let size = std::fs::metadata(given).map(|m| m.len());
    match size.and_then(|size| Ok((size, std::fs::read(given)?))) {
        Err(e) => usage(format!("The icon {given} can't be read: {e}")),
        Ok((0, _)) => usage(format!("The icon {given} is empty.")),
        Ok((size, _)) if size > 300 * 1024 => usage(format!(
            "The icon {given} is {} KB; the most is 300. Use a smaller one, or leave --icon out.",
            size / 1024
        )),
        Ok((_, bytes)) => Ok(format!("data:{mime};base64,{}", icons::base64(&bytes))),
    }
}

fn templates(way: &Way) -> Vec<String> {
    [&way.command, &way.port_command]
        .into_iter()
        .filter(|c| !c.is_empty())
        .cloned()
        .collect()
}

/// Which of the ways found was meant.
fn choose(args: &AddArgs, found: Discovery, apps: &[AppEntry]) -> Result<Way, Fail> {
    let Discovery {
        name, dir, ways, ..
    } = found;
    if let Some(command) = &args.command {
        // Typed by hand, it may still be one that was found, with its port known.
        let mut here = ways.into_iter().filter(|w| w.rel.is_empty());
        return Ok(here.find(|w| w.command == *command).unwrap_or(Way {
            command: command.clone(),
            dir,
            name,
            ..Default::default()
        }));
    }
    let count = ways.len();
    if let Some(way) = args.pick.and_then(|n| ways.get(n - 1)) {
        return Ok(way.clone());
    }
    if count == 0 {
        return fail(
            Kind::NothingFound,
            format!("No way to start an app was found in {dir}."),
            "Give the command yourself, and the port it answers on: --command \"npm run dev\" --port 3000",
        );
    }
    if count == 1 && args.pick.is_none() {
        return Ok(ways.into_iter().next().unwrap());
    }
    let choices = ways
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let there = find(apps, &w.dir, &w.command, &templates(w)).is_some();
            let place = if w.rel.is_empty() { "." } else { &w.rel };
            let url = if w.url.is_empty() {
                "no port found"
            } else {
                &w.url
            };
            Choice {
                args: vec!["--pick".into(), (i + 1).to_string()],
                about: json!({
                    "command": w.command, "dir": w.dir, "name": w.name, "url": w.url,
                    "found_in": w.source, "already_registered": there,
                }),
                text: format!(
                    "{}\n             in {place}, {url}, from {}{}",
                    w.command,
                    w.source,
                    if there { ", already registered" } else { "" }
                ),
            }
        })
        .collect();
    Err(Fail {
        kind: Kind::SeveralWays,
        message: match args.pick {
            Some(n) => format!("There is no number {n}; {count} ways were found in {dir}."),
            None => format!("{count} ways to start an app were found in {dir}."),
        },
        next: "Nothing was registered. Run the same command again with one of these added:".into(),
        choices,
    })
}

/// Work out the app from the options and what was found. The notes are for the caller to know.
fn plan(args: &AddArgs, way: Way, apps: &[AppEntry]) -> Result<(Add, Vec<String>), Fail> {
    let mut notes = vec![];
    let mut env = args.env.clone();
    // Without --icon the window finds the project's own, and makes it small.
    let (icon, icon_choice) = match &args.icon {
        Some(file) => (icon_file(file)?, "picked".to_string()),
        None => Default::default(),
    };
    let there = find(apps, &way.dir, &way.command, &templates(&way));

    // The port asked for, in whichever option it's in.
    let in_env = env.get(&way.port_env).and_then(|v| v.trim().parse().ok());
    let asked = match (&args.url, args.port) {
        (Some(url), _) => runner::local_port(url),
        (None, Some(port)) => Some(port),
        (None, None) => in_env.filter(|p| *p > 0),
    };
    let mut command = way.command.clone();
    let mut url = way.url.clone();
    if let Some(port) = asked {
        url = format!("http://localhost:{port}");
        if !way.port_command.is_empty() {
            if port != way.port {
                command = way.port_command.replace("{port}", &port.to_string());
            }
        } else if !way.port_env.is_empty() {
            env.insert(way.port_env.clone(), port.to_string());
        } else if way.port != 0 && port != way.port {
            let place = if way.port_stated {
                &way.url_from
            } else {
                "its config"
            };
            notes.push(format!(
                "This app picks its port itself, so the command still starts it on {}. Change the port in {place} too.",
                way.port
            ));
        }
        let c = crate::check(apps, port, port, there.map_or("", |a| &a.id));
        let moved = there.is_none_or(|a| runner::local_port(&a.url) != Some(port));
        if !c.free && moved {
            notes.push(format!(
                "Port {port} is {}. It was used anyway, since you asked for it.{}",
                taken(&c.app),
                nearby(&c.suggestions)
            ));
        }
    } else if way.port != 0 && args.url.is_none() && there.is_none() {
        let c = crate::check(apps, way.port, way.port, "");
        if !c.free {
            return port_taken(&way, &c.app, &c.suggestions);
        }
        if !way.port_stated {
            notes.push(format!(
                "The project doesn't set a port, so {} is assumed: {}. If it answers on another one, run the same command again with --port N.",
                way.port, way.url_from
            ));
        }
    }
    if let Some(given) = &args.url {
        url = given.clone();
    }
    if url.is_empty() && there.is_none_or(|a| a.url.is_empty()) {
        notes.push(
            "No port was found, so it has no URL and localhostel can't open it or tell when it's up. Run the same command again with --port N to add one.".into(),
        );
    }
    let add = Add {
        same: templates(&way),
        app: AppEntry {
            name: args.name.clone().unwrap_or(way.name),
            dir: way.dir,
            command,
            url,
            env,
            icon,
            icon_choice,
            ..Default::default()
        },
        set_name: args.name.is_some(),
        set_url: asked.is_some() || args.url.is_some(),
        set_icon: args.icon.is_some(),
    };
    Ok((add, notes))
}

fn taken(app: &str) -> String {
    if app.is_empty() {
        "in use by another program right now".into()
    } else {
        format!("already used by {app}")
    }
}

fn nearby(ports: &[u16]) -> String {
    let ports: Vec<_> = ports.iter().take(3).map(u16::to_string).collect();
    if ports.is_empty() {
        String::new()
    } else {
        format!(" Free ports nearby: {}.", ports.join(", "))
    }
}

/// The same words as the window's form, with the ports as choices.
fn port_taken<T>(way: &Way, app: &str, free: &[u16]) -> Result<T, Fail> {
    let port = way.port;
    let mut message = if way.port_stated {
        format!("Port {port}, set in {}, is {}.", way.url_from, taken(app))
    } else {
        format!(
            "The project doesn't set a port, and {} ({port}) is {}.",
            way.url_from,
            taken(app)
        )
    };
    let choice = |port: u16, text: String| Choice {
        args: vec!["--port".into(), port.to_string()],
        about: json!({ "port": port, "meaning": text }),
        text,
    };
    let mut choices = vec![];
    if way.port_command.is_empty() && way.port_env.is_empty() {
        let place = if way.port_stated {
            &way.url_from
        } else {
            "its config"
        };
        message += &format!(" This app picks its port itself, so change it in {place} to move it.");
    } else {
        let others = free.iter().filter(|p| **p != port);
        choices.extend(others.map(|p| choice(*p, "free".into())));
    }
    let keep = if app.is_empty() {
        "keep it, if what's using it is this app's own server"
    } else {
        "keep it anyway; only one of the two apps can run at a time"
    };
    choices.push(choice(port, keep.into()));
    Err(Fail {
        kind: Kind::PortTaken,
        message,
        next: "Nothing was registered. Run the same command again with one of these added:".into(),
        choices,
    })
}

// ---------- the list, wherever it is ----------

const OPEN_IT: &str =
    "Ask the user to open localhostel (from the Start menu or by double-clicking its exe), then run the same command again.";

fn out_of_reach<T>(message: impl Into<String>, next: &str) -> Result<T, Fail> {
    fail(
        Kind::OutOfReach,
        message,
        format!("Nothing was changed. {next}"),
    )
}

fn private_copy<T>(real: &str) -> Result<T, Fail> {
    out_of_reach(
        format!("This shell runs inside a packaged Windows app, and Windows gives it a private copy of localhostel's list that the user never sees ({real}). localhostel isn't open, so there's no other way to reach the real one."),
        OPEN_IT,
    )
}

/// The open localhostel, if there is one.
fn open_app(registry: &Path) -> Result<Option<Link>, Fail> {
    let started = Instant::now();
    loop {
        match handoff::connect(registry) {
            Ok(Some(link)) => return Ok(Some(link)),
            Err(e) => {
                return out_of_reach(
                    format!("{e}."),
                    "Ask the user to close localhostel and open it again, then run the same command again. Closing it stops the apps it runs.",
                )
            }
            Ok(None) => {}
        }
        // A test list has nothing to do with the windows on the screen.
        if store::data_dir_override().is_some() || !win::window_open() {
            return Ok(None);
        }
        // Just starting up, perhaps.
        if started.elapsed() > Duration::from_secs(3) {
            return out_of_reach(
                "A localhostel window is open that can't take requests, most likely an older version. It would overwrite anything registered now.",
                "Ask the user to close it and open this version, then run the same command again. Closing it stops the apps it runs.",
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn ask(link: Link, request: Request) -> Result<Reply, Fail> {
    match link.ask(request) {
        Ok(Reply::Error(e)) => fail(Kind::Failed, format!("{e}."), "Nothing was registered."),
        Ok(Reply::Private(real)) => out_of_reach(
            format!("The localhostel that's open was started from inside a packaged Windows app, so its list is a private copy that the user's own localhostel never sees ({real})."),
            "Ask the user to close it and open localhostel from the Start menu or by double-clicking its exe, then run the same command again.",
        ),
        Ok(reply) => Ok(reply),
        Err(e) => fail(
            Kind::Failed,
            format!("{e}, so it's not certain whether anything was registered."),
            "Run localhostel.exe list to see. Running the same add again is safe.",
        ),
    }
}

fn broken(e: String) -> Fail {
    Fail {
        kind: Kind::Failed,
        message: format!("{e}."),
        next: "Nothing was registered.".into(),
        choices: vec![],
    }
}

/// The registered apps, and whether they came from the open window.
fn current(registry: &Path) -> Result<(Vec<AppEntry>, bool), Fail> {
    if let Some(link) = open_app(registry)? {
        return match ask(link, Request::List)? {
            Reply::Apps(apps) => Ok((apps, true)),
            _ => Err(broken("localhostel gave an answer that doesn't fit".into())),
        };
    }
    if let Some(real) = win::reads_private_copy(registry) {
        return private_copy(&real);
    }
    let apps = store::read(registry).map_err(broken)?;
    Ok((apps.unwrap_or_default(), false))
}

fn put(registry: &Path, add: Add) -> Result<(Added, bool), Fail> {
    if let Some(link) = open_app(registry)? {
        return hand_over(link, add);
    }
    if let Some(real) = registry.parent().and_then(win::writes_go_private) {
        return private_copy(&real);
    }
    let lock = store::lock(registry).map_err(broken)?;
    // It may have opened just now. Holding the lock, that can't happen any more.
    if let Some(link) = open_app(registry)? {
        drop(lock);
        return hand_over(link, add);
    }
    store::migrate_old_name(registry);
    let (_, added) =
        store::change(&lock, registry, None, |apps| register(apps, add)).map_err(broken)?;
    Ok((added, false))
}

fn hand_over(link: Link, add: Add) -> Result<(Added, bool), Fail> {
    match ask(link, Request::Add(Box::new(add)))? {
        Reply::Added(added) => Ok((*added, true)),
        _ => Err(broken("localhostel gave an answer that doesn't fit".into())),
    }
}

// ---------- output ----------

/// Text and JSON of an answer.
struct Said {
    text: String,
    json: Value,
}

/// An app without its icon, which is long, and its variables' values, which can be secret.
fn row(app: &AppEntry) -> Value {
    json!({
        "id": app.id, "name": app.name, "dir": app.dir, "command": app.command, "url": app.url,
        "env_names": app.env.keys().collect::<Vec<_>>(), "has_icon": !app.icon.is_empty(),
    })
}

fn describe(app: &AppEntry) -> String {
    let mut out = format!("  folder   {}\n  command  {}\n", app.dir, app.command);
    if !app.url.is_empty() {
        out += &format!("  url      {}\n", app.url);
    }
    if !app.env.is_empty() {
        let names: Vec<_> = app.env.keys().map(String::as_str).collect();
        out += &format!("  env      {}\n", names.join(", "));
    }
    out
}

fn add(args: &AddArgs) -> Result<Said, Fail> {
    let folder = full_folder(&args.folder)?;
    let registry = store::registry_path().map_err(broken)?;
    let (apps, _) = current(&registry)?;
    let way = choose(args, discover::discover(&folder), &apps)?;
    let (add, notes) = plan(args, way, &apps)?;
    let (added, open) = put(&registry, add)?;

    let app = &added.app;
    let (result, mut text) = match (added.is_new, added.changes.is_empty()) {
        (true, _) => (
            "added",
            format!("Registered \"{}\". It was not started.\n", app.name),
        ),
        (false, true) => (
            "unchanged",
            format!(
                "\"{}\" was already registered. Nothing changed.\n",
                app.name
            ),
        ),
        (false, false) => (
            "changed",
            format!(
                "\"{}\" was already registered. Changed: {}.\n",
                app.name,
                added.changes.join("; ")
            ),
        ),
    };
    text += &describe(app);
    for note in &notes {
        text += &format!("Note: {note}\n");
    }
    text += if open {
        "localhostel is open and shows it now.\n"
    } else {
        "localhostel is closed; it's in the list the next time it opens.\n"
    };
    Ok(Said {
        text,
        json: json!({
            "ok": true, "result": result, "app": row(app), "changes": added.changes,
            "notes": notes, "window_open": open,
        }),
    })
}

fn list() -> Result<Said, Fail> {
    let registry = store::registry_path().map_err(broken)?;
    let (apps, open) = current(&registry)?;
    let mut text = match apps.len() {
        0 => "No apps are registered yet.\n".to_string(),
        1 => "1 app is registered.\n".to_string(),
        n => format!("{n} apps are registered.\n"),
    };
    for app in &apps {
        text += &format!("\n{}\n{}", app.name, describe(app));
    }
    Ok(Said {
        text,
        json: json!({
            "ok": true, "apps": apps.iter().map(row).collect::<Vec<_>>(), "window_open": open,
        }),
    })
}

fn say_failure(f: &Fail) -> Said {
    let mut text = format!("{}\n{}\n", f.message, f.next);
    for c in &f.choices {
        text += &format!("  {:<9}  {}\n", c.args.join(" "), c.text);
    }
    Said {
        text,
        json: json!({
            "ok": false, "exit_code": f.kind.code(), "error": f.kind.name(),
            "message": f.message, "next": f.next, "choices": f.choices,
        }),
    }
}

/// JSON in plain ASCII: PowerShell 5 reads a program's output in an old code page.
fn ascii(json: &Value) -> String {
    let mut out = String::new();
    for c in json.to_string().chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out += &format!("\\u{unit:04x}");
            }
        }
    }
    out
}

/// Run one command and give its exit code.
pub fn run(args: Vec<OsString>) -> i32 {
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().to_string())
        .collect();
    let as_json = args.iter().any(|a| a == "--json");
    let done = parse(&args).and_then(|verb| match verb {
        Verb::Help => Ok(Said {
            text: HELP.replace("\r\n", "\n"),
            json: json!({ "ok": true, "help": HELP.replace("\r\n", "\n") }),
        }),
        Verb::Version => Ok(Said {
            text: format!("localhostel {}\n", env!("CARGO_PKG_VERSION")),
            json: json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }),
        }),
        Verb::List => list(),
        Verb::Add(args) => add(&args),
    });
    let (said, code) = match done {
        Ok(said) => (said, 0),
        Err(f) => (say_failure(&f), f.kind.code()),
    };
    let text = if as_json {
        ascii(&said.json) + "\n"
    } else {
        said.text
    };
    // Whoever reads this may stop early, as `| head` does.
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|_| out.flush());
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &[&str]) -> Result<Verb, Fail> {
        parse(&line.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    fn vite() -> Way {
        Way {
            command: "npm run dev".into(),
            url: "http://localhost:45173".into(),
            port: 45173,
            url_from: "Vite's default".into(),
            port_command: "npm run dev -- --port {port}".into(),
            dir: r"C:\code\site".into(),
            name: "site".into(),
            ..Default::default()
        }
    }

    fn put(apps: &mut Vec<AppEntry>, args: &AddArgs, way: Way) -> Added {
        let (add, _) = plan(args, way, apps).unwrap();
        register(apps, add).unwrap()
    }

    #[test]
    fn reads_the_options() {
        let Ok(Verb::Add(a)) = args(&[
            "add",
            r"C:\my site",
            "--port=4000",
            "--env",
            "A=1=2",
            "--env",
            "B=",
            "--name",
            "Çağrı",
            "--json",
        ]) else {
            panic!()
        };
        assert_eq!(a.folder, r"C:\my site");
        assert_eq!(a.port, Some(4000));
        assert_eq!(a.name.as_deref(), Some("Çağrı"));
        assert_eq!(a.env["A"], "1=2");
        assert_eq!(a.env["B"], "");
        assert_eq!(args(&[]).unwrap(), Verb::Help);
        assert_eq!(args(&["add", "x", "--help"]).unwrap(), Verb::Help);
        assert_eq!(args(&["list", "--json"]).unwrap(), Verb::List);
    }

    #[test]
    fn explains_mistakes() {
        for (line, says) in [
            (&["add"][..], "needs the project's folder"),
            (&["add", "a", "b"], "quotes"),
            (&["add", "C:\\a b\" --name x"], "closing quote"),
            (&["add", "a", "--port", "--name"], "--port needs a value"),
            (&["add", "a", "--port", "70000"], "65535"),
            (
                &["add", "a", "--port", "1", "--url", "localhost:1"],
                "not both",
            ),
            (&["add", "a", "--url", "file:///c:/x"], "address"),
            (&["add", "a", "--env", "X"], "KEY=value"),
            (&["add", "a", "--prot", "1"], "no option --prot"),
            (&["remove", "a"], "no command remove"),
            (&["--json", "--port", "1"], "missing"),
        ] {
            let f = args(line).unwrap_err();
            assert_eq!(f.kind, Kind::Usage);
            assert!(f.message.contains(says), "{line:?}: {}", f.message);
        }
    }

    #[test]
    fn the_same_app_stays_one() {
        let mut apps = vec![];
        let first = put(&mut apps, &AddArgs::default(), vite());
        assert!(first.is_new && !first.app.id.is_empty());
        let again = put(&mut apps, &AddArgs::default(), vite());
        assert!(!again.is_new && again.changes.is_empty());

        // Another port is the same app, moved; and a plain add still finds it there.
        let port = AddArgs {
            port: Some(45999),
            ..Default::default()
        };
        let moved = put(&mut apps, &port, vite());
        assert_eq!(moved.app.command, "npm run dev -- --port 45999");
        assert_eq!(moved.changes.len(), 2);
        let again = put(&mut apps, &AddArgs::default(), vite());
        assert!(again.changes.is_empty());
        assert_eq!(again.app.url, "http://localhost:45999");
        assert_eq!(apps.len(), 1);

        // The folder can be written differently.
        let mut way = vite();
        way.dir = "c:/CODE/site/".into();
        assert!(!put(&mut apps, &AddArgs::default(), way).is_new);
        // Another command is another app.
        let mut way = vite();
        way.command = "npm run preview".into();
        way.port_command = "npm run preview -- --port {port}".into();
        assert!(put(&mut apps, &port, way).is_new);
        assert_eq!(apps.len(), 2);
    }

    #[test]
    fn a_port_moves_through_the_variable() {
        let mut way = vite();
        way.port_command.clear();
        way.port_env = "PORT".into();
        let mut apps = vec![];
        let env = AddArgs {
            env: [("PORT".to_string(), "45888".to_string())].into(),
            ..Default::default()
        };
        assert_eq!(put(&mut apps, &env, way).app.url, "http://localhost:45888");
    }

    #[test]
    fn a_taken_port_comes_back_as_a_choice() {
        let mut apps = vec![];
        // Its own port: tests run side by side, and checking a port holds it for a moment.
        let site = Way {
            url: "http://localhost:46173".into(),
            port: 46173,
            ..vite()
        };
        put(&mut apps, &AddArgs::default(), site.clone());
        let mut other = site;
        other.dir = r"C:\code\other".into();
        let f = plan(&AddArgs::default(), other.clone(), &apps)
            .err()
            .unwrap();
        assert_eq!(f.kind, Kind::PortTaken);
        assert!(f.message.contains("already used by site"), "{}", f.message);
        assert_eq!(f.choices[0].args[0], "--port");
        assert_ne!(f.choices[0].args[1], "46173");
        // Asking for it anyway works, with a note.
        let keep = AddArgs {
            port: Some(46173),
            ..Default::default()
        };
        let (_, notes) = plan(&keep, other, &apps).unwrap();
        assert!(notes[0].contains("already used by site"));
    }

    #[test]
    fn several_ways_are_never_guessed() {
        let found = || Discovery {
            name: "site".into(),
            dir: r"C:\code\site".into(),
            ways: vec![
                vite(),
                Way {
                    command: "npm start".into(),
                    ..vite()
                },
            ],
            checks: vec![],
            folders: 1,
            millis: 0,
        };
        let f = choose(&AddArgs::default(), found(), &[]).unwrap_err();
        assert_eq!((f.kind, f.choices.len()), (Kind::SeveralWays, 2));
        let pick = |n| AddArgs {
            pick: Some(n),
            ..Default::default()
        };
        assert_eq!(choose(&pick(2), found(), &[]).unwrap().command, "npm start");
        assert_eq!(
            choose(&pick(3), found(), &[]).unwrap_err().kind,
            Kind::SeveralWays
        );
        let own = AddArgs {
            command: Some("make run".into()),
            ..Default::default()
        };
        let way = choose(&own, found(), &[]).unwrap();
        assert_eq!(
            (way.command.as_str(), way.port, way.name.as_str()),
            ("make run", 0, "site")
        );
    }

    #[test]
    fn json_is_ascii() {
        let v = json!({ "a": "Çiğ 🐟" });
        assert!(ascii(&v).is_ascii());
        assert_eq!(serde_json::from_str::<Value>(&ascii(&v)).unwrap(), v);
    }
}
