//! Turning what an app prints into lines the window can show: the basic colors and bold are kept
//! as spans, every other terminal code is dropped, and plain lines that report a problem are marked.

use serde::Serialize;

/// 1 to 6 are the terminal's red, green, yellow, blue, magenta and cyan, bright or not. Black and
/// white are left as 0, plain text, so they can be read on a light and on a dark background.
const GRAY: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    color: u8,
    bold: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Span {
    #[serde(rename = "t")]
    text: String,
    #[serde(rename = "c", skip_serializing_if = "is_default")]
    color: u8,
    #[serde(rename = "b", skip_serializing_if = "is_default")]
    bold: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warn,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Line {
    spans: Vec<Span>,
    /// Set on lines that look like a problem and have no color of their own.
    #[serde(skip_serializing_if = "is_default")]
    level: Option<Level>,
    /// Written by localhostel, not by the app.
    #[serde(skip_serializing_if = "is_default")]
    note: bool,
    /// Only on the divider between two runs: when the second one started, in ms since 1970.
    #[serde(skip_serializing_if = "is_default")]
    at: Option<u64>,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Line {
    /// Read one line of output. `style` is what the lines before it left switched on, and is
    /// updated for the next one, as in a terminal.
    pub fn parse(raw: &str, style: &mut Style) -> Line {
        let spans = parse_spans(raw, style);
        let colored = spans.iter().any(|s| s.color != 0 && s.color != GRAY);
        let mut line = Line {
            spans,
            ..Line::default()
        };
        if !colored {
            line.level = level_of(&line.text());
        }
        line
    }

    pub fn note(text: impl Into<String>) -> Line {
        Line {
            spans: vec![Span {
                text: text.into(),
                color: 0,
                bold: false,
            }],
            note: true,
            ..Line::default()
        }
    }

    pub fn error_note(text: impl Into<String>) -> Line {
        Line {
            level: Some(Level::Error),
            ..Line::note(text)
        }
    }

    pub fn divider(at: u64) -> Line {
        Line {
            at: Some(at),
            ..Line::default()
        }
    }

    pub fn is_error(&self) -> bool {
        self.level == Some(Level::Error)
    }

    #[cfg(test)]
    pub fn divided_at(&self) -> Option<u64> {
        self.at
    }

    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

fn parse_spans(raw: &str, style: &mut Style) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut rewrite = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    while let Some(p) = chars.next_if(|c| matches!(c, '\u{20}'..='\u{3f}')) {
                        params.push(p);
                    }
                    // Only a real final letter belongs to the code.
                    if chars.next_if(|c| matches!(c, '\u{40}'..='\u{7e}')) == Some('m') {
                        apply(&params, style);
                    }
                }
                // Window titles, links and the like: text up to a bell or ESC \.
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                // Picks a character set, like ESC ( B.
                Some('\u{20}'..='\u{2f}') => {
                    while chars
                        .next_if(|c| matches!(c, '\u{20}'..='\u{2f}'))
                        .is_some()
                    {}
                    chars.next();
                }
                _ => {}
            },
            // Progress bars go back to the start and write over the line: keep the last one.
            '\r' => rewrite = true,
            c if c.is_control() && c != '\t' => {}
            c => {
                if std::mem::take(&mut rewrite) {
                    spans.clear();
                }
                match spans.last_mut() {
                    Some(s) if s.color == style.color && s.bold == style.bold => s.text.push(c),
                    _ => spans.push(Span {
                        text: c.into(),
                        color: style.color,
                        bold: style.bold,
                    }),
                }
            }
        }
    }
    spans
}

/// The numbers in a color code, like the 1;31 of ESC[1;31m.
fn apply(params: &str, style: &mut Style) {
    // Not a color code, though it ends the same way: ESC[>4;2m sets up the keyboard.
    if params.starts_with(['<', '=', '>', '?']) {
        return;
    }
    let mut codes = params.split(';');
    while let Some(code) = codes.next() {
        // An empty one means 0. One with parts, like 38:5:1 or 4:3, is never a basic color.
        let n: u16 = match code {
            "" => 0,
            c if c.starts_with("38:") => 39,
            c => c.parse().unwrap_or(u16::MAX),
        };
        match n {
            0 => *style = Style::default(),
            1 => style.bold = true,
            22 => style.bold = false,
            30..=37 => style.color = basic(n - 30),
            39 => style.color = 0,
            90..=97 => style.color = basic(n - 90 + 8),
            // One of 256, or any color. Read past its numbers, which would mean something else.
            38 | 48 | 58 => {
                let color = match codes.next() {
                    Some("5") => codes.next().and_then(|c| c.parse().ok()).map(basic),
                    Some("2") => codes.nth(2).map(|_| 0),
                    _ => None,
                };
                if n == 38 {
                    style.color = color.unwrap_or(0);
                }
            }
            _ => {}
        }
    }
}

/// The terminal's color number, 0 to 15, as one of ours.
fn basic(n: u16) -> u8 {
    match n {
        1..=6 => n as u8,
        8 => GRAY,
        9..=14 => n as u8 - 8,
        _ => 0,
    }
}

/// Does the line say it's an error or a warning? Goes by the first word that does, and leaves out
/// file names (error.js), counts of none (0 errors) and the like.
fn level_of(text: &str) -> Option<Level> {
    let is_word = |c: char| c.is_alphanumeric();
    let mut before = "";
    let mut rest = text;
    while let Some(start) = rest.find(is_word) {
        let word_on = &rest[start..];
        let end = word_on.find(|c| !is_word(c)).unwrap_or(word_on.len());
        let (word, after) = word_on.split_at(end);
        if let Some(level) = level_word(word) {
            let left = text[..text.len() - word_on.len()].chars().next_back();
            let mut right = after.chars();
            let named = matches!(left, Some('/' | '\\' | '_' | '-'))
                || match right.next() {
                    Some('/' | '\\' | '_' | '-') => true,
                    Some('.') => right.next().is_some_and(is_word),
                    _ => false,
                };
            let none = ["0", "no", "zero", "without"]
                .iter()
                .any(|w| before.eq_ignore_ascii_case(w))
                || after
                    .trim_start_matches([':', '=', ' ', '"'])
                    .split(|c| !is_word(c))
                    .next()
                    == Some("0");
            if !named && !none {
                return Some(level);
            }
        }
        before = word;
        rest = after;
    }
    None
}

fn level_word(word: &str) -> Option<Level> {
    const ERRORS: [&str; 10] = [
        "error",
        "errors",
        "fatal",
        "panic",
        "panicked",
        "exception",
        "traceback",
        "failed",
        "failure",
        "uncaught",
    ];
    const WARNINGS: [&str; 3] = ["warn", "warning", "warnings"];
    let is = |list: &[&str]| list.iter().any(|w| word.eq_ignore_ascii_case(w));
    // "npm ERR!", and names like TypeError or DeprecationWarning.
    if is(&ERRORS) || word == "ERR" || word.ends_with("Error") || word.ends_with("Exception") {
        Some(Level::Error)
    } else if is(&WARNINGS) || word.ends_with("Warning") {
        Some(Level::Warn)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spans of one line as (text, color, bold).
    fn spans(raw: &str) -> Vec<(String, u8, bool)> {
        parse_spans(raw, &mut Style::default())
            .into_iter()
            .map(|s| (s.text, s.color, s.bold))
            .collect()
    }

    fn plain(raw: &str) -> String {
        Line::parse(raw, &mut Style::default()).text()
    }

    #[test]
    fn keeps_basic_colors_and_bold() {
        assert_eq!(
            spans("\u{1b}[32mready\u{1b}[39m in \u{1b}[1m300\u{1b}[22mms"),
            [
                ("ready".into(), 2, false),
                (" in ".into(), 0, false),
                ("300".into(), 0, true),
                ("ms".into(), 0, false),
            ]
        );
        // Together, bright, reset by an empty code, and gray.
        assert_eq!(
            spans("\u{1b}[1;91mbad\u{1b}[m \u{1b}[90mdim"),
            [
                ("bad".into(), 1, true),
                (" ".into(), 0, false),
                ("dim".into(), GRAY, false),
            ]
        );
        // Black and white would vanish on one of the backgrounds.
        assert_eq!(spans("\u{1b}[30ma\u{1b}[97mb"), [("ab".into(), 0, false)]);
    }

    #[test]
    fn reads_past_extended_colors() {
        // The 1 and 31 in these are parts of a color, not bold and red.
        assert_eq!(spans("\u{1b}[48;5;1mx"), [("x".into(), 0, false)]);
        assert_eq!(spans("\u{1b}[38;2;1;31;1mx"), [("x".into(), 0, false)]);
        assert_eq!(spans("\u{1b}[38;5;9;1mx"), [("x".into(), 1, true)]);
        assert_eq!(spans("\u{1b}[31;38:2::1:2:3mx"), [("x".into(), 0, false)]);
        assert_eq!(
            spans("\u{1b}[31m\u{1b}[4:3m\u{1b}[>1mx"),
            [("x".into(), 1, false)]
        );
    }

    #[test]
    fn drops_every_other_code() {
        assert_eq!(
            plain("\u{1b}[2K\u{1b}[1Ga\u{1b}[?25lb\u{1b}(Bc\u{1b}7d"),
            "abcd"
        );
        assert_eq!(plain("\u{1b}]0;title\u{7}text"), "text");
        assert_eq!(
            plain("\u{1b}]8;;http://x.test\u{1b}\\docs\u{1b}]8;;\u{1b}\\!"),
            "docs!"
        );
        assert_eq!(plain("a\u{8}\u{0}\tb"), "a\tb");
        // Cut off, or broken by something that isn't part of a code.
        assert_eq!(plain("a\u{1b}[3"), "a");
        assert_eq!(plain("a\u{1b}"), "a");
        assert_eq!(plain("\u{1b}[31é"), "é");
        // Markup is only text here; the window shows it as text too.
        assert_eq!(plain("<b>\u{1b}[31mhi</b>"), "<b>hi</b>");
    }

    #[test]
    fn a_progress_bar_keeps_its_last_state() {
        assert_eq!(plain("10%\r50%\r100%"), "100%");
        assert_eq!(plain("done\r"), "done");
    }

    #[test]
    fn colors_go_on_over_lines_until_reset() {
        let mut style = Style::default();
        Line::parse("\u{1b}[31mTypeError: x", &mut style);
        let second = Line::parse("    at main", &mut style);
        assert_eq!(second.spans[0].color, 1);
        Line::parse("\u{1b}[0m", &mut style);
        assert_eq!(style, Style::default());
    }

    #[test]
    fn marks_plain_errors_and_warnings() {
        let level = |s: &str| Line::parse(s, &mut Style::default()).level;
        for s in [
            "Error: listen EADDRINUSE",
            "[ERROR] no such table",
            "npm ERR! code 1",
            "TypeError: x is not a function",
            "System.NullReferenceException: gone",
            "level=error msg=boom",
            "Traceback (most recent call last):",
            "3 tests failed",
            "thread 'main' panicked at src/main.rs",
            "\u{1b}[90m12:00\u{1b}[39m ERROR gray clock",
        ] {
            assert_eq!(level(s), Some(Level::Error), "{s}");
        }
        for s in [
            "warning: unused variable",
            "npm warn deprecated",
            "[WARN] failed to load, trying again",
            "DeprecationWarning: old",
        ] {
            assert_eq!(level(s), Some(Level::Warn), "{s}");
        }
        for s in [
            "Compiled with 0 errors",
            "errors: 0, warnings: 0",
            "No errors found",
            "GET /error.js 200",
            "GET /api/error 200",
            "error.log rotated",
            "on-error is set",
            "terror and mirrors",
            "ready",
            "",
        ] {
            assert_eq!(level(s), None, "{s}");
        }
        // The app's own colors are enough.
        assert_eq!(level("\u{1b}[31merror\u{1b}[0m x"), None);
    }

    #[test]
    fn plain_lines_stay_small_on_the_way_to_the_window() {
        let json = serde_json::to_string(&Line::parse("hi", &mut Style::default())).unwrap();
        assert_eq!(json, r#"{"spans":[{"t":"hi"}]}"#);
    }
}
