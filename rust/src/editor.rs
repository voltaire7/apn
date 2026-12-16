// The REPL's line editor on a terminal (src/repl.ts ReplEditor, replTTY;
// docs/repl.md): raw mode, highlighting as typed, history kept in
// ~/.apn_history, completion, fish's keys and word motions, bracketed
// paste, and Ctrl+C stopping an evaluation.

use crate::engine::{Engine, INTERRUPTED};
use crate::highlight;
use crate::word_motion::{forward_word_end, move_word, Style};
use std::io::{Read, Write};
use std::sync::atomic::Ordering;

const SHIFT: u32 = 1;
const ALT: u32 = 2;
const CTRL: u32 = 4;
const SUPER: u32 = 8;
const META: u32 = 32;
const HISTORY_CAP: usize = 500;

#[derive(PartialEq, Clone, Copy)]
enum Action {
    Continue,
    Submit,
    Quit,
}

// A key from the bytes after ESC [ (or ESC O): legacy and modified cursor
// keys, editing keys, the Kitty protocol and xterm's modifyOtherKeys. None
// for a key release.
fn decode_key(rest: &str) -> Option<(String, u32)> {
    let modifiers = |n: Option<&str>| (n.and_then(|n| n.parse::<u32>().ok()).unwrap_or(1).saturating_sub(1)) & !(64 | 128);
    let name_of = |code: &str| -> Option<&'static str> {
        Some(match code {
            "A" => "up",
            "B" => "down",
            "C" => "right",
            "D" => "left",
            "H" | "1~" | "7~" => "home",
            "F" | "4~" | "8~" => "end",
            "3~" => "delete",
            "200~" => "paste",
            "13" => "enter",
            "9" => "tab",
            "127" | "8" => "backspace",
            "27" => "escape",
            _ => return None,
        })
    };
    let char_name = |n: &str| -> String {
        n.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_lowercase().to_string()).unwrap_or_default()
    };
    // (Kitty: code[:alternates][;modifiers[:event]]u.)
    if let Some(body) = rest.strip_suffix('u') {
        let (code, more) = body.split_once(';').map(|(c, m)| (c, Some(m))).unwrap_or((body, None));
        let code = code.split(':').next().unwrap_or("");
        if code.chars().all(|c| c.is_ascii_digit()) && !code.is_empty() {
            let (mods, event) = match more {
                Some(m) => m.split_once(':').map(|(a, b)| (Some(a), Some(b))).unwrap_or((Some(m), None)),
                None => (None, None),
            };
            if event == Some("3") {
                return None;
            }
            let name = name_of(code).map(str::to_string).unwrap_or_else(|| char_name(code));
            return Some((name, modifiers(mods)));
        }
    }
    // (xterm modifyOtherKeys: 27;modifiers;code~.)
    if let Some(body) = rest.strip_prefix("27;").and_then(|b| b.strip_suffix('~')) {
        if let Some((m, code)) = body.split_once(';') {
            let name = name_of(code).map(str::to_string).unwrap_or_else(|| char_name(code));
            return Some((name, modifiers(Some(m))));
        }
    }
    // (Cursor keys: [1][;modifiers]X.)
    if let Some(last) = rest.chars().last().filter(|c| "ABCDHF".contains(*c)) {
        let body = &rest[..rest.len() - 1];
        let body = body.strip_prefix('1').unwrap_or(body);
        let mods = body.strip_prefix(';');
        if body.is_empty() || mods.is_some_and(|m| m.chars().all(|c| c.is_ascii_digit())) {
            return Some((name_of(&last.to_string()).unwrap_or("unknown").to_string(), modifiers(mods)));
        }
    }
    // (Editing keys: n[;modifiers]~.)
    if let Some(body) = rest.strip_suffix('~') {
        let (n, mods) = body.split_once(';').map(|(a, b)| (a, Some(b))).unwrap_or((body, None));
        return Some((name_of(&format!("{n}~")).unwrap_or("unknown").to_string(), modifiers(mods)));
    }
    Some(("unknown".into(), 0))
}

// Whether text before the cursor is inside brackets (opened on an earlier
// line, with multiline_only), strings and comments aside.
fn inside_brackets(src: &str, multiline_only: bool) -> bool {
    let mut stack: Vec<(char, usize)> = vec![];
    let (mut line, mut quote, mut comment, mut escaped) = (0, None, false, false);
    for ch in src.chars() {
        if ch == '\n' {
            line += 1;
        }
        if comment {
            if ch == '\n' {
                comment = false;
            }
            continue;
        }
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '#' => comment = true,
            '"' | '\'' => quote = Some(ch),
            '(' | '[' | '{' => stack.push((ch, line)),
            ')' | ']' | '}' => {
                let opening = match ch {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.last().is_some_and(|(b, _)| *b == opening) {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    if multiline_only {
        stack.iter().any(|(_, l)| *l < line)
    } else {
        !stack.is_empty()
    }
}
// The end of the last token before the cursor, comments aside; empty inside
// an unterminated string.
fn last_significant(src: &str) -> String {
    let (mut quote, mut comment, mut escaped) = (None, false, false);
    let (mut token, mut last) = (String::new(), String::new());
    for ch in src.chars() {
        if comment {
            if ch == '\n' {
                comment = false;
            }
            continue;
        }
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            token.push(ch);
            continue;
        }
        if ch.is_whitespace() || ch == '#' {
            if !token.is_empty() {
                last = std::mem::take(&mut token);
            }
            if ch == '#' {
                comment = true;
            }
            continue;
        }
        token.push(ch);
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        }
    }
    if quote.is_some() {
        return String::new();
    }
    let t = if token.is_empty() { last } else { token };
    let chars: Vec<char> = t.chars().collect();
    chars[chars.len().saturating_sub(2)..].iter().collect()
}
fn after_opening_bracket(src: &str) -> bool {
    last_significant(src).chars().last().is_some_and(|c| "([{".contains(c))
}
// A line ending in a binding's = (or <-, ->) still awaits its body.
fn awaits_body(src: &str) -> bool {
    let end = last_significant(src);
    end.ends_with("<-") || end.ends_with("->") || end.ends_with('=') && !(end.len() == 2 && "=<>!".contains(end.chars().next().unwrap()))
}

fn width() -> usize {
    #[repr(C)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }
    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x40087468;
    #[cfg(not(target_os = "macos"))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    let mut size = WinSize { rows: 0, cols: 0, x: 0, y: 0 };
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) } == 0;
    if ok && size.cols > 0 {
        size.cols as usize
    } else {
        80
    }
}

fn stty(args: &[&str]) -> String {
    std::process::Command::new("stty").args(args).stdin(std::process::Stdio::inherit()).stderr(std::process::Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

// Ctrl+C while an evaluation runs: the engine stops at its next step.
extern "C" fn on_interrupt(_: i32) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}
fn catch_interrupt(on: bool) {
    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    const SIGINT: i32 = 2;
    unsafe {
        signal(SIGINT, if on { on_interrupt as extern "C" fn(i32) as usize } else { 0 });
    }
}

fn history_file() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".apn_history"))
}
fn load_history() -> Vec<String> {
    let Some(f) = history_file() else { return vec![] };
    let text = std::fs::read_to_string(f).unwrap_or_default();
    let mut out: Vec<String> = text.lines().filter_map(|l| crate::json::parse(l).ok()).filter_map(|j| j.str().map(str::to_string)).collect();
    if out.len() > HISTORY_CAP {
        out.drain(..out.len() - HISTORY_CAP);
    }
    out
}
fn append_history(entry: &str) -> bool {
    let Some(f) = history_file() else { return true };
    std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut file| writeln!(file, "{}", crate::json::quote(entry))).is_ok()
}

const CYAN: &str = "\x1b[38;2;153;209;219m";

struct Editor {
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    history: Vec<String>,
    at: Option<usize>,
    draft: String,
    tab_prefix: String,
    esc: String,
    vis_row: usize,
    goal: Option<usize>,
    killed: String,
    killing: bool,
    pending_keys: Vec<char>,
    paste_pending: bool,
    names: Vec<String>,
}

impl Editor {
    fn src(&self) -> String {
        self.lines.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("\n")
    }
    fn emit(&self, s: &str) {
        let mut out = std::io::stdout();
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    }
    // A line of output below the input (raw mode: CRLF made here).
    fn print(&self, s: &str) {
        self.emit(&(s.replace('\n', "\r\n") + "\r\n"));
    }
    fn rows_of(&self, i: usize, w: usize) -> usize {
        ((4 + self.lines[i].len()).div_ceil(w)).max(1)
    }
    // The whole chunk repainted from its home row.
    fn render(&mut self, finish: bool) {
        let w = width();
        let mut out = String::new();
        if self.vis_row > 0 {
            out.push_str(&format!("\x1b[{}A", self.vis_row));
        }
        out.push_str("\r\x1b[J");
        let mut total = 0;
        let mut ternaries = vec![0];
        for i in 0..self.lines.len() {
            let prompt = if i == 0 { format!("\x1b[1m{CYAN}>>> \x1b[0m") } else { format!("{CYAN}... \x1b[0m") };
            let text: String = self.lines[i].iter().collect();
            out.push_str(&prompt);
            out.push_str(&highlight::line(&text, &mut ternaries));
            out.push_str("\r\n");
            total += self.rows_of(i, w);
        }
        if finish {
            self.emit(&out);
            self.vis_row = total;
            return;
        }
        let mut cur = 0;
        for i in 0..self.row {
            cur += self.rows_of(i, w);
        }
        let x = 4 + self.col;
        cur += x / w;
        if total > cur {
            out.push_str(&format!("\x1b[{}A", total - cur));
        }
        out.push('\r');
        if x % w > 0 {
            out.push_str(&format!("\x1b[{}C", x % w));
        }
        self.emit(&out);
        self.vis_row = cur;
    }
    fn prefix(&self) -> String {
        let mut parts: Vec<String> = self.lines[..self.row].iter().map(|l| l.iter().collect()).collect();
        parts.push(self.lines[self.row][..self.col].iter().collect());
        parts.join("\n")
    }
    fn insert_text(&mut self, t: &str) {
        for ch in t.chars() {
            if ch == '\n' {
                self.split_line();
                continue;
            }
            let line = &self.lines[self.row];
            // (Dedent assist: ), } or ] on an indent-only line drops a level.)
            if matches!(ch, '}' | ']' | ')') && self.col == line.len() && line.len() >= 4 && line.iter().all(|c| c.is_whitespace()) {
                self.lines[self.row].drain(..4);
                self.col -= 4;
            }
            self.lines[self.row].insert(self.col, ch);
            self.col += 1;
        }
    }
    // A paste keeps its layout: no typing assists.
    fn insert_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut parts: Vec<Vec<char>> = text.split('\n').map(|p| p.chars().collect()).collect();
        let before: Vec<char> = self.lines[self.row][..self.col].to_vec();
        let after: Vec<char> = self.lines[self.row][self.col..].to_vec();
        let last = parts.len() - 1;
        let end_col = if last == 0 { before.len() } else { 0 } + parts[last].len();
        parts[0].splice(0..0, before);
        parts[last].extend(after);
        let row = self.row;
        self.lines.splice(row..=row, parts);
        self.row += last;
        self.col = end_col;
    }
    // The line broken at the cursor, indented as the 4-space layout wants.
    fn split_line(&mut self) {
        let line = self.lines[self.row].clone();
        let indent: Vec<char> = line.iter().take_while(|c| **c == ' ').cloned().collect();
        let prefix = self.prefix();
        let head: String = line[..self.col].iter().collect();
        let deeper = !head.trim().is_empty() && (after_opening_bracket(&prefix) || awaits_body(&prefix));
        let mut next = indent.clone();
        if deeper {
            next.extend("    ".chars());
        }
        let col = next.len();
        next.extend(&line[self.col..]);
        self.lines[self.row].truncate(self.col);
        self.lines.insert(self.row + 1, next);
        self.row += 1;
        self.col = col;
    }
    fn backspace(&mut self) {
        // (A blank continuation line is auto-indent: the break is undone.)
        if self.row > 0 && self.lines[self.row].iter().all(|c| c.is_whitespace()) {
            self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].len();
            return;
        }
        if self.col > 0 {
            let line = &self.lines[self.row];
            // (Undoing the dedent assist.)
            if self.row > 0 && self.col == 1 && line.len() == 1 && "]})".contains(line[0]) {
                self.lines[self.row] = "    ".chars().collect();
                self.col = 4;
                return;
            }
            // (A full indent level behind the cursor goes at once.)
            let n = if self.col % 4 == 0 && self.col >= 4 && line[self.col - 4..self.col].iter().all(|c| *c == ' ') { 4 } else { 1 };
            self.lines[self.row].drain(self.col - n..self.col);
            self.col -= n;
            return;
        }
        if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].len();
            self.lines[self.row].extend(line);
        }
    }
    fn delete_forward(&mut self) {
        if self.col < self.lines[self.row].len() {
            self.lines[self.row].remove(self.col);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].extend(next);
        }
    }
    fn offset(&self) -> usize {
        self.lines[..self.row].iter().map(|l| l.len() + 1).sum::<usize>() + self.col
    }
    fn place(&mut self, offset: usize) {
        let all: Vec<char> = self.src().chars().collect();
        let before: String = all[..offset.min(all.len())].iter().collect();
        let parts: Vec<&str> = before.split('\n').collect();
        self.row = parts.len() - 1;
        self.col = parts[self.row].chars().count();
    }
    fn set_text(&mut self, text: &str) {
        self.lines = text.split('\n').map(|l| l.chars().collect()).collect();
    }
    // Kills join while consecutive, in the text's order; Ctrl+Y yanks them.
    fn kill(&mut self, to: usize) {
        let from = self.offset();
        let all: Vec<char> = self.src().chars().collect();
        let (a, b) = if from < to { (from, to) } else { (to, from) };
        if a == b {
            return;
        }
        let text: String = all[a..b].iter().collect();
        self.killed = if !self.killing { text } else if to < from { text + &self.killed } else { self.killed.clone() + &text };
        self.killing = true;
        let rest: String = all[..a].iter().chain(&all[b..]).collect();
        self.set_text(&rest);
        self.place(a);
    }
    fn yank(&mut self) {
        let at = self.offset();
        let all: Vec<char> = self.src().chars().collect();
        let text: String = all[..at].iter().collect::<String>() + &self.killed + &all[at..].iter().collect::<String>();
        let n = self.killed.chars().count();
        self.set_text(&text);
        self.place(at + n);
    }
    fn back_word(&self, style: Style) -> usize {
        move_word(&self.src().chars().collect::<Vec<_>>(), self.offset(), false, style, false)
    }
    fn forward_word(&self, style: Style) -> usize {
        forward_word_end(&self.src().chars().collect::<Vec<_>>(), self.offset(), style)
    }
    // Trailing blank lines never reach the parser.
    fn trimmed(&self) -> String {
        let mut lines: Vec<String> = self.lines.iter().map(|l| l.iter().collect()).collect();
        while lines.len() > 1 && lines.last().is_some_and(|l: &String| l.trim().is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
    fn enter(&mut self, shift: bool) -> Action {
        let prefix = self.prefix();
        let continues = after_opening_bracket(&prefix) || awaits_body(&prefix) || inside_brackets(&prefix, true);
        if continues == shift {
            return Action::Submit;
        }
        self.split_line();
        Action::Continue
    }
    // Up and Down keep the column, as in Vim; from the first or last line
    // they walk history, the entries read as one text.
    fn vertical(&mut self, row: usize) -> Action {
        let goal = *self.goal.get_or_insert(self.col);
        self.row = row;
        self.col = goal.min(self.lines[row].len());
        Action::Continue
    }
    fn up(&mut self) -> Action {
        if self.row > 0 {
            return self.vertical(self.row - 1);
        }
        if self.history.is_empty() {
            return Action::Continue;
        }
        match self.at {
            None => {
                self.draft = self.src();
                self.at = Some(self.history.len() - 1);
            }
            Some(i) if i > 0 => self.at = Some(i - 1),
            _ => return Action::Continue,
        }
        let entry = self.history[self.at.unwrap()].clone();
        self.set_text(&entry);
        self.goal = Some(usize::MAX);
        self.vertical(self.lines.len() - 1)
    }
    fn down(&mut self) -> Action {
        if self.row + 1 < self.lines.len() {
            return self.vertical(self.row + 1);
        }
        let Some(i) = self.at else { return Action::Continue };
        self.at = if i + 1 >= self.history.len() { None } else { Some(i + 1) };
        let text = match self.at {
            None => self.draft.clone(),
            Some(i) => self.history[i].clone(),
        };
        self.set_text(&text);
        self.goal = Some(usize::MAX);
        self.vertical(0)
    }
    // Tab: completes the word before the cursor; with none, 4 spaces.
    fn tab(&mut self) -> Action {
        let before: String = self.lines[self.row][..self.col].iter().collect();
        if before.starts_with(':') && before[1..].chars().all(|c| c.is_ascii_lowercase()) {
            let commands: Vec<&str> = [":help", ":h", ":quit", ":q"].into_iter().filter(|c| c.starts_with(&before) && *c != before).collect();
            if commands.len() == 1 {
                self.insert_text(&commands[0][before.len()..]);
            } else if commands.len() > 1 {
                self.list(&commands.iter().map(|c| c.to_string()).collect::<Vec<_>>());
            }
            return Action::Continue;
        }
        let word: String = before.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        if word.is_empty() {
            self.insert_text("    ");
            self.tab_prefix.clear();
            return Action::Continue;
        }
        let candidates: Vec<String> = self.names.iter().filter(|c| c.starts_with(&word) && **c != word).cloned().collect();
        match candidates.len() {
            0 => self.tab_prefix.clear(),
            1 => {
                self.insert_text(&candidates[0][word.len()..]);
                self.tab_prefix.clear();
            }
            _ => {
                let mut common = candidates[0].clone();
                for c in &candidates {
                    while !c.starts_with(&common) {
                        common.pop();
                    }
                }
                if common.len() > word.len() {
                    self.insert_text(&common[word.len()..]);
                    self.tab_prefix = common;
                } else if self.tab_prefix == word {
                    self.list(&candidates);
                } else {
                    self.tab_prefix = word;
                }
            }
        }
        Action::Continue
    }
    fn list(&mut self, items: &[String]) {
        self.emit(&format!("\r\n{}\r\n", items.join("  ")));
        self.vis_row = 0;
        self.render(false);
    }
    // One input character; escape sequences gather in esc.
    fn feed(&mut self, ch: char) -> Action {
        if !self.esc.is_empty() {
            self.esc.push(ch);
            let e: Vec<char> = self.esc.chars().collect();
            // (ESC then a key: that key with Alt, as legacy terminals send it.)
            if e.len() == 2 && e[1] != '[' && e[1] != 'O' {
                self.esc.clear();
                let name = if ch == '\x7f' || ch == '\x08' { "backspace".to_string() } else { ch.to_string() };
                return self.key(&name, ALT);
            }
            let last = *e.last().unwrap();
            let done = e[1] == 'O' && e.len() >= 3 || e[1] == '[' && e.len() >= 3 && (last == '~' || last.is_ascii_alphabetic());
            if !done {
                return Action::Continue;
            }
            let rest: String = if e[1] == 'O' { e[2].to_string() } else { e[2..].iter().collect() };
            self.esc.clear();
            return match decode_key(&rest) {
                Some((name, mods)) => self.key(&name, mods),
                None => Action::Continue,
            };
        }
        match ch {
            '\x1b' => {
                self.esc.push(ch);
                Action::Continue
            }
            '\r' | '\n' => self.key("enter", 0),
            '\t' => self.key("tab", 0),
            '\x7f' => self.key("backspace", 0),
            c if (c as u32) < 32 => self.key(&char::from_u32(c as u32 + 96).unwrap_or('?').to_string(), CTRL),
            c => {
                self.killing = false;
                self.goal = None;
                self.insert_text(&c.to_string());
                Action::Continue
            }
        }
    }
    // A key with its modifiers, bound as fish binds it.
    fn key(&mut self, name: &str, modifiers: u32) -> Action {
        let alt = modifiers & (ALT | SUPER | META) != 0;
        let ctrl = modifiers & CTRL != 0;
        let shift = modifiers & SHIFT != 0;
        let was_killing = self.killing;
        self.killing = false;
        if name != "up" && name != "down" {
            self.goal = None;
        }
        if ctrl && !alt {
            match name {
                "c" => {
                    // (Only an empty buffer quits: an indent may be invisible.)
                    if self.lines.len() == 1 && self.lines[0].is_empty() {
                        return Action::Quit;
                    }
                    self.lines = vec![vec![]];
                    self.row = 0;
                    self.col = 0;
                    self.at = None;
                    return Action::Continue;
                }
                "d" => {
                    if self.src().is_empty() {
                        return Action::Quit;
                    }
                    self.delete_forward();
                    return Action::Continue;
                }
                "l" => {
                    self.emit("\x1b[2J\x1b[H");
                    self.vis_row = 0;
                    return Action::Continue;
                }
                "a" => {
                    self.col = 0;
                    return Action::Continue;
                }
                "e" => {
                    self.col = self.lines[self.row].len();
                    return Action::Continue;
                }
                "b" => {
                    self.col = self.col.saturating_sub(1);
                    return Action::Continue;
                }
                "f" => {
                    self.col = (self.col + 1).min(self.lines[self.row].len());
                    return Action::Continue;
                }
                "y" => {
                    self.yank();
                    return Action::Continue;
                }
                "j" | "m" => return self.enter(false),
                "i" => return self.tab(),
                "h" => {
                    self.backspace();
                    return Action::Continue;
                }
                _ => {}
            }
        }
        // (Kills: fish's ctrl-u, ctrl-k, ctrl-w, alt-backspace, alt-d.)
        self.killing = was_killing;
        if ctrl && !alt && name == "u" {
            let to = self.offset().saturating_sub(if self.col > 0 { self.col } else { 1 });
            self.kill(to);
            return Action::Continue;
        }
        if ctrl && !alt && name == "k" {
            let rest = self.lines[self.row].len() - self.col;
            let more = if rest > 0 { rest } else if self.row + 1 < self.lines.len() { 1 } else { 0 };
            self.kill(self.offset() + more);
            return Action::Continue;
        }
        if ctrl && !alt && name == "w" {
            self.kill(self.back_word(Style::PathComponents));
            return Action::Continue;
        }
        if alt && (name == "backspace" || ctrl && name == "h") {
            self.kill(self.back_word(Style::Punctuation));
            return Action::Continue;
        }
        if ctrl && name == "backspace" {
            self.kill(self.back_word(Style::Whitespace));
            return Action::Continue;
        }
        if alt && (name == "d" || name == "delete") {
            self.kill(self.forward_word(Style::Punctuation));
            return Action::Continue;
        }
        if ctrl && name == "delete" {
            self.kill(self.forward_word(Style::Whitespace));
            return Action::Continue;
        }
        self.killing = false;
        match name {
            "enter" => return self.enter(shift),
            "tab" => return self.tab(),
            "backspace" => {
                self.backspace();
                return Action::Continue;
            }
            "delete" => {
                self.delete_forward();
                return Action::Continue;
            }
            "up" => return self.up(),
            "down" => return self.down(),
            "home" => {
                self.col = 0;
                return Action::Continue;
            }
            "end" => {
                self.col = self.lines[self.row].len();
                return Action::Continue;
            }
            "paste" => {
                self.paste_pending = true;
                return Action::Continue;
            }
            _ => {}
        }
        // (Option by word, Shift or Ctrl by whitespace-separated word.)
        let style = if alt { Some(Style::Punctuation) } else if shift || ctrl { Some(Style::Whitespace) } else { None };
        if name == "left" || alt && name == "b" {
            match style {
                Some(s) => {
                    let to = self.back_word(s);
                    self.place(to);
                }
                None => self.col = self.col.saturating_sub(1),
            }
        } else if name == "right" || alt && name == "f" {
            match style {
                Some(s) => {
                    let to = self.forward_word(s);
                    self.place(to);
                }
                None => self.col = (self.col + 1).min(self.lines[self.row].len()),
            }
        }
        Action::Continue
    }
    // One chunk, read until it is submitted; None when the user quits. Keys
    // typed past the Enter that submits wait for the next chunk.
    fn read_chunk(&mut self) -> Option<String> {
        self.lines = vec![vec![]];
        self.row = 0;
        self.col = 0;
        self.at = None;
        self.goal = None;
        self.esc.clear();
        self.tab_prefix.clear();
        self.vis_row = 0;
        self.render(false);
        let mut queue: Vec<char> = std::mem::take(&mut self.pending_keys);
        let mut bytes: Vec<u8> = vec![];
        let mut stash: Vec<char> = vec![];
        let mut stdin = std::io::stdin();
        loop {
            if queue.is_empty() {
                let mut buf = [0u8; 4096];
                let n = stdin.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return None;
                }
                bytes.extend_from_slice(&buf[..n]);
                // (A character split across reads waits for its rest.)
                let valid = match std::str::from_utf8(&bytes) {
                    Ok(_) => bytes.len(),
                    Err(e) if e.error_len().is_none() => e.valid_up_to(),
                    Err(e) => e.valid_up_to() + e.error_len().unwrap_or(1),
                };
                let text = String::from_utf8_lossy(&bytes[..valid]).replace("\r\n", "\n").replace('\r', "\n");
                bytes.drain(..valid);
                queue = stash.drain(..).chain(text.chars()).collect();
            }
            let starts_paste = |q: &[char], i: usize| q[i..].starts_with(&['\x1b', '[', '2', '0', '0', '~']);
            if starts_paste(&queue, 0) {
                let rest: String = queue[6..].iter().collect();
                match rest.find("\x1b[201~") {
                    None => {
                        stash = std::mem::take(&mut queue);
                        continue;
                    }
                    Some(e) => {
                        let text = &rest[..e];
                        self.insert_paste(text);
                        queue = rest[e + 6..].chars().collect();
                        self.render(false);
                        continue;
                    }
                }
            }
            let mut action = Action::Continue;
            let mut i = 0;
            while i < queue.len() {
                if queue[i] == '\x1b' && starts_paste(&queue, i) {
                    break;
                }
                action = self.feed(queue[i]);
                if action != Action::Continue {
                    break;
                }
                self.render(false);
                i += 1;
            }
            if self.paste_pending {
                self.paste_pending = false;
                let mut next: Vec<char> = "\x1b[200~".chars().collect();
                next.extend(&queue[(i + 1).min(queue.len())..]);
                queue = next;
                continue;
            }
            if action != Action::Continue {
                self.pending_keys = queue[(i + 1).min(queue.len())..].to_vec();
                self.render(true);
                return if action == Action::Submit { Some(self.trimmed()) } else { None };
            }
            if i < queue.len() {
                queue.drain(..i);
                continue;
            }
            queue.clear();
        }
    }
}

// A session on a terminal: the editor, colors and history.
pub fn session(engine: &mut Engine) {
    let mut history = load_history();
    let mut names: Vec<String> = engine.bound_names();
    names.sort();
    names.dedup();
    let mut ed = Editor {
        lines: vec![vec![]],
        row: 0,
        col: 0,
        history: vec![],
        at: None,
        draft: String::new(),
        tab_prefix: String::new(),
        esc: String::new(),
        vis_row: 0,
        goal: None,
        killed: String::new(),
        killing: false,
        pending_keys: vec![],
        paste_pending: false,
        names,
    };
    let cooked = stty(&["-g"]);
    stty(&["raw", "-echo"]);
    ed.emit("\x1b[>1u\x1b[?2004h");
    let mut hinted = false;
    loop {
        ed.history = history.clone();
        let Some(src) = ed.read_chunk() else {
            ed.print("bye");
            break;
        };
        let command = src.trim();
        if matches!(command, ":quit" | ":q") {
            ed.print("bye");
            break;
        }
        if matches!(command, ":help" | ":h") {
            ed.print(crate::repl::HELP.trim_end());
            continue;
        }
        if command.is_empty() {
            continue;
        }
        if history.last() != Some(&src) {
            history.push(src.clone());
            if !append_history(&src) && !hinted {
                hinted = true;
                ed.print("\x1b[2m(history not saved)\x1b[0m");
            }
        }
        // (Evaluation runs cooked, Ctrl+C stopping it.)
        ed.emit("\x1b[<u");
        stty(&[&cooked]);
        INTERRUPTED.store(false, Ordering::Relaxed);
        catch_interrupt(true);
        let result = crate::repl::run_chunk(engine, &src);
        catch_interrupt(false);
        INTERRUPTED.store(false, Ordering::Relaxed);
        match result {
            Ok(Some(text)) => {
                let mut ternaries = vec![0];
                let colored: Vec<String> = text.split('\n').map(|l| highlight::line(l, &mut ternaries)).collect();
                println!("{}", colored.join("\n"));
            }
            Ok(None) => {}
            Err(e) if e.message == "interrupted" => println!("\x1b[2mInterrupted.\x1b[0m"),
            Err(e) => println!("{}", crate::cli::format_error(&e, Some(&src), true)),
        }
        let _ = std::io::stdout().flush();
        let mut names = engine.bound_names();
        names.sort();
        names.dedup();
        ed.names = names;
        stty(&["raw", "-echo"]);
        ed.emit("\x1b[>1u");
    }
    ed.emit("\x1b[<u\x1b[?2004l");
    stty(&[&cooked]);
}
