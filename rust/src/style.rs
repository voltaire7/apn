// The house style: spellings the parser reads
// but the house style writes otherwise (spacing, layout, line length,
// parentheses). Style is no part of the language: only the linter asks.
// Positions are character indices.

use crate::lexer::{lex_source, Tok, Token, OPERATOR_CHARS};
use std::collections::{HashMap, HashSet};

pub struct Finding {
    pub message: String,
    pub pos: usize,
    pub len: usize,
    pub hint: Option<String>,
}

// A line has at most this many characters, each string, character or number
// literal on it, and its comment, counting as one.
pub const MAX_LINE_LENGTH: usize = 99;

// The house style's findings in a source that lexes and parses.
pub fn findings(source: &str) -> Vec<Finding> {
    let Ok(toks) = lex_source(source) else { return vec![] };
    let src: Vec<char> = source.chars().collect();
    let s = Style { toks: &toks, src: &src };
    let mut out = s.line_lengths();
    s.spacing(&mut out);
    s.opening_braces(&mut out);
    unnecessary_parentheses(&toks, &src, source, &mut out);
    out
}

// A token's length as an error points at it.
pub fn token_length(t: &Token) -> usize {
    match &t.tok {
        Tok::Str(s) => s.chars().count() + 2,
        Tok::Char(c) => if "\n\t\\'\"".contains(*c) { 4 } else { 3 },
        Tok::Ident { name, quoted } => name.chars().count() + if *quoted { 2 } else { 0 },
        Tok::Kw(v) | Tok::Sym(v) => v.chars().count(),
        Tok::Int(n) => n.to_string().len(),
        Tok::Float(f) => crate::numbers::js_number(*f).len(),
        _ => 0,
    }
}
fn sym(t: Option<&Token>) -> Option<&str> {
    match t.map(|t| &t.tok) {
        Some(Tok::Sym(v)) => Some(v),
        _ => None,
    }
}
fn layout(t: Option<&Token>) -> bool {
    matches!(t.map(|t| &t.tok), Some(Tok::Newline | Tok::Indent | Tok::Dedent))
}
fn blank_or_comment(text: &str) -> bool {
    let t = text.trim_start();
    t.is_empty() || t.starts_with('#')
}
fn one_space_then_text(text: &str) -> bool {
    let mut c = text.chars();
    c.next() == Some(' ') && c.next().is_some_and(|c| !c.is_whitespace())
}
fn is_operator(v: &str) -> bool {
    !v.is_empty() && v.chars().all(|c| OPERATOR_CHARS.contains(c))
}
// Where a string or character literal starting at pos ends.
fn literal_end(src: &[char], pos: usize) -> usize {
    let mut at = pos + 1;
    while at < src.len() && src[at] != src[pos] {
        at += if src[at] == '\\' { 2 } else { 1 };
    }
    at + 1
}

struct Style<'a> {
    toks: &'a [Token],
    src: &'a [char],
}
impl Style<'_> {
    fn text(&self, from: usize, to: usize) -> String {
        self.src[from.min(self.src.len())..to.min(self.src.len())].iter().collect()
    }
    fn before(&self, pos: usize) -> String {
        let mut start = pos.min(self.src.len());
        while start > 0 && self.src[start - 1] != '\n' {
            start -= 1;
        }
        self.text(start, pos)
    }
    fn after(&self, pos: usize) -> String {
        let mut end = pos.min(self.src.len());
        while end < self.src.len() && self.src[end] != '\n' {
            end += 1;
        }
        self.text(pos, end)
    }
    fn space_at(&self, pos: Option<usize>) -> bool {
        pos.and_then(|p| self.src.get(p)).is_none_or(|c| c.is_whitespace())
    }
    fn at(&self, i: usize) -> Option<&Token> {
        self.toks.get(i)
    }

    fn line_lengths(&self) -> Vec<Finding> {
        let src = self.src;
        let mut literals: Vec<(usize, usize)> = vec![];
        for (n, t) in self.toks.iter().enumerate() {
            match &t.tok {
                Tok::Str(_) | Tok::Char(_) => literals.push((t.pos, literal_end(src, t.pos))),
                Tok::Int(_) | Tok::Float(_) => {
                    let end = self.at(n + 1).map_or(src.len(), |x| x.pos);
                    let text = self.text(t.pos, end);
                    literals.push((t.pos, t.pos + text.split('#').next().unwrap_or("").trim_end().chars().count()));
                }
                _ => {}
            }
        }
        let mut out = vec![];
        let (mut start, mut next) = (0, 0);
        while start <= src.len() {
            let mut stop = start;
            while stop < src.len() && src[stop] != '\n' {
                stop += 1;
            }
            let end = if stop > start && src[stop - 1] == '\r' { stop - 1 } else { stop };
            let mut spans = vec![];
            while next < literals.len() && literals[next].0 < end {
                spans.push(literals[next]);
                next += 1;
            }
            let length = end - start;
            if length > MAX_LINE_LENGTH {
                let mut comment = start;
                while comment < end && !(src[comment] == '#' && !spans.iter().any(|(a, b)| *a <= comment && comment < *b)) {
                    comment += 1;
                }
                let parts = std::iter::once((comment, end)).chain(spans.iter().map(|(a, b)| (*a, (*b).min(end)))).filter(|(a, b)| a < b);
                let counted = length - parts.map(|(a, b)| b - a - 1).sum::<usize>();
                if counted > MAX_LINE_LENGTH {
                    out.push(Finding {
                        message: format!("line is {counted} characters long, counting each literal and comment as one; the limit is {MAX_LINE_LENGTH}"),
                        pos: start + MAX_LINE_LENGTH,
                        len: 1,
                        hint: Some("break it: a deeper line continues an application's arguments, an operator chain, a list item or a record field".into()),
                    });
                }
            }
            start = stop + 1;
        }
        out
    }

    // Spacing around =, ',', ';', operators and brackets.
    fn spacing(&self, out: &mut Vec<Finding>) {
        let (tight, paired, either) = self.commas();
        let mut holds: Vec<&str> = vec![];
        for (index, t) in self.toks.iter().enumerate() {
            let mut check = |r: Result<(), String>| {
                if let Err(message) = r {
                    out.push(Finding { message, pos: t.pos, len: token_length(t), hint: None });
                }
            };
            let v = sym(Some(t));
            if v == Some("=") {
                check(self.equals(t));
            }
            if v == Some(",") {
                check(self.trailing_comma(index));
                check(self.comma(t, index, holds.last().copied().unwrap_or("params"), tight.contains(&index), paired.contains(&index), either.contains(&index)));
            }
            if v == Some(";") {
                check(self.semicolon(index));
            }
            check(self.operator(index));
            let kind = match v {
                Some("[") => Some(if self.opens_record(index) { "record" } else { "list" }),
                Some("(" | "{") => Some("params"),
                _ => None,
            };
            if matches!(v, Some("(" | ")" | "[" | "]" | "{" | "}")) {
                check(self.bracket(index, t));
            }
            if let Some(k) = kind {
                holds.push(k);
            }
            if matches!(v, Some(")" | "]" | "}")) {
                holds.pop();
            }
        }
    }
    fn pair(v: &str) -> &'static str {
        match v {
            "{" => "}",
            "(" => ")",
            "[" => "]",
            "}" => "{",
            ")" => "(",
            _ => "[",
        }
    }
    fn bracket(&self, index: usize, t: &Token) -> Result<(), String> {
        let v = sym(Some(t)).unwrap_or("");
        let open = "([{".contains(v);
        // (Application is juxtaposition with a space: Vector3 [1,2,3].)
        if open && t.pos > 0 && self.src.get(t.pos - 1).is_some_and(|c| c.is_ascii_alphanumeric() || "_'\")]}".contains(*c)) {
            let example = match v {
                "[" => "f [1, 2], not f[1, 2]",
                "(" => "f (x), not f(x)",
                _ => "f { x }, not f{ x }",
            };
            return Err(format!("put a space before '{v}' to apply to it (write {example})"));
        }
        let brace = v == "{" || v == "}";
        let neighbour = if open { self.at(index + 1) } else { index.checked_sub(1).and_then(|i| self.at(i)) };
        let gap;
        if sym(neighbour) == Some(Self::pair(v)) {
            let n = neighbour.unwrap();
            let between = self.text(t.pos.min(n.pos) + 1, t.pos.max(n.pos));
            if between.is_empty() || between.contains('\n') {
                return Ok(());
            }
            let empty = if open { format!("{v}{}", Self::pair(v)) } else { format!("{}{v}", Self::pair(v)) };
            return Err(format!("write an empty {} as {empty}", if brace { "block" } else { "group" }));
        } else if open {
            let rest = self.after(t.pos + 1);
            if blank_or_comment(&rest) {
                return Ok(());
            }
            gap = rest.chars().take_while(|c| c.is_whitespace()).collect::<String>();
        } else {
            let before = self.before(t.pos);
            if before.trim().is_empty() {
                return Ok(());
            }
            gap = before.chars().rev().take_while(|c| c.is_whitespace()).collect::<String>();
        }
        if if brace { gap == " " } else { gap.is_empty() } {
            return Ok(());
        }
        let side = if open { format!("after '{v}'") } else { format!("before '{v}'") };
        Err(if brace {
            format!("put exactly one space {side} (write {{ x }}, or {{}} when empty)")
        } else {
            let (a, b) = if open { (v, Self::pair(v)) } else { (Self::pair(v), v) };
            format!("remove the space {side} (write {a}x{b})")
        })
    }
    // A binary operator has a space on both sides or neither.
    fn operator(&self, index: usize) -> Result<(), String> {
        let t = &self.toks[index];
        let Some(v) = sym(Some(t)) else { return Ok(()) };
        if !is_operator(v) || ["=", ":", "->", "<-", "|"].contains(&v) {
            return Ok(());
        }
        let previous = index.checked_sub(1).and_then(|i| self.at(i));
        let prefix_place = previous.is_none() || layout(previous) || sym(previous).is_some_and(|p| ["(", "[", "{", ",", ";"].contains(&p) || is_operator(p));
        if prefix_place || matches!(sym(self.at(index + 1)), Some(")" | "]" | "}")) {
            return Ok(());
        }
        let before = self.space_at(t.pos.checked_sub(1));
        let after = self.space_at(Some(t.pos + v.chars().count()));
        if before == after || before && (v == "-" || v == "!") {
            return Ok(());
        }
        Err(format!("put a space on both sides of '{v}' or neither (write 1 {v} 2 or 1{v}2)"))
    }
    fn equals(&self, t: &Token) -> Result<(), String> {
        let before = self.before(t.pos);
        let after = self.after(t.pos + 1);
        let mut b = before.chars().rev();
        if b.next() == Some(' ') && b.next().is_some_and(|c| !c.is_whitespace()) && (one_space_then_text(&after) || blank_or_comment(&after)) {
            return Ok(());
        }
        Err("put exactly one space on each side of '=' (write x = 1)".into())
    }
    fn semicolon(&self, index: usize) -> Result<(), String> {
        let t = &self.toks[index];
        let before = self.before(t.pos);
        let after = self.after(t.pos + 1);
        let opens = matches!(sym(index.checked_sub(1).and_then(|i| self.at(i))), Some("{" | "(" | "[" | ";"));
        let closes = matches!(sym(self.at(index + 1)), Some("}" | ")" | "]" | ";"));
        if blank_or_comment(&after) {
            return Err("a newline already ends a statement; remove the ';' at the end of the line".into());
        }
        if before.trim().is_empty() || opens || closes {
            return Err("';' separates two statements on one line; remove this one".into());
        }
        if before.ends_with(char::is_whitespace) || !one_space_then_text(&after) {
            return Err("separate statements on one line with '; ' (write print 1; print 2)".into());
        }
        Ok(())
    }
    // Whether the [ at index opens record fields ([x = 1]), not list items.
    fn opens_record(&self, index: usize) -> bool {
        let mut i = index + 1;
        while layout(self.at(i)) {
            i += 1;
        }
        matches!(self.at(i).map(|t| &t.tok), Some(Tok::Ident { .. })) && sym(self.at(i + 1)) == Some("=")
    }
    fn trailing_comma(&self, index: usize) -> Result<(), String> {
        let mut next = index + 1;
        while layout(self.at(next)) {
            next += 1;
        }
        match sym(self.at(next)) {
            Some(close @ ("]" | ")" | "}")) => Err(format!("remove the trailing ',' before '{close}'")),
            _ => Ok(()),
        }
    }
    fn comma(&self, t: &Token, _index: usize, holds: &str, tight: bool, paired: bool, either: bool) -> Result<(), String> {
        let after = self.after(t.pos + 1);
        if blank_or_comment(&after) {
            return Err("a newline already separates items; remove the ',' at the end of the line".into());
        }
        let spaced_before = self.space_at(t.pos.checked_sub(1));
        let fits = if tight { after.chars().next().is_some_and(|c| !c.is_whitespace()) } else { one_space_then_text(&after) };
        if !spaced_before && fits || either && !spaced_before && one_space_then_text(&after) {
            return Ok(());
        }
        if holds == "params" {
            return Err("separate lambda parameters by ', ' (write x, y -> x + y)".into());
        }
        let what = if holds == "record" { "record fields" } else { "list items" };
        Err(if tight {
            format!("separate {what} with no spaces in them by ',' alone (write [1,2,3])")
        } else {
            let example = if holds == "record" { "[x = 1, y = 2]" } else if paired { "[f x, g y] = [x, y]" } else { "[1 + 1, 2] or [\"a\", 1]" };
            format!("separate {what} by ', ' when one has a space or they are literals of different kinds{} (write {example})", if paired { ", on either side of =" } else { "" })
        })
    }

    // The commas whose items have no space in them (a line's items in [ ]);
    // those spaced by both sides of an = ([f x, g y] = [x, y]); and a
    // parameter's, which may follow a spaced body (f [x, y] = [x + x, y + y]).
    fn commas(&self) -> (HashSet<usize>, HashSet<usize>, HashSet<usize>) {
        let toks = self.toks;
        let is_layout = |t: Option<&Token>| layout(t) || matches!(t.map(|t| &t.tok), Some(Tok::Eof));
        let opens = |t: &Token| matches!(sym(Some(t)), Some("(" | "[" | "{"));
        let closes = |t: &Token| matches!(sym(Some(t)), Some(")" | "]" | "}"));
        // Whether the source from token a up to b has a space, outside literals.
        let spaced = |a: usize, b: usize| -> bool {
            let mut text = String::new();
            let mut at = toks[a].pos;
            for t in &toks[a..b] {
                if matches!(t.tok, Tok::Str(_) | Tok::Char(_)) {
                    text += &self.text(at, t.pos);
                    text.push('_');
                    at = literal_end(self.src, t.pos);
                }
            }
            text += &self.text(at, toks[b].pos);
            // (A comment on the last line is no item's.)
            let last = text.rfind('\n').map_or(0, |n| n + 1);
            if let Some(hash) = text[last..].find('#') {
                text.truncate(last + hash);
            }
            text.trim_end().chars().any(char::is_whitespace)
        };
        struct Bracket {
            open: Option<usize>,
            commas: Vec<usize>,
            spaced: bool,
        }
        struct Frame {
            list: bool,
            open: Option<usize>,
            start: usize,
            items: Vec<(usize, usize)>,
            commas: Vec<usize>,
            whole: usize,
        }
        let mut brackets: Vec<Bracket> = vec![Bracket { open: None, commas: vec![], spaced: false }];
        let mut tight = HashSet::new();
        let decide = |frame: &mut Frame, end: usize, brackets: &mut Vec<Bracket>, tight: &mut HashSet<usize>| {
            if frame.start < end {
                frame.items.push((frame.start, end));
            }
            let kinds: HashSet<&str> = frame.items.iter().filter_map(|(a, b)| crate::show::literal_kind(self.text(toks[*a].pos, toks[*b].pos).trim())).collect();
            let segment_spaced = frame.items.iter().any(|(a, b)| spaced(*a, *b)) || kinds.len() > 1;
            if !frame.commas.is_empty() && !segment_spaced {
                tight.extend(frame.commas.iter().copied());
            }
            if frame.list {
                let whole = &mut brackets[frame.whole];
                whole.commas.extend(frame.commas.iter().copied());
                whole.spaced |= segment_spaced;
            }
            frame.items.clear();
            frame.commas.clear();
        };
        let (mut closed, mut opened): (HashMap<usize, usize>, HashMap<usize, usize>) = (HashMap::new(), HashMap::new());
        let mut frames = vec![Frame { list: false, open: None, start: 0, items: vec![], commas: vec![], whole: 0 }];
        for (i, t) in toks.iter().enumerate() {
            if opens(t) {
                brackets.push(Bracket { open: Some(i), commas: vec![], spaced: false });
                frames.push(Frame { list: t.is_sym("["), open: Some(i), start: i + 1, items: vec![], commas: vec![], whole: brackets.len() - 1 });
                continue;
            }
            if closes(t) || is_layout(Some(t)) {
                let frame = frames.last_mut().unwrap();
                decide(frame, i, &mut brackets, &mut tight);
                if closes(t) && frame.list {
                    closed.insert(i, frame.whole);
                    opened.insert(frame.open.unwrap_or(0), frame.whole);
                }
                if closes(t) && frames.len() > 1 {
                    frames.pop();
                }
                let mut next = i + 1;
                while is_layout(toks.get(next)) {
                    next += 1;
                }
                if !closes(t) {
                    frames.last_mut().unwrap().start = next;
                }
                continue;
            }
            let frame = frames.last_mut().unwrap();
            if frame.list && t.is_sym(",") {
                frame.items.push((frame.start, i));
                frame.commas.push(i);
                frame.start = i + 1;
            }
        }
        let starts = |t: Option<&Token>| t.is_none() || is_layout(t) || matches!(sym(t), Some(";" | "{" | "("));
        let whole = |open: usize| {
            let mut at = open;
            while at >= 2 && sym(toks.get(at - 1)) == Some(".") && matches!(toks[at - 2].tok, Tok::Ident { .. }) {
                at -= 2;
            }
            starts(at.checked_sub(1).and_then(|i| toks.get(i)))
        };
        let (mut paired, mut either) = (HashSet::new(), HashSet::new());
        for (i, t) in toks.iter().enumerate() {
            let (Some(left), Some(right)) = (i.checked_sub(1).and_then(|j| closed.get(&j)), opened.get(&(i + 1))) else { continue };
            let v = sym(Some(t));
            if v != Some("=") && v != Some("->") {
                continue;
            }
            let (l, r) = (&brackets[*left], &brackets[*right]);
            if v == Some("->") || !whole(l.open.unwrap_or(0)) {
                if r.spaced {
                    either.extend(l.commas.iter().copied());
                }
                continue;
            }
            let commas: Vec<usize> = l.commas.iter().chain(&r.commas).copied().collect();
            paired.extend(commas.iter().copied());
            if l.spaced || r.spaced {
                for c in &commas {
                    tight.remove(c);
                }
            }
        }
        (tight, paired, either)
    }

    // A definition's opening { goes on its = line.
    fn opening_braces(&self, out: &mut Vec<Finding>) {
        for (i, t) in self.toks.iter().enumerate() {
            let Some(operator @ ("=" | "<-")) = sym(Some(t)) else { continue };
            let mut j = i + 1;
            if !matches!(self.at(j).map(|t| &t.tok), Some(Tok::Newline)) {
                continue;
            }
            while matches!(self.at(j).map(|t| &t.tok), Some(Tok::Newline)) {
                j += 1;
            }
            if matches!(self.at(j).map(|t| &t.tok), Some(Tok::Indent)) {
                if let Some(first) = self.at(j + 1).filter(|f| f.is_sym("{")) {
                    out.push(Finding { message: format!("a definition's opening {{ goes on the same line as '{operator}'"), pos: first.pos, len: 1, hint: None });
                }
            }
        }
    }
}

// Parentheses that change nothing: the program parses to the same tree
// without them. The house style keeps some that change nothing, where they
// say how to read what they hold: a lambda but where it stands alone (an
// argument, f a (x -> e), a lambda left of an operator or right of a guard's
// |); an ascription, (e : T); a lambda's guarded parameter, (n | n > 0) -> e;
// an operator section, (+ 1); a name on a definition's left side, where they
// tell an index from a parameter (arr (k) = v); a type's; after '.' (an as-pattern's
// right side, a scoped access); and the old typed spelling, (Int x), whose own
// error says how to write it. A definition's whole right side ascribed,
// x = (e : T), is its declaration, written on the left: x : T = e.
fn unnecessary_parentheses(toks: &[Token], src: &[char], source: &str, out: &mut Vec<Finding>) {
    let Some((_, fixities)) = canonical(source, &HashMap::new()) else { return };
    // (Where each statement starts: a line at the margin that closes nothing.)
    let starts: Vec<usize> = (0..src.len()).filter(|n| (*n == 0 || src[n - 1] == '\n') && !src[*n].is_whitespace() && !")]}".contains(src[*n])).collect();
    let left_sides = left_sides(toks);
    let types = types(toks);
    let mut depth: Vec<usize> = vec![];
    let mut pairs = vec![];
    for (i, t) in toks.iter().enumerate() {
        match sym(Some(t)) {
            Some("(" | "[" | "{") => depth.push(i),
            Some(")" | "]" | "}") => {
                if let Some(open) = depth.pop() {
                    if toks[open].is_sym("(") && t.is_sym(")") {
                        pairs.push((open, i));
                    }
                }
            }
            _ => {}
        }
    }
    pairs.sort();
    for (open, close) in pairs {
        let previous = open.checked_sub(1).and_then(|i| toks.get(i));
        let following = toks.get(close + 1);
        // (A deeper line continues an application: its group is an argument too.)
        let mut before = open;
        while before > 0 && matches!(toks[before - 1].tok, Tok::Indent | Tok::Newline) {
            before -= 1;
        }
        if before < open && !toks[before..open].iter().any(|t| matches!(t.tok, Tok::Indent)) {
            before = open;
        }
        let argument = before.checked_sub(1).and_then(|i| toks.get(i)).is_some_and(|t| match &t.tok {
            Tok::Sym(v) => matches!(v.as_str(), ")" | "]" | "}"),
            Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof => false,
            _ => true,
        });
        let alone_after = following.is_none_or(|t| matches!(&t.tok, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof) || matches!(sym(Some(t)), Some(")" | "]" | "}" | "," | ";")));
        let lambda = at_level(toks, open, close, "->") && (argument || !alone_after || sym(previous) == Some("|"));
        let ascription = at_level(toks, open, close, ":") && !at_level(toks, open, close, "?") && sym(previous) != Some("=");
        let guarded = at_level(toks, open, close, "|") && sym(following) == Some("->");
        let name = close == open + 2 && matches!(&toks[open + 1].tok, Tok::Ident { name, .. } if name.starts_with(|c: char| c.is_lowercase() || c == '_'));
        let declaration = sym(previous) == Some("=") && alone_after && at_level(toks, open, close, ":") && !at_level(toks, open, close, "?");
        let old_typed = matches!(toks.get(open + 1).map(|t| &t.tok), Some(Tok::Ident { name, .. }) if crate::engine::TYPE_NAMES.contains(&name.as_str())) && open + 2 < close;
        // (A - or ! against its operand is no section, but after an operator
        // is kept from it: a - (-1).)
        let prefix = |i: usize| matches!(sym(toks.get(i)), Some("-" | "!")) && toks[i].pos + 1 == toks[i + 1].pos && !sym(previous).is_some_and(is_operator);
        let section = |open: usize, close: usize| close > open + 1 && !(prefix(open + 1) && close > open + 2) && (sym(toks.get(open + 1)).is_some_and(is_operator) || sym(toks.get(close - 1)).is_some_and(is_operator));
        let section = section(open, close) || toks[open + 1].is_sym("(") && toks[close - 1].is_sym(")") && pair_of(toks, open + 1) == Some(close - 1) && section(open + 1, close - 1);
        if lambda || ascription || guarded || section || name && left_sides.contains(&open) || types.contains(&open) || sym(previous) == Some(".") || old_typed {
            continue;
        }
        let (a, b) = (toks[open].pos, toks[close].pos);
        // (Each is judged in its statement, which reads alone.)
        let same = || {
            let next = starts.partition_point(|n| *n <= a);
            let from = if next == 0 { 0 } else { starts[next - 1] };
            let to = starts.get(next).copied().unwrap_or(src.len());
            let tree = |keep: bool| canonical(&(from..to).filter(|n| keep || *n != a && *n != b).map(|n| src[n]).collect::<String>(), &fixities).map(|(t, _)| t);
            tree(true).is_some_and(|t| tree(false) == Some(t))
        };
        // (An ascribed right side is written on the left even where the
        // parentheses end its type, [x = (1 : Int8), y = 2].)
        if !declaration && !same() {
            continue;
        }
        let text: String = src[a..=b].iter().collect();
        let shown = if text.contains('\n') || text.encode_utf16().count() > 40 { "this group".to_string() } else { format!("`{text}`") };
        out.push(if declaration {
            Finding { message: format!("unnecessary parentheses: {shown} is a declaration, written on the left"), pos: a, len: 1, hint: Some("declare the type instead: x : T = e".into()) }
        } else {
            Finding { message: format!("unnecessary parentheses: {shown} reads the same without them"), pos: a, len: 1, hint: Some("remove the ( and its )".into()) }
        });
    }
}
// The groups on a definition's left side: a statement's, before its = or
// <-, but in a list pattern's items, by their ( tokens.
fn left_sides(toks: &[Token]) -> HashSet<usize> {
    let mut out = HashSet::new();
    // Each bracket level's groups since its statement started, innermost last.
    let mut levels: Vec<Vec<usize>> = vec![vec![]];
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Newline | Tok::Indent | Tok::Dedent => levels.last_mut().unwrap().clear(),
            Tok::Sym(v) => match v.as_str() {
                "(" | "[" | "{" => {
                    if v == "(" {
                        levels.last_mut().unwrap().push(i);
                    }
                    levels.push(vec![]);
                }
                // (A group's groups are its statement's too; a list
                // pattern's items are judged as items.)
                ")" | "]" | "}" => {
                    if levels.len() > 1 {
                        let inner = levels.pop().unwrap();
                        if v == ")" {
                            levels.last_mut().unwrap().extend(inner);
                        }
                    }
                }
                ";" | "," => levels.last_mut().unwrap().clear(),
                "=" | "<-" => out.extend(levels.last_mut().unwrap().drain(..)),
                _ => {}
            },
            _ => {}
        }
    }
    out
}
// The bracket closing the one at open.
fn pair_of(toks: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match sym(Some(t)) {
            Some("(" | "[" | "{") => depth += 1,
            Some(")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}
// The groups inside a type: after an ascription's ':' (not a ternary's), to
// the end of its bracket or item.
fn types(toks: &[Token]) -> HashSet<usize> {
    let mut out = HashSet::new();
    // Each bracket level: whether it is in a type, and its ternaries' open ?s.
    let mut levels: Vec<(bool, usize)> = vec![(false, 0)];
    for (i, t) in toks.iter().enumerate() {
        let outermost = levels.len() == 1;
        let level = levels.last_mut().unwrap();
        match &t.tok {
            Tok::Newline | Tok::Indent | Tok::Dedent if outermost => *level = (false, 0),
            Tok::Sym(v) => match v.as_str() {
                "(" | "[" | "{" => {
                    let inside = level.0;
                    if inside && v == "(" {
                        out.insert(i);
                    }
                    levels.push((inside, 0));
                }
                ")" | "]" | "}" => {
                    if levels.len() > 1 {
                        levels.pop();
                    }
                }
                "?" => level.1 += 1,
                ":" if level.1 > 0 => level.1 -= 1,
                ":" => level.0 = true,
                ";" | "," | "=" | "<-" => *level = (false, 0),
                _ => {}
            },
            _ => {}
        }
    }
    out
}
// Whether a group holds the symbol at its own level: an ascription's :, a
// lambda's ->.
fn at_level(toks: &[Token], open: usize, close: usize, symbol: &str) -> bool {
    let mut depth = 0;
    for t in &toks[open + 1..close] {
        match sym(Some(t)) {
            Some("(" | "[" | "{") => depth += 1,
            Some(")" | "]" | "}") => depth -= 1,
            Some(s) if depth == 0 && s == symbol => return true,
            _ => {}
        }
    }
    false
}
// A source's tree, a group of one expression read as that expression, and the
// fixities it is read with.
fn canonical(source: &str, fixities: &crate::parser::Fixities) -> Option<(String, crate::parser::Fixities)> {
    let recording = crate::ast::RECORDING.with(|r| r.replace(false));
    let parsed = crate::parser::parse_source(crate::ast::Source { text: source.into(), file: None, library: false }, fixities);
    crate::ast::RECORDING.with(|r| r.set(recording));
    let program = parsed.ok()?;
    Some((crate::dump::plain_program(&program), program.fixities))
}

#[cfg(test)]
mod tests {
    // The repository's own APN keeps the house style, which the linter reports
    // (style is no part of the language: the parser reads any spacing).
    fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "apn") {
                out.push(path);
            }
        }
    }
    #[test]
    fn the_repository_keeps_the_house_style() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = vec![];
        for folder in ["lib", "examples", "tests/fixtures"] {
            sources(&root.join(folder), &mut files);
        }
        assert!(files.len() > 100, "found {} sources", files.len());
        let (left, failures) = (std::sync::Mutex::new(files), std::sync::Mutex::new(vec![]));
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
                std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(s, || loop {
                    let Some(file) = left.lock().unwrap().pop() else { break };
                    let source = std::fs::read_to_string(&file).unwrap();
                    for f in super::findings(&source) {
                        let line = source.chars().take(f.pos).filter(|c| *c == '\n').count() + 1;
                        failures.lock().unwrap().push(format!("{}:{}: {}", file.display(), line, f.message));
                    }
                }).unwrap();
            }
        });
        let failures = failures.into_inner().unwrap();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
