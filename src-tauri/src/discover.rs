//! Looks through a project folder, and a few levels of subfolders, for the usual ways to start a
//! local web app: package.json scripts (Vite, Next, Astro, Angular, CRA, Nuxt, SvelteKit, Remix,
//! Gatsby, plain Node servers), Python (Django, Flask, FastAPI, Streamlit, Gradio, http.server),
//! Docker Compose, a Procfile, Makefile and justfile targets, Deno, Go, Rust, Rails and Rack, PHP and
//! Laravel, ASP.NET, Spring Boot, and plain static sites. It only reads files; nothing is run.
//!
//! Every way it finds comes back best first, grouped by folder, with its port, where that port came
//! from, how to move it to another port, and an icon file if the app has one.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

/// One way to start an app.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Way {
    /// e.g. "npm run dev".
    pub command: String,
    /// e.g. "http://localhost:5173", or empty when no port could be worked out.
    pub url: String,
    /// The port in `url`, 0 when there's none.
    pub port: u16,
    /// Where the port came from, e.g. "--port in the dev script" or "Vite's default".
    pub url_from: String,
    /// The project sets this port itself (config, script, .env, README), rather than it being a
    /// framework default. A stated port is kept as is when it's free.
    pub port_stated: bool,
    /// The command with `{port}` where another port goes, e.g. "npm run dev -- --port {port}".
    /// Empty when the port can't be moved from the command line.
    pub port_command: String,
    /// Or the environment variable that moves it, e.g. "PORT".
    pub port_env: String,
    /// What it was found in, e.g. `package.json, script "dev"`.
    pub source: String,
    /// The folder the command runs in.
    pub dir: String,
    /// That folder relative to the picked one, "" for the picked folder itself.
    pub rel: String,
    /// The app's name: package.json "name", else the folder's name.
    pub name: String,
    /// An icon file found in the app's folder, as a data: URL, and its path in the folder.
    pub icon: String,
    pub icon_from: String,
}

/// One kind of setup that was looked for, and whether it turned up anywhere.
#[derive(Serialize, Clone, Debug)]
pub struct Check {
    pub label: String,
    pub found: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Discovery {
    pub name: String,
    pub dir: String,
    pub ways: Vec<Way>,
    pub checks: Vec<Check>,
    /// How many folders were looked in, and how long it took.
    pub folders: usize,
    pub millis: u64,
}

/// How far below the picked folder to look, and when to stop so it stays quick.
const MAX_DEPTH: usize = 3;
const MAX_FOLDERS: usize = 600;
const TIME_BUDGET: Duration = Duration::from_millis(400);
/// At most this many ways in all, and per folder.
const MAX_WAYS: usize = 12;
const MAX_PER_FOLDER: usize = 3;

/// Folders that never hold an app's own start command: dependencies, build output, caches,
/// virtualenvs, and asset or test folders inside an app.
const SKIP: [&str; 30] = [
    "node_modules",
    "dist",
    "build",
    "out",
    "target",
    "vendor",
    "venv",
    "env",
    "__pycache__",
    "coverage",
    "bin",
    "obj",
    "tmp",
    "temp",
    "logs",
    "public",
    "static",
    "assets",
    "fixtures",
    "examples",
    "example",
    "test",
    "tests",
    "__tests__",
    "docs",
    "site-packages",
    "Pods",
    "android",
    "ios",
    "storybook-static",
];

pub fn discover(root: &Path) -> Discovery {
    let started = Instant::now();
    let folder_name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let name = package_name(root).unwrap_or_else(|| folder_name(root));

    let mut checks: Vec<Check> = LABELS
        .iter()
        .map(|l| Check {
            label: l.to_string(),
            found: false,
        })
        .collect();
    let mut ways: Vec<Way> = Vec::new();
    // Breadth first, so the picked folder and shallow apps come first.
    let mut queue: Vec<(PathBuf, String, usize, bool)> =
        vec![(root.to_path_buf(), String::new(), 0, false)];
    let mut folders = 0;
    let mut head = 0;
    while head < queue.len() && folders < MAX_FOLDERS && started.elapsed() < TIME_BUDGET {
        let (dir, rel, depth, inside_app) = queue[head].clone();
        head += 1;
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        folders += 1;
        let mut names = HashSet::new();
        let mut subdirs = Vec::new();
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir && depth < MAX_DEPTH && !n.starts_with('.') && !SKIP.contains(&n.as_str()) {
                subdirs.push(n.clone());
            }
            names.insert(n);
        }
        let here = Folder {
            dir: &dir,
            names: &names,
            inside_app,
        };
        // A project's own root: anything below it is part of it, not a separate static site.
        let is_project = [
            "package.json",
            "Cargo.toml",
            "go.mod",
            "pyproject.toml",
            "manifest.json",
        ]
        .iter()
        .any(|n| here.has(n));
        let mut found_here = 0;
        for (idx, detect) in DETECTORS.iter().enumerate() {
            let found = detect(&here);
            if !found.is_empty() {
                checks[idx].found = true;
            }
            for f in found {
                if found_here >= MAX_PER_FOLDER {
                    break;
                }
                found_here += 1;
                let (icon, icon_from) = find_icon(&dir);
                ways.push(Way {
                    command: f.command,
                    url: f.port.map(local).unwrap_or_default(),
                    port: f.port.unwrap_or(0),
                    url_from: f.from,
                    port_stated: f.stated,
                    port_command: f.port_command,
                    port_env: f.port_env,
                    source: if rel.is_empty() {
                        f.source
                    } else {
                        format!("{rel}/{}", f.source)
                    },
                    dir: dir.to_string_lossy().to_string(),
                    rel: rel.clone(),
                    name: package_name(&dir).unwrap_or_else(|| {
                        if rel.is_empty() {
                            name.clone()
                        } else {
                            folder_name(&dir)
                        }
                    }),
                    icon,
                    icon_from,
                });
            }
        }
        subdirs.sort();
        for s in subdirs {
            let child_rel = if rel.is_empty() {
                s.clone()
            } else {
                format!("{rel}/{s}")
            };
            queue.push((
                dir.join(&s),
                child_rel,
                depth + 1,
                inside_app || found_here > 0 || is_project,
            ));
        }
    }
    ways.dedup_by(|a, b| a.command == b.command && a.dir == b.dir);
    ways.truncate(MAX_WAYS);

    Discovery {
        name,
        dir: root.to_string_lossy().to_string(),
        ways,
        checks,
        folders,
        millis: started.elapsed().as_millis() as u64,
    }
}

/// One folder being looked at: its path and the names of what's in it.
struct Folder<'a> {
    dir: &'a Path,
    names: &'a HashSet<String>,
    /// A folder above this one already runs as an app (so a stray index.html here is its asset).
    inside_app: bool,
}

impl Folder<'_> {
    fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }
    fn first(&self, names: &[&str]) -> Option<String> {
        names.iter().find(|n| self.has(n)).map(|n| n.to_string())
    }
    fn read(&self, name: &str) -> Option<String> {
        if self.has(name) {
            read(&self.dir.join(name))
        } else {
            None
        }
    }
    fn ends_with(&self, suffix: &str) -> Option<String> {
        let mut v: Vec<_> = self
            .names
            .iter()
            .filter(|n| n.ends_with(suffix))
            .cloned()
            .collect();
        v.sort();
        v.into_iter().next()
    }
}

/// What a detector found: the command, and everything about its port.
#[derive(Default)]
struct Found {
    command: String,
    source: String,
    port: Option<u16>,
    from: String,
    stated: bool,
    port_command: String,
    port_env: String,
}

impl Found {
    fn new(command: impl Into<String>, source: impl Into<String>) -> Self {
        Found {
            command: command.into(),
            source: source.into(),
            ..Default::default()
        }
    }
    /// A port the project sets itself.
    fn stated(mut self, port: u16, from: impl Into<String>) -> Self {
        self.port = Some(port);
        self.from = from.into();
        self.stated = true;
        self
    }
    /// A framework default, or a port this command picks.
    fn default_port(mut self, port: u16, from: impl Into<String>) -> Self {
        self.port = Some(port);
        self.from = from.into();
        self
    }
    fn port_from(self, p: Option<(u16, String)>) -> Self {
        match p {
            Some((port, from)) => self.stated(port, from),
            None => self,
        }
    }
    fn moved_by(mut self, template: impl Into<String>) -> Self {
        self.port_command = template.into();
        self
    }
    fn moved_by_env(mut self, var: &str) -> Self {
        self.port_env = var.to_string();
        self
    }
}

const LABELS: [&str; 13] = [
    "package.json",
    "Python",
    "Docker Compose",
    "Procfile",
    "Makefile, justfile",
    "Deno",
    "Go",
    "Rust",
    "Ruby",
    "PHP",
    ".NET",
    "Java",
    "index.html",
];
const DETECTORS: [fn(&Folder) -> Vec<Found>; 13] = [
    node,
    python,
    compose,
    procfile,
    make,
    deno,
    go,
    rust,
    ruby,
    php,
    dotnet,
    java,
    static_site,
];

fn read(path: &Path) -> Option<String> {
    // Config and entry files are small; don't read anything big by accident.
    if fs::metadata(path).ok()?.len() > 512 * 1024 {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn package_name(dir: &Path) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(&read(&dir.join("package.json"))?).ok()?;
    json.get("name")
        .and_then(|n| n.as_str())
        .map(String::from)
        .filter(|n| !n.is_empty())
}

fn local(port: u16) -> String {
    format!("http://localhost:{port}")
}

/// The port number right after one of `flags` in `text`, e.g. "vite --port 3001" -> 3001.
fn port_after(text: &str, flags: &[&str]) -> Option<u16> {
    for flag in flags {
        let mut rest = text;
        while let Some(i) = rest.find(flag) {
            rest = &rest[i + flag.len()..];
            let digits: String = rest
                .trim_start_matches([' ', '=', ':', '"', '\'', '\t'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(p) = digits.parse::<u16>() {
                if p >= 80 {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// PORT=1234 in the folder's .env files.
fn env_port(f: &Folder) -> Option<(u16, String)> {
    for file in [".env", ".env.local", ".env.development", ".env.example"] {
        let Some(text) = f.read(file) else { continue };
        let port = text.lines().find_map(|l| {
            let v = l.trim().strip_prefix("PORT=")?;
            v.trim().trim_matches(['"', '\'']).parse::<u16>().ok()
        });
        if let Some(p) = port {
            return Some((p, format!("PORT in {file}")));
        }
    }
    None
}

/// A localhost address written in the folder's README, e.g. "open http://localhost:8501".
fn readme_port(f: &Folder) -> Option<(u16, String)> {
    let text = f.read("README.md").or_else(|| f.read("readme.md"))?;
    port_after(&text, &["http://localhost:", "http://127.0.0.1:"])
        .map(|p| (p, "the README".to_string()))
}

// ---------- Node ----------

fn node(f: &Folder) -> Vec<Found> {
    let Some(json) = f
        .read("package.json")
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return vec![];
    };
    let pm = if f.has("pnpm-lock.yaml") {
        "pnpm"
    } else if f.has("yarn.lock") {
        "yarn"
    } else if f.has("bun.lockb") || f.has("bun.lock") {
        "bun"
    } else {
        "npm"
    };
    let deps: Vec<String> = ["dependencies", "devDependencies"]
        .iter()
        .filter_map(|k| json.get(k).and_then(|d| d.as_object()))
        .flat_map(|d| d.keys().cloned())
        .collect();
    let scripts = json.get("scripts").and_then(|s| s.as_object());
    let mut out = vec![];
    for s in ["dev", "start", "serve", "preview"] {
        let Some(body) = scripts.and_then(|x| x.get(s)).and_then(|b| b.as_str()) else {
            continue;
        };
        if !runs_a_server(body) {
            continue;
        }
        let command = if pm == "npm" && s != "start" {
            format!("npm run {s}")
        } else {
            format!("{pm} {s}")
        };
        // Extra arguments reach the script after "--" with npm, directly with the others.
        let pass = if pm == "npm" {
            format!("{command} --")
        } else {
            command.clone()
        };
        let found = Found::new(command, format!("package.json, script \"{s}\""));
        out.push(node_port(f, found, s, body, &deps, &pass));
    }
    out
}

/// Scripts that build, test, or start a desktop or phone app aren't a local web server.
fn runs_a_server(body: &str) -> bool {
    let first = body.split_whitespace().next().unwrap_or("");
    let not_web = [
        "tsc",
        "tsup",
        "rollup",
        "unbuild",
        "babel",
        "eslint",
        "jest",
        "vitest",
        "prettier",
        "tauri",
        "electron",
        "electron-forge",
        "electron-vite",
        "expo",
        "react-native",
        "cap",
        "wxt",
        "plasmo",
        "web-ext",
        "echo",
        "exit",
    ];
    if not_web.contains(&first) {
        return false;
    }
    !body.contains("--watch") || body.contains("nodemon") || body.contains("node --watch")
}

fn node_port(
    f: &Folder,
    found: Found,
    script: &str,
    body: &str,
    deps: &[String],
    pass: &str,
) -> Found {
    let has = |d: &str| deps.iter().any(|x| x == d);
    let uses = |tool: &str| body.split_whitespace().any(|w| w == tool) || has(tool);
    let config = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| f.read(n).map(|t| (n.to_string(), t)))
    };
    let in_script = port_after(body, &["--port", "-p ", "PORT="])
        .map(|p| (p, format!("the port in the {script} script")));
    let flag = |flag: &str| format!("{pass} {flag} {{port}}");
    // A port written into the script itself is changed there, not by adding a second flag.
    let with = |found: Found, default: u16, from: &str, template: String| match in_script.clone() {
        Some((p, why)) => found.stated(p, why),
        None => found.default_port(default, from).moved_by(template),
    };

    if uses("vite") || has("@sveltejs/kit") {
        if script == "preview" {
            return with(found, 4173, "Vite's preview default", flag("--port"));
        }
        if let Some((n, t)) = config(&[
            "vite.config.ts",
            "vite.config.js",
            "vite.config.mjs",
            "vite.config.mts",
        ]) {
            if let (None, Some(p)) = (&in_script, port_after(&t, &["port:"])) {
                return found
                    .stated(p, format!("server.port in {n}"))
                    .moved_by(flag("--port"));
            }
        }
        return with(found, 5173, "Vite's default", flag("--port"));
    }
    if uses("astro") {
        if let Some((n, t)) = config(&["astro.config.mjs", "astro.config.ts", "astro.config.js"]) {
            if let (None, Some(p)) = (&in_script, port_after(&t, &["port:"])) {
                return found
                    .stated(p, format!("server.port in {n}"))
                    .moved_by(flag("--port"));
            }
        }
        return with(found, 4321, "Astro's default", flag("--port"));
    }
    if uses("ng") || has("@angular/core") {
        return with(found, 4200, "Angular's default", flag("--port"));
    }
    if uses("gatsby") {
        return with(found, 8000, "Gatsby's default", flag("--port"));
    }
    if uses("next") || uses("nuxt") || uses("nuxi") {
        let fw = if uses("next") { "Next.js" } else { "Nuxt" };
        return match (in_script.clone(), env_port(f)) {
            (Some((p, why)), _) => found.stated(p, why),
            (None, Some((p, why))) => found.stated(p, why).moved_by_env("PORT"),
            _ => found
                .default_port(3000, format!("{fw}'s default"))
                .moved_by(flag("--port")),
        };
    }
    if uses("react-scripts") || has("@remix-run/dev") {
        let fw = if uses("react-scripts") {
            "Create React App"
        } else {
            "Remix"
        };
        return match env_port(f) {
            Some((p, why)) => found.stated(p, why).moved_by_env("PORT"),
            None => found
                .default_port(3000, format!("{fw}'s default"))
                .moved_by_env("PORT"),
        };
    }
    if body.contains("webpack serve") || body.contains("webpack-dev-server") {
        return with(found, 8080, "webpack's default", flag("--port"));
    }
    if body.contains("http-server") {
        return with(found, 8080, "http-server's default", flag("-p"));
    }
    if body.contains("live-server") {
        return with(
            found,
            8080,
            "live-server's default",
            format!("{pass} --port={{port}}"),
        );
    }
    if body.split_whitespace().next() == Some("serve") {
        return with(found, 3000, "serve's default", flag("-l"));
    }
    // A plain Node server: the script, then .env, then the file it runs, then the README.
    if let Some((p, why)) = in_script {
        return found.stated(p, why);
    }
    let entry = body.split_whitespace().find(|w| {
        [".js", ".mjs", ".cjs", ".ts"]
            .iter()
            .any(|e| w.ends_with(e))
    });
    let code = entry.and_then(|e| read(&f.dir.join(e))).unwrap_or_default();
    let reads_port = code.contains("process.env.PORT");
    let found = if reads_port {
        found.moved_by_env("PORT")
    } else {
        found
    };
    if let Some(p) = env_port(f) {
        return found.port_from(Some(p));
    }
    if let Some(p) = port_after(
        &code,
        &["PORT ||", "PORT ??", ".listen(", "port:", "port ="],
    ) {
        return found.stated(p, entry.unwrap_or_default().to_string());
    }
    found.port_from(readme_port(f))
}

// ---------- Python ----------

/// Use the project's own virtualenv if it has one.
pub fn python_for(dir: &Path) -> String {
    for venv in [".venv", "venv"] {
        let win: PathBuf = [venv, "Scripts", "python.exe"].iter().collect();
        let unix: PathBuf = [venv, "bin", "python"].iter().collect();
        if cfg!(windows) && dir.join(&win).exists() {
            return win.to_string_lossy().to_string();
        }
        if !cfg!(windows) && dir.join(&unix).exists() {
            return unix.to_string_lossy().to_string();
        }
    }
    if cfg!(windows) { "python" } else { "python3" }.to_string()
}

fn python(f: &Folder) -> Vec<Found> {
    let py = python_for(f.dir);
    let readme = readme_port(f);
    // A README address wins over the framework's default.
    let or_default = |found: Found, port: u16, fw: &str| match readme.clone() {
        Some((p, why)) => found.stated(p, why),
        None => found.default_port(port, format!("{fw}'s default")),
    };
    if f.has("manage.py") {
        let found = Found::new(format!("{py} manage.py runserver"), "manage.py (Django)")
            .moved_by(format!("{py} manage.py runserver {{port}}"));
        return vec![or_default(found, 8000, "Django")];
    }
    // The usual entry files, then any other *server.py or serve*.py.
    let mut files: Vec<String> = [
        "main.py",
        "app.py",
        "server.py",
        "streamlit_app.py",
        "run.py",
        "api.py",
        "wsgi.py",
        "asgi.py",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut extra: Vec<String> = f
        .names
        .iter()
        .filter(|n| {
            n.ends_with(".py")
                && (n.ends_with("server.py") || n.starts_with("serve"))
                && !files.contains(n)
        })
        .cloned()
        .collect();
    extra.sort();
    files.extend(extra);
    for file in &files {
        let file = file.as_str();
        let Some(code) = f.read(file) else { continue };
        let module = file.trim_end_matches(".py");
        let in_code =
            port_after(&code, &["port=", "port =", "server_port="]).map(|p| (p, file.to_string()));
        let reads_env = code.contains("environ") && code.contains("PORT");
        let found = if code.contains("import streamlit") || code.contains("from streamlit") {
            let f = Found::new(
                format!("{py} -m streamlit run {file}"),
                format!("{file} (Streamlit)"),
            )
            .moved_by(format!(
                "{py} -m streamlit run {file} --server.port {{port}}"
            ));
            or_default(f, 8501, "Streamlit")
        } else if code.contains("gradio") && code.contains(".launch(") {
            let f = Found::new(format!("{py} {file}"), format!("{file} (Gradio)"));
            match in_code {
                Some(p) => f.port_from(Some(p)),
                None => or_default(f, 7860, "Gradio").moved_by_env("GRADIO_SERVER_PORT"),
            }
        } else if code.contains("FastAPI(") {
            if code.contains("uvicorn.run(") {
                let f = Found::new(format!("{py} {file}"), format!("{file} (FastAPI)"));
                let f = if reads_env { f.moved_by_env("PORT") } else { f };
                if in_code.is_some() {
                    f.port_from(in_code)
                } else {
                    or_default(f, 8000, "Uvicorn")
                }
            } else {
                let cmd = format!("{py} -m uvicorn {module}:app --reload");
                let f = Found::new(cmd.clone(), format!("{file} (FastAPI)"))
                    .moved_by(format!("{cmd} --port {{port}}"));
                or_default(f, 8000, "Uvicorn")
            }
        } else if code.contains("Flask(") {
            if code.contains(".run(") {
                let f = Found::new(format!("{py} {file}"), format!("{file} (Flask)"));
                let f = if reads_env { f.moved_by_env("PORT") } else { f };
                if in_code.is_some() {
                    f.port_from(in_code)
                } else {
                    or_default(f, 5000, "Flask")
                }
            } else {
                let cmd = format!("{py} -m flask --app {module} run");
                let f = Found::new(cmd.clone(), format!("{file} (Flask)"))
                    .moved_by(format!("{cmd} --port {{port}}"));
                or_default(f, 5000, "Flask")
            }
        } else if code.contains("HTTPServer")
            || code.contains("http.server")
            || code.contains("aiohttp")
        {
            let f = Found::new(format!("{py} {file}"), file);
            let p = port_after(
                &code,
                &[
                    "port=",
                    "PORT =",
                    "PORT=",
                    "(\"\", ",
                    "('', ",
                    "\"localhost\", ",
                    "'localhost', ",
                    "http://localhost:",
                    "http://127.0.0.1:",
                ],
            );
            let f = if reads_env { f.moved_by_env("PORT") } else { f };
            match p {
                Some(p) => f.stated(p, file),
                None => f.port_from(readme.clone()),
            }
        } else {
            continue;
        };
        return vec![found];
    }
    vec![]
}

// ---------- the rest ----------

fn compose(f: &Folder) -> Vec<Found> {
    let Some(file) = f.first(&[
        "compose.yaml",
        "compose.yml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ]) else {
        return vec![];
    };
    let text = f.read(&file).unwrap_or_default();
    // The host side of the first published port: `- "8080:80"` or `- 8080:80`.
    let mut port = None;
    let mut in_ports = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("ports:") {
            in_ports = true;
            continue;
        }
        if !in_ports {
            continue;
        }
        if let Some(entry) = t.strip_prefix('-') {
            let parts: Vec<&str> = entry.trim().trim_matches(['"', '\'']).split(':').collect();
            if parts.len() >= 2 {
                port = parts[parts.len() - 2].parse::<u16>().ok();
                if port.is_some() {
                    break;
                }
            }
        } else if !t.is_empty() {
            in_ports = false;
        }
    }
    let found = Found::new("docker compose up", file.clone());
    vec![match port {
        Some(p) => found.stated(p, format!("ports in {file}")),
        None => found,
    }]
}

fn procfile(f: &Folder) -> Vec<Found> {
    let Some(text) = f.read("Procfile") else {
        return vec![];
    };
    let Some(cmd) = text.lines().find_map(|l| l.strip_prefix("web:")) else {
        return vec![];
    };
    let cmd = cmd.trim().to_string();
    let found = Found::new(cmd.clone(), "Procfile, web");
    let found = if cmd.contains("$PORT") {
        found.moved_by_env("PORT")
    } else {
        found
    };
    match port_after(&cmd, &["--port", "-p ", "PORT="]) {
        Some(p) => vec![found.stated(p, "the Procfile")],
        None => vec![found.port_from(env_port(f).or_else(|| readme_port(f)))],
    }
}

fn make(f: &Folder) -> Vec<Found> {
    for (file, tool) in [
        ("Makefile", "make"),
        ("makefile", "make"),
        ("justfile", "just"),
        ("Justfile", "just"),
    ] {
        let Some(text) = f.read(file) else { continue };
        let mut out = vec![];
        for target in ["dev", "run", "serve", "start", "up"] {
            let defined = text.lines().any(|l| {
                l.strip_prefix(target).is_some_and(|rest| {
                    let rest = rest.trim_start();
                    (rest.starts_with(':') && !rest.starts_with(":="))
                        || (tool == "just" && rest.contains(':'))
                })
            });
            if !defined {
                continue;
            }
            let found = Found::new(
                format!("{tool} {target}"),
                format!("{file}, target \"{target}\""),
            );
            let p = port_after(&text, &["--port", "PORT=", "PORT ?=", "http://localhost:"])
                .map(|p| (p, file.to_string()));
            out.push(found.port_from(p.or_else(|| readme_port(f))));
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![]
}

fn deno(f: &Folder) -> Vec<Found> {
    let Some(file) = f.first(&["deno.json", "deno.jsonc"]) else {
        return vec![];
    };
    let text = f.read(&file).unwrap_or_default();
    ["dev", "start", "serve"]
        .iter()
        .filter(|t| text.contains(&format!("\"{t}\"")))
        .map(|t| {
            let found = Found::new(format!("deno task {t}"), format!("{file}, task \"{t}\""));
            match readme_port(f) {
                Some(p) => found.port_from(Some(p)),
                None => found.default_port(8000, "Deno's default"),
            }
        })
        .collect()
}

fn go(f: &Folder) -> Vec<Found> {
    if !f.has("go.mod") {
        return vec![];
    }
    let code = f.read("main.go").unwrap_or_default();
    if ![
        "net/http",
        "gin-gonic",
        "labstack/echo",
        "gofiber",
        "go-chi",
    ]
    .iter()
    .any(|w| code.contains(w))
    {
        return vec![];
    }
    let found = Found::new("go run .", "go.mod");
    let found = if code.contains("Getenv(\"PORT\")") {
        found.moved_by_env("PORT")
    } else {
        found
    };
    let p = port_after(&code, &["\":", "Addr: \":"]).map(|p| (p, "main.go".to_string()));
    vec![found.port_from(p.or_else(|| readme_port(f)))]
}

fn rust(f: &Folder) -> Vec<Found> {
    let Some(text) = f.read("Cargo.toml") else {
        return vec![];
    };
    let web = [
        "axum",
        "actix-web",
        "rocket",
        "warp",
        "poem",
        "tide",
        "salvo",
    ];
    let Some(fw) = web.iter().find(|w| {
        text.lines().any(|l| {
            l.trim_start()
                .strip_prefix(**w)
                .is_some_and(|r| r.trim_start().starts_with('='))
        })
    }) else {
        return vec![];
    };
    let main = read(&f.dir.join("src").join("main.rs")).unwrap_or_default();
    let found = Found::new("cargo run", format!("Cargo.toml ({fw})"));
    let found = if main.contains("var(\"PORT\")") {
        found.moved_by_env("PORT")
    } else {
        found
    };
    let p = port_after(
        &main,
        &[
            "0.0.0.0:",
            "127.0.0.1:",
            "localhost:",
            "\"0.0.0.0\", ",
            "[127, 0, 0, 1], ",
            "[0, 0, 0, 0], ",
        ],
    )
    .map(|p| (p, "src/main.rs".to_string()))
    .or_else(|| readme_port(f));
    match p {
        Some(p) => vec![found.port_from(Some(p))],
        None if *fw == "rocket" => vec![found.default_port(8000, "Rocket's default")],
        None => vec![found],
    }
}

fn ruby(f: &Folder) -> Vec<Found> {
    if f.has("Gemfile") && f.dir.join("bin").join("rails").is_file() {
        let found = Found::new("ruby bin/rails server", "bin/rails (Rails)")
            .moved_by("ruby bin/rails server -p {port}");
        return vec![found.default_port(3000, "Rails' default")];
    }
    if f.has("config.ru") {
        let found = Found::new("bundle exec rackup", "config.ru (Rack)")
            .moved_by("bundle exec rackup -p {port}");
        return vec![found.default_port(9292, "Rack's default")];
    }
    vec![]
}

fn php(f: &Folder) -> Vec<Found> {
    if f.has("artisan") {
        let found = Found::new("php artisan serve", "artisan (Laravel)")
            .moved_by("php artisan serve --port={port}");
        return vec![found.default_port(8000, "Laravel's default")];
    }
    let (root, source) = if f.has("index.php") {
        ("", "index.php")
    } else if f.has("composer.json") && f.dir.join("public").join("index.php").is_file() {
        (" -t public", "public/index.php")
    } else {
        return vec![];
    };
    let found = Found::new(format!("php -S localhost:8000{root}"), source)
        .moved_by(format!("php -S localhost:{{port}}{root}"));
    vec![found.default_port(8000, "the command")]
}

fn dotnet(f: &Folder) -> Vec<Found> {
    let Some(proj) = f.ends_with(".csproj").or_else(|| f.ends_with(".fsproj")) else {
        return vec![];
    };
    if !f
        .read(&proj)
        .unwrap_or_default()
        .contains("Microsoft.NET.Sdk.Web")
    {
        return vec![];
    }
    let found =
        Found::new("dotnet run", proj).moved_by("dotnet run --urls http://localhost:{port}");
    // The http address in launchSettings.json, e.g. "applicationUrl": "https://localhost:7001;http://localhost:5001".
    let p = read(&f.dir.join("Properties").join("launchSettings.json"))
        .and_then(|t| port_after(&t, &["http://localhost:"]))
        .map(|p| (p, "launchSettings.json".to_string()));
    vec![found.port_from(p)]
}

fn java(f: &Folder) -> Vec<Found> {
    let unix = !cfg!(windows);
    let props = read(
        &f.dir
            .join("src")
            .join("main")
            .join("resources")
            .join("application.properties"),
    )
    .and_then(|t| port_after(&t, &["server.port="]));
    let port = |found: Found| match props {
        Some(p) => found
            .stated(p, "application.properties")
            .moved_by_env("SERVER_PORT"),
        None => found
            .default_port(8080, "Spring Boot's default")
            .moved_by_env("SERVER_PORT"),
    };
    if f.read("pom.xml").is_some_and(|t| t.contains("spring-boot")) {
        let mvn = if f.has("mvnw") {
            if unix {
                "./mvnw"
            } else {
                "mvnw"
            }
        } else {
            "mvn"
        };
        return vec![port(Found::new(
            format!("{mvn} spring-boot:run"),
            "pom.xml (Spring Boot)",
        ))];
    }
    for file in ["build.gradle", "build.gradle.kts"] {
        if f.read(file)
            .is_some_and(|t| t.contains("org.springframework.boot"))
        {
            let gradle = if f.has("gradlew") {
                if unix {
                    "./gradlew"
                } else {
                    "gradlew"
                }
            } else {
                "gradle"
            };
            return vec![port(Found::new(
                format!("{gradle} bootRun"),
                format!("{file} (Spring Boot)"),
            ))];
        }
    }
    vec![]
}

fn static_site(f: &Folder) -> Vec<Found> {
    // An index.html next to a package.json is a bundler's entry page, and one inside an app that was
    // already found is one of its assets. Otherwise it's a site that can be served as files.
    if !f.has("index.html") || f.has("package.json") || f.inside_app {
        return vec![];
    }
    // A browser extension's pages open from the extension, not from a server.
    if f.read("manifest.json")
        .is_some_and(|t| t.contains("\"manifest_version\""))
    {
        return vec![];
    }
    let py = python_for(f.dir);
    let found = Found::new(
        format!("{py} -m http.server 8080"),
        "index.html (static files)",
    )
    .moved_by(format!("{py} -m http.server {{port}}"));
    vec![found.default_port(8080, "the command")]
}

// ---------- icons ----------

/// Where apps usually keep their icon, best first.
const ICON_FILES: &[&str] = &[
    "public/favicon.svg",
    "public/favicon.png",
    "public/icon.svg",
    "public/icon.png",
    "public/logo.svg",
    "public/apple-touch-icon.png",
    "public/logo192.png",
    "public/favicon.ico",
    "app/icon.svg",
    "app/icon.png",
    "src/app/icon.svg",
    "src/app/icon.png",
    "app/favicon.ico",
    "src/app/favicon.ico",
    "static/favicon.svg",
    "static/favicon.png",
    "static/favicon.ico",
    "src/favicon.svg",
    "src/favicon.ico",
    "src/assets/logo.svg",
    "assets/icon.png",
    "assets/favicon.png",
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "icon.svg",
    "icon.png",
    "logo.svg",
    "logo.png",
    "src-tauri/icons/128x128.png",
];

/// The first icon file in the folder, as a data: URL, and its path there. Big files are skipped.
fn find_icon(dir: &Path) -> (String, String) {
    for &rel in ICON_FILES {
        let path = dir.join(rel);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > 300 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        let mime = match rel.rsplit('.').next() {
            Some("svg") => "image/svg+xml",
            Some("ico") => "image/x-icon",
            _ => "image/png",
        };
        return (
            format!("data:{mime};base64,{}", base64(&bytes)),
            rel.to_string(),
        );
    }
    (String::new(), String::new())
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lh-discover-{}", crate::store::new_id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn row(w: &Way) -> (&str, &str, &str, bool) {
        (
            w.command.as_str(),
            w.url.as_str(),
            w.url_from.as_str(),
            w.port_stated,
        )
    }

    #[test]
    fn finds_every_script_and_compose() {
        let dir = temp();
        write(
            &dir,
            "package.json",
            r#"{"name":"my-site","scripts":{"dev":"vite --port 3001","build":"vite build","preview":"vite preview"},"devDependencies":{"vite":"^6"}}"#,
        );
        write(
            &dir,
            "compose.yaml",
            "services:\n  web:\n    ports:\n      - \"8080:80\"\n",
        );
        let d = discover(&dir);
        assert_eq!(d.name, "my-site");
        let got: Vec<_> = d.ways.iter().map(row).collect();
        assert_eq!(
            got,
            vec![
                (
                    "npm run dev",
                    "http://localhost:3001",
                    "the port in the dev script",
                    true
                ),
                (
                    "npm run preview",
                    "http://localhost:4173",
                    "Vite's preview default",
                    false
                ),
                (
                    "docker compose up",
                    "http://localhost:8080",
                    "ports in compose.yaml",
                    true
                ),
            ]
        );
        assert_eq!(d.ways[0].port_command, "");
        assert_eq!(d.ways[1].port_command, "npm run preview -- --port {port}");
        assert!(d
            .checks
            .iter()
            .any(|c| c.label == "Docker Compose" && c.found));
        assert!(d.checks.iter().any(|c| c.label == "Python" && !c.found));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_the_port_from_vite_config_and_the_server_file() {
        let dir = temp();
        write(
            &dir,
            "web/package.json",
            r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"6"}}"#,
        );
        write(&dir, "web/pnpm-lock.yaml", "");
        write(
            &dir,
            "web/vite.config.ts",
            "export default { server: { port: 4000 } }",
        );
        write(
            &dir,
            "api/package.json",
            r#"{"scripts":{"start":"node server.js"}}"#,
        );
        write(
            &dir,
            "api/server.js",
            "app.listen(process.env.PORT || 8787)",
        );
        let d = discover(&dir);
        let got: Vec<_> = d
            .ways
            .iter()
            .map(|w| (w.rel.as_str(), w.url.as_str(), w.url_from.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("api", "http://localhost:8787", "server.js"),
                (
                    "web",
                    "http://localhost:4000",
                    "server.port in vite.config.ts"
                )
            ]
        );
        assert_eq!(d.ways[0].port_env, "PORT");
        assert_eq!(d.ways[1].port_command, "pnpm dev --port {port}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn looks_a_few_levels_down_and_skips_heavy_folders() {
        let dir = temp();
        write(
            &dir,
            "apps/site/package.json",
            r#"{"name":"site","scripts":{"dev":"next dev"},"dependencies":{"next":"15"}}"#,
        );
        write(&dir, "apps/site/public/favicon.svg", "<svg/>");
        write(
            &dir,
            "node_modules/x/package.json",
            r#"{"scripts":{"start":"node a.js"}}"#,
        );
        write(
            &dir,
            "a/b/c/d/package.json",
            r#"{"scripts":{"start":"node a.js"}}"#,
        );
        let d = discover(&dir);
        assert_eq!(d.ways.len(), 1);
        let w = &d.ways[0];
        assert_eq!(
            (w.command.as_str(), w.name.as_str(), w.rel.as_str()),
            ("npm run dev", "site", "apps/site")
        );
        assert_eq!(w.source, "apps/site/package.json, script \"dev\"");
        assert_eq!(
            row(w),
            (
                "npm run dev",
                "http://localhost:3000",
                "Next.js's default",
                false
            )
        );
        assert_eq!(
            (w.icon.as_str(), w.icon_from.as_str()),
            ("data:image/svg+xml;base64,PHN2Zy8+", "public/favicon.svg")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn python_frameworks_and_readme_ports() {
        let dir = temp();
        write(
            &dir,
            "main.py",
            "from fastapi import FastAPI\napp = FastAPI()\n",
        );
        write(&dir, "dash/app.py", "import streamlit as st\n");
        write(
            &dir,
            "dash/README.md",
            "Then open http://localhost:8600 in a browser.",
        );
        let d = discover(&dir);
        assert!(d.ways[0].command.ends_with("-m uvicorn main:app --reload"));
        assert_eq!(d.ways[0].url, "http://localhost:8000");
        assert!(d.ways[0].port_command.ends_with("--reload --port {port}"));
        assert!(d.ways[1].command.ends_with("-m streamlit run app.py"));
        assert_eq!(
            (d.ways[1].url.as_str(), d.ways[1].url_from.as_str()),
            ("http://localhost:8600", "the README")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leaves_out_desktop_builds_and_cli_tools() {
        let dir = temp();
        write(
            &dir,
            "package.json",
            r#"{"scripts":{"dev":"tauri dev","build":"tauri build"}}"#,
        );
        write(
            &dir,
            "src-tauri/Cargo.toml",
            "[package]\nname = \"x\"\n[dependencies]\ntauri = \"2\"\n",
        );
        write(&dir, "ui/index.html", "<html></html>");
        write(&dir, "tool/main.py", "print('hi')\n");
        let d = discover(&dir);
        assert!(d.ways.is_empty(), "{:?}", d.ways);

        // A plain site folder is served as files; a browser extension is not.
        let site = temp();
        write(&site, "index.html", "<html></html>");
        assert_eq!(discover(&site).ways[0].source, "index.html (static files)");
        write(&site, "manifest.json", r#"{"manifest_version": 3}"#);
        assert!(discover(&site).ways.is_empty());
        fs::remove_dir_all(&site).unwrap();

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_when_it_finds_nothing() {
        let dir = temp();
        write(&dir, "notes.txt", "hi");
        let d = discover(&dir);
        assert!(d.ways.is_empty());
        assert!(d.checks.len() >= 10 && d.checks.iter().all(|c| !c.found));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
