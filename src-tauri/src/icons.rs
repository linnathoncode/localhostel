//! Finds a project's own icon. In order: what its pages declare (`<link rel="icon">`), a web
//! manifest, the usual filenames, then a short search. An app in a subfolder also gets its parent
//! project looked at. It only reads files inside the project, and nothing over the network.
//!
//! No icon is better than a wrong one, so the loose search only takes names that can hardly mean
//! anything else, and never looks in another project's folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::discover::{read, SKIP};

/// The picture as a data: URL, and the file it came from. Both empty when there's none.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub icon: String,
    pub icon_from: String,
}

const MAX_BYTES: u64 = 300 * 1024;
/// How many folders above the app's own may still be the same project.
const MAX_UP: usize = 3;
/// Limits for the search, the last resort.
const SEARCH_DEPTH: usize = 2;
const SEARCH_FOLDERS: usize = 200;
const SEARCH_TIME: Duration = Duration::from_millis(150);

/// Pages that may declare an icon.
const PAGES: [&str; 8] = [
    "index.html",
    "public/index.html",
    "src/index.html",
    "src/app.html",
    "app/index.html",
    "static/index.html",
    "templates/index.html",
    "templates/base.html",
];
const MANIFESTS: [&str; 3] = ["manifest.webmanifest", "site.webmanifest", "manifest.json"];

/// Where apps usually keep their icon, best first. Logos aren't here: they're only taken by the
/// search, which checks that they're square.
const ICON_FILES: [&str; 28] = [
    "public/favicon.svg",
    "public/favicon.png",
    "public/icon.svg",
    "public/icon.png",
    "public/apple-touch-icon.png",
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
    "src/favicon.png",
    "src/favicon.ico",
    "assets/favicon.svg",
    "assets/favicon.png",
    "assets/icon.png",
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "apple-touch-icon.png",
    "icon.svg",
    "icon.png",
    "src-tauri/icons/128x128.png",
];

/// Files that mark a folder as a project of its own.
const PROJECT_FILES: [&str; 6] = [
    ".git",
    "package.json",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "composer.json",
];
/// Folders that hold a project's own pictures. Only here can a plain "icon" or "logo" be trusted.
const PICTURE_FOLDERS: [&str; 11] = [
    "public", "static", "assets", "src", "app", "images", "img", "icons", "logo", "brand", "media",
];
/// Skipped by the search on top of `SKIP`: old, trial and sample work.
const SKIP_TOO: [&str; 8] = [
    "archive", "drafts", "mockups", "mocks", "sample", "samples", "demo", "demos",
];

/// Look for the icon of the app that `command` starts in `dir`.
pub fn find(dir: &Path, command: &str) -> Icon {
    look(dir, command).unwrap_or_default()
}

fn look(dir: &Path, command: &str) -> Option<Icon> {
    let deadline = Instant::now() + SEARCH_TIME;
    let folders = project_folders(dir);
    let project = Project {
        app: fs::canonicalize(dir).ok()?,
        root: fs::canonicalize(folders.last()?).ok()?,
    };
    for (i, base) in folders.iter().enumerate() {
        let served = if i == 0 {
            served_folders(base, command)
        } else {
            vec![]
        };
        // The first good picture wins. A tiny one is kept in case nothing better is declared.
        let mut small = None;
        let (declared, linked) = project.from_pages(base, &served);
        for found in [
            best(declared),
            best(project.from_manifests(base, &served, linked)),
            project.from_usual_files(base),
        ]
        .into_iter()
        .flatten()
        {
            if found.rank >= GOOD {
                return Some(found.icon);
            }
            small = small.or(Some(found));
        }
        let found = small.or_else(|| project.search(base, i == 0, deadline));
        if let Some(p) = found {
            return Some(p.icon);
        }
    }
    None
}

/// The app's folder, then the folders above it that belong to the same project: up to the one with
/// .git, or without one, as long as the folder above is itself a project.
fn project_folders(dir: &Path) -> Vec<PathBuf> {
    let mut folders = vec![dir.to_path_buf()];
    if dir.join(".git").exists() {
        return folders;
    }
    let above: Vec<&Path> = dir.ancestors().skip(1).take(MAX_UP).collect();
    let count = match above.iter().position(|p| p.join(".git").exists()) {
        Some(i) => i + 1,
        None => above.iter().take_while(|p| is_project(p)).count(),
    };
    folders.extend(above[..count].iter().map(|p| p.to_path_buf()));
    folders
}

fn is_project(dir: &Path) -> bool {
    PROJECT_FILES.iter().any(|f| dir.join(f).exists())
}

/// Folders inside `base` that the command names, like `site` in `http.server --directory site`.
fn served_folders(base: &Path, command: &str) -> Vec<PathBuf> {
    command
        .split_whitespace()
        .map(|w| w.rsplit('=').next().unwrap_or(w).trim_matches(['"', '\'']))
        .map(|w| w.trim_start_matches("./"))
        .filter(|w| !w.is_empty() && !w.starts_with(['.', '/', '\\', '-']))
        .filter(|w| !w.contains(':') && !w.contains(".."))
        .map(|w| base.join(w))
        .filter(|p| p.is_dir())
        .collect()
}

/// A picture that was found, and how well it will look: 0 is a last choice, `GOOD` and up is fine.
struct Picture {
    icon: Icon,
    rank: u8,
    square: bool,
}
const GOOD: u8 = 2;

fn best(pictures: Vec<Picture>) -> Option<Picture> {
    // max_by_key keeps the last of equals; the first one declared should win.
    pictures.into_iter().rev().max_by_key(|p| p.rank)
}

fn rank(mime: &str, size: Option<(u32, u32)>) -> u8 {
    match size {
        Some(s) if !is_square(s) => 1,
        _ if mime == "image/svg+xml" => 4,
        Some((w, h)) if w.min(h) < 48 => 1,
        Some((w, h)) if w.min(h) < 64 => 2,
        _ => 3,
    }
}

fn is_square((w, h): (u32, u32)) -> bool {
    w.min(h) * 4 >= w.max(h) * 3
}

/// Real paths, so nothing outside the project is read, through `..` or a link.
struct Project {
    app: PathBuf,
    root: PathBuf,
}

impl Project {
    fn picture(&self, path: &Path) -> Option<Picture> {
        let real = fs::canonicalize(path).ok()?;
        let meta = fs::metadata(&real).ok()?;
        if !real.starts_with(&self.root)
            || !meta.is_file()
            || meta.len() == 0
            || meta.len() > MAX_BYTES
        {
            return None;
        }
        let bytes = fs::read(&real).ok()?;
        let (mime, size) = sniff(&bytes)?;
        Some(Picture {
            icon: Icon {
                icon: format!("data:{mime};base64,{}", base64(&bytes)),
                icon_from: self.label(&real),
            },
            rank: rank(mime, size),
            square: size.is_some_and(is_square),
        })
    }

    /// The path to show: inside the app's folder, or starting from the project's name.
    fn label(&self, real: &Path) -> String {
        let path = match real.strip_prefix(&self.app) {
            Ok(rel) => rel,
            Err(_) => self
                .root
                .parent()
                .and_then(|p| real.strip_prefix(p).ok())
                .unwrap_or(real),
        };
        path.to_string_lossy().replace('\\', "/")
    }

    /// The icons that pages declare, and the web manifests they link to.
    fn from_pages(&self, base: &Path, served: &[PathBuf]) -> (Vec<Picture>, Vec<PathBuf>) {
        let mut pictures = Vec::new();
        let mut manifests = Vec::new();
        let pages = served
            .iter()
            .map(|s| s.join("index.html"))
            .chain(PAGES.iter().map(|p| base.join(p)));
        for page in pages {
            let Some(html) = self.text(&page) else {
                continue;
            };
            let folder = page.parent().unwrap_or(base);
            for link in tags(&without_comments(&html), "link") {
                let rel = attr(&link, "rel").to_ascii_lowercase();
                let href = attr(&link, "href").trim();
                let is = |names: &[&str]| rel.split_whitespace().any(|r| names.contains(&r));
                if is(&["manifest"]) {
                    manifests.extend(places(base, folder, served, href));
                }
                if !is(&["icon", "apple-touch-icon", "apple-touch-icon-precomposed"]) {
                    continue;
                }
                let found = if href.starts_with("data:") {
                    let from = fs::canonicalize(&page).map(|p| self.label(&p));
                    inline(href, from.unwrap_or_default())
                } else {
                    places(base, folder, served, href)
                        .iter()
                        .find_map(|p| self.picture(p))
                };
                if let Some(mut p) = found {
                    // The app is light, and an icon for dark mode is often white.
                    if attr(&link, "media").contains("dark") {
                        p.rank = 0;
                    }
                    pictures.push(p);
                }
            }
        }
        (pictures, manifests)
    }

    fn from_manifests(
        &self,
        base: &Path,
        served: &[PathBuf],
        mut files: Vec<PathBuf>,
    ) -> Vec<Picture> {
        for folder in ["", "public", "static", "src", "app"] {
            files.extend(MANIFESTS.iter().map(|m| base.join(folder).join(m)));
        }
        let mut pictures = Vec::new();
        for file in files {
            let Some(json) = self
                .text(&file)
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            else {
                continue;
            };
            let Some(icons) = json.get("icons").and_then(|i| i.as_array()) else {
                continue;
            };
            for icon in icons {
                let text = |key: &str| icon.get(key).and_then(|v| v.as_str()).unwrap_or("");
                let purpose = text("purpose");
                if purpose == "monochrome" {
                    continue;
                }
                let found = places(base, file.parent().unwrap_or(base), served, text("src"))
                    .iter()
                    .find_map(|p| self.picture(p));
                if let Some(mut p) = found {
                    // Drawn with wide margins, to be cut to a shape.
                    if purpose == "maskable" {
                        p.rank = p.rank.min(GOOD);
                    }
                    pictures.push(p);
                }
            }
        }
        pictures
    }

    fn from_usual_files(&self, base: &Path) -> Option<Picture> {
        let mut small = None;
        for file in ICON_FILES {
            let Some(p) = self.picture(&base.join(file)) else {
                continue;
            };
            if p.rank >= GOOD {
                return Some(p);
            }
            small = small.or(Some(p));
        }
        small
    }

    /// A few levels down, for favicon.*, and in picture folders icon.*, logo.* or any .ico. Above
    /// the app's own folder it only looks in picture folders, as the rest may be other apps.
    fn search(&self, base: &Path, own: bool, deadline: Instant) -> Option<Picture> {
        let mut queue = vec![(base.to_path_buf(), 0)];
        let mut found = Vec::new();
        let mut head = 0;
        while head < queue.len() && head < SEARCH_FOLDERS && Instant::now() < deadline {
            let (dir, depth) = queue[head].clone();
            head += 1;
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let folder = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let pictures_here = depth == 0 || PICTURE_FOLDERS.contains(&folder.as_str());
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let path = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    let holds_pictures = PICTURE_FOLDERS.contains(&name.as_str());
                    let skip = name.starts_with('.')
                        || SKIP_TOO.contains(&name.as_str())
                        || (SKIP.contains(&name.as_str()) && !holds_pictures);
                    if depth < SEARCH_DEPTH
                        && !skip
                        && (own || holds_pictures)
                        && !is_project(&path)
                    {
                        queue.push((path, depth + 1));
                    }
                    continue;
                }
                if let Some(kind) = name_kind(&name, pictures_here) {
                    found.push((kind, depth, path));
                }
            }
        }
        found.sort();
        let mut pictures: Vec<_> = found
            .iter()
            .filter_map(|(kind, depth, path)| Some((*kind, *depth, self.picture(path)?)))
            // A wide or unmeasured "logo" is more likely a wordmark or a banner.
            .filter(|(kind, _, p)| *kind == 0 || p.square)
            .collect();
        pictures.sort_by_key(|(kind, depth, p)| (*kind, *depth, std::cmp::Reverse(p.rank)));
        pictures.into_iter().next().map(|(_, _, p)| p)
    }

    /// A page or manifest, when it's inside the project.
    fn text(&self, path: &Path) -> Option<String> {
        let real = fs::canonicalize(path).ok()?;
        if !real.starts_with(&self.root) {
            return None;
        }
        read(&real)
    }
}

/// How surely a filename means the project's icon, 0 the surest.
fn name_kind(name: &str, pictures_here: bool) -> Option<u8> {
    let (stem, ext) = name.rsplit_once('.')?;
    if !["svg", "png", "ico"].contains(&ext) {
        return None;
    }
    if stem == "favicon" || stem.starts_with("favicon-") || stem == "apple-touch-icon" {
        return Some(0);
    }
    match stem {
        _ if !pictures_here => None,
        "icon" => Some(1),
        "logo" => Some(2),
        _ if ext == "ico" => Some(3),
        _ => None,
    }
}

/// The files a declared path may mean: next to the page, or in a folder served as the site's root.
fn places(base: &Path, folder: &Path, served: &[PathBuf], href: &str) -> Vec<PathBuf> {
    let href = href
        .trim_start_matches("%PUBLIC_URL%")
        .trim_start_matches("%sveltekit.assets%");
    let path = percent_decode(href.split(['?', '#']).next().unwrap_or(""));
    // Other sites, drives, network shares and template code.
    if path.starts_with("//") || path.contains([':', '\\', '{', '<', '\0']) {
        return vec![];
    }
    let path = path.trim_start_matches('/');
    if path.is_empty() {
        return vec![];
    }
    let mut roots = vec![folder.to_path_buf()];
    roots.extend(served.iter().cloned());
    roots.extend([base.join("public"), base.join("static"), base.to_path_buf()]);
    roots.iter().map(|r| r.join(path)).collect()
}

/// An icon written straight into the page. An empty one only stops the browser from asking.
fn inline(href: &str, from: String) -> Option<Picture> {
    let (head, body) = href.split_once(',')?;
    if !head.starts_with("data:image/") || body.is_empty() || href.len() as u64 > MAX_BYTES {
        return None;
    }
    let mime = head["data:".len()..].split(';').next().unwrap_or("");
    Some(Picture {
        icon: Icon {
            icon: href.to_string(),
            icon_from: from,
        },
        rank: rank(mime, None),
        square: false,
    })
}

/// What kind of picture the bytes are, whatever the file is called, and its size if that's known.
fn sniff(b: &[u8]) -> Option<(&'static str, Option<(u32, u32)>)> {
    let u16_at = |i: usize| b[i] as u32 | (b[i + 1] as u32) << 8;
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        let u32_at = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        return sized("image/png", u32_at(16), u32_at(20));
    }
    if b.starts_with(b"GIF8") && b.len() >= 10 {
        return sized("image/gif", u16_at(6), u16_at(8));
    }
    if b.starts_with(&[0, 0, 1, 0]) && b.len() >= 22 {
        // One entry per size; 0 stands for 256.
        let side = |v: u8| if v == 0 { 256 } else { v as u32 };
        let (w, h) = b[6..]
            .chunks_exact(16)
            .take(u16_at(4) as usize)
            .map(|e| (side(e[0]), side(e[1])))
            .max()?;
        return sized("image/x-icon", w, h);
    }
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("image/jpeg", None));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return Some(("image/webp", None));
    }
    let text = std::str::from_utf8(b).ok()?;
    let start = text.trim_start_matches('\u{feff}').trim_start();
    if !start.starts_with('<') || !tags(text, "html").is_empty() {
        return None;
    }
    let svg = tags(&without_comments(text), "svg").into_iter().next()?;
    Some(("image/svg+xml", svg_size(&svg)))
}

fn sized(mime: &'static str, w: u32, h: u32) -> Option<(&'static str, Option<(u32, u32)>)> {
    // Nothing real is this big, and it keeps the sums in `is_square` safe.
    (w > 0 && h > 0 && w < 65_536 && h < 65_536).then_some((mime, Some((w, h))))
}

/// Only the proportions matter for an svg, so it's scaled to thousandths of its longer side.
fn svg_size(attrs: &[(String, String)]) -> Option<(u32, u32)> {
    let view: Vec<f64> = attr(attrs, "viewbox")
        .split([' ', ',', '\n', '\t'])
        .filter_map(|n| n.parse().ok())
        .collect();
    let side = |name: &str| attr(attrs, name).trim_end_matches("px").parse::<f64>().ok();
    let (w, h) = match view[..] {
        [_, _, w, h] => (w, h),
        _ => (side("width")?, side("height")?),
    };
    let longest = w.max(h);
    (w > 0.0 && h > 0.0).then(|| ((w / longest * 1000.0) as u32, (h / longest * 1000.0) as u32))
}

// ---------- just enough HTML ----------

fn without_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find("-->") {
            Some(end) => &rest[i + end + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// The attributes of every `<name …>` tag, names in lower case. A quoted value may hold a `>`, as
/// inline svg icons do.
fn tags(html: &str, name: &str) -> Vec<Vec<(String, String)>> {
    let lower = html.to_ascii_lowercase();
    let b = lower.as_bytes();
    let open = format!("<{name}");
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(&open) {
        let mut i = at + i + open.len();
        at = i;
        if !b
            .get(i)
            .is_some_and(|c| c.is_ascii_whitespace() || b"/>".contains(c))
        {
            continue;
        }
        let until = |from: usize, stop: &dyn Fn(u8) -> bool| {
            (from..b.len()).find(|&k| stop(b[k])).unwrap_or(b.len())
        };
        let filled = |c: u8| !c.is_ascii_whitespace();
        let mut attrs = Vec::new();
        loop {
            i = until(i, &|c| filled(c) && c != b'/');
            if i >= b.len() || b[i] == b'>' {
                break;
            }
            let end = until(i + 1, &|c| !filled(c) || b"=>/".contains(&c));
            // A stray character that isn't ASCII could end mid-letter; `get` then gives nothing.
            let key = lower.get(i..end).unwrap_or("").to_string();
            i = until(end, &filled);
            let mut value = "";
            if b.get(i) == Some(&b'=') {
                i = until(i + 1, &filled);
                if let Some(&quote @ (b'"' | b'\'')) = b.get(i) {
                    let end = until(i + 1, &|c| c == quote);
                    value = &html[i + 1..end];
                    i = end + 1;
                } else {
                    let end = until(i, &|c| !filled(c) || c == b'>');
                    value = &html[i..end];
                    i = end;
                }
            }
            attrs.push((key, unescape(value)));
        }
        at = i.min(b.len());
        found.push(attrs);
    }
    found
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> &'a str {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn base64(bytes: &[u8]) -> String {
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

    const SVG: &str =
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path d=""/></svg>"#;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lh-icons-{}", crate::store::new_id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, data: impl AsRef<[u8]>) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    fn ico(side: u8) -> Vec<u8> {
        let mut b = vec![0, 0, 1, 0, 1, 0, side, side];
        b.resize(22, 0);
        b
    }

    fn from(dir: &Path) -> String {
        find(dir, "npm run dev").icon_from
    }

    #[test]
    fn reads_what_the_page_declares() {
        let dir = temp();
        write(&dir, "public/favicon.svg", SVG);
        write(&dir, "src/art/my icon.svg", SVG);
        write(&dir, "small.ico", ico(16));
        write(
            &dir,
            "index.html",
            "<!-- <link rel=icon href=public/favicon.svg> --><LINK rel='shortcut icon' href=small.ico>
             <link rel=\"icon\" type=\"image/svg+xml\" href=\"/src/art/my%20icon.svg?v=2\" />",
        );
        assert_eq!(from(&dir), "src/art/my icon.svg");
        // Declared by path from the site's root, which is the public folder.
        write(
            &dir,
            "index.html",
            "<link rel=icon href=%PUBLIC_URL%/favicon.svg>",
        );
        assert_eq!(from(&dir), "public/favicon.svg");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn takes_an_inline_icon_whole() {
        let dir = temp();
        let href = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'><text y='.9em'>\u{1f4c8}</text></svg>";
        write(
            &dir,
            "index.html",
            format!("<link rel=\"icon\" href=\"{href}\">"),
        );
        let found = find(&dir, "");
        assert_eq!(
            (found.icon.as_str(), found.icon_from.as_str()),
            (href, "index.html")
        );
        // The usual way to say "no icon".
        write(
            &dir,
            "index.html",
            "<link rel=icon href='data:image/x-icon,'><link rel=icon href='data:,'>",
        );
        assert_eq!(find(&dir, ""), Icon::default());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stays_inside_the_project() {
        let top = temp();
        write(&top, "secret.svg", SVG);
        let dir = top.join("app");
        for href in [
            "../secret.svg",
            "/../secret.svg",
            "%2e%2e/secret.svg",
            "https://example.com/icon.svg",
            "//example.com/icon.svg",
            "file:///c:/secret.svg",
            "\\\\server\\share\\icon.svg",
            "{{ icon }}",
        ] {
            write(
                &dir,
                "index.html",
                format!("<link rel=icon href=\"{href}\">"),
            );
            assert_eq!(find(&dir, ""), Icon::default(), "{href}");
        }
        fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn reads_a_web_manifest() {
        let dir = temp();
        write(
            &dir,
            "public/site.webmanifest",
            r#"{"icons":[
            {"src":"/a-48.png"},{"src":"mask.png","purpose":"maskable"},{"src":"/a-192.png"}]}"#,
        );
        write(&dir, "public/a-48.png", png(48, 48));
        write(&dir, "public/mask.png", png(512, 512));
        write(&dir, "public/a-192.png", png(192, 192));
        assert_eq!(from(&dir), "public/a-192.png");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prefers_a_sharp_icon_to_a_tiny_one() {
        let dir = temp();
        write(&dir, "index.html", "<link rel=icon href=/favicon.ico>");
        write(&dir, "public/favicon.ico", ico(16));
        // A loose logo doesn't beat the icon the page declares, however small that is.
        write(&dir, "assets/logo.svg", SVG);
        assert_eq!(from(&dir), "public/favicon.ico");
        write(&dir, "public/apple-touch-icon.png", png(180, 180));
        assert_eq!(from(&dir), "public/apple-touch-icon.png");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn searches_carefully() {
        let dir = temp();
        // A wordmark, other projects, dependencies, one of many products, and not really a picture.
        write(&dir, "assets/logo.png", png(800, 200));
        write(&dir, "packages/other/package.json", "{}");
        write(&dir, "packages/other/favicon.svg", SVG);
        write(&dir, "node_modules/x/favicon.svg", SVG);
        write(&dir, "drafts/favicon.svg", SVG);
        write(&dir, "assets/product/icon.svg", SVG);
        write(
            &dir,
            "assets/icon.svg",
            "version https://git-lfs.github.com/spec/v1",
        );
        assert_eq!(from(&dir), "");
        write(&dir, "src/assets/logo.svg", SVG);
        assert_eq!(from(&dir), "src/assets/logo.svg");
        write(&dir, "web/img/favicon-32x32.png", png(32, 32));
        assert_eq!(from(&dir), "web/img/favicon-32x32.png");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn looks_in_the_parent_project_and_no_higher() {
        let top = temp();
        write(&top, "favicon.svg", SVG);
        let app = top.join("shop/apps/web");
        write(&app, "package.json", "{}");
        // Nothing says that apps/ or anything above it is part of a project.
        assert_eq!(from(&app), "");
        fs::create_dir_all(top.join("shop/.git")).unwrap();
        assert_eq!(from(&app), "");
        write(&top, "shop/apps/admin/favicon.svg", SVG);
        assert_eq!(from(&app), "");
        write(&top, "shop/assets/logo.svg", SVG);
        assert_eq!(from(&app), "shop/assets/logo.svg");
        write(&app, "public/icon.png", png(64, 64));
        assert_eq!(from(&app), "public/icon.png");
        fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn looks_in_the_folder_the_command_serves() {
        let dir = temp();
        write(&dir, "site/index.html", "<link rel=icon href=/art/me.svg>");
        write(&dir, "site/art/me.svg", SVG);
        assert_eq!(from(&dir), "");
        for command in [
            "python -m http.server --directory site",
            "npx serve \"./site\"",
            "x --root=site",
        ] {
            assert_eq!(
                find(&dir, command).icon_from,
                "site/art/me.svg",
                "{command}"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn survives_odd_html() {
        for html in [
            "<link",
            "<link rel",
            "<link rel=",
            "<link rel=\"icon",
            "<link é=ü rel=icon>",
            "<link = '>",
            "<linkx>",
            "<!-- <link>",
        ] {
            let _ = tags(&without_comments(html), "link");
        }
    }

    /// Not a real test: prints what is found in the folders listed in LH_ICON_DIRS (split by `;`),
    /// for checking against real projects. `cargo test look_at_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn look_at_real_projects() {
        for dir in std::env::var("LH_ICON_DIRS").unwrap_or_default().split(';') {
            let started = Instant::now();
            let found = find(Path::new(dir), "");
            println!("{dir}: {:?} in {:?}", found.icon_from, started.elapsed());
        }
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
