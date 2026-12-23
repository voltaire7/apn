// Tokens with 4-space layout. Positions are character
// indices into the source.
use crate::bigint::BigInt;
use crate::error::{lex, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(BigInt),
    Float(f64),
    Str(String),
    Char(char),
    Ident { name: String, quoted: bool },
    Kw(String),
    Sym(String),
    Newline,
    Indent,
    Dedent,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub pos: usize,
}

impl Token {
    pub fn is_sym(&self, s: &str) -> bool {
        matches!(&self.tok, Tok::Sym(v) if v == s)
    }
    pub fn is_kw(&self, s: &str) -> bool {
        matches!(&self.tok, Tok::Kw(v) if v == s)
    }
}

pub const KEYWORDS: [&str; 4] = ["where", "True", "False", "rec"];

// Operators are runs of these characters (maximal munch, as in Haskell).
pub const OPERATOR_CHARS: &str = "!$%&*+-/<=>\\^|~:";

pub fn is_operator_char(c: char) -> bool {
    OPERATOR_CHARS.contains(c)
}

fn width(text: &[char]) -> usize {
    text.iter().map(|&c| if c == '\t' { 4 } else { 1 }).sum()
}

fn escape(c: char, quote: char) -> char {
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'v' => '\x0b',
        'f' => '\x0c',
        '\\' => '\\',
        c if c == quote => quote,
        c => c,
    }
}

struct Delimiter {
    close: char,
    parens: usize,
    indents: Vec<usize>,
    pos: usize,
}

fn line_start(src: &[char], before: usize) -> usize {
    let mut i = before;
    while i > 0 && src[i - 1] != '\n' {
        i -= 1;
    }
    i
}

pub fn lex_source(text: &str) -> Result<Vec<Token>> {
    let src: Vec<char> = text.chars().collect();
    let n = src.len();
    let starts = |pos: usize, s: &str| -> bool {
        let mut i = pos;
        for c in s.chars() {
            if i >= n || src[i] != c {
                return false;
            }
            i += 1;
        }
        true
    };
    let mut toks: Vec<Token> = vec![];
    let mut indents = vec![0usize];
    let mut pos = 0;
    let mut at_line_start = true;
    let mut paren_depth = 0usize;
    let mut delimiters: Vec<Delimiter> = vec![];

    let skip_comment = |pos: &mut usize| -> bool {
        if starts(*pos, "#") {
            while *pos < n && src[*pos] != '\n' {
                *pos += 1;
            }
            return true;
        }
        if starts(*pos, "{-") {
            let mut depth = 1;
            *pos += 2;
            while *pos < n && depth > 0 {
                if starts(*pos, "{-") {
                    depth += 1;
                    *pos += 2;
                } else if starts(*pos, "-}") {
                    depth -= 1;
                    *pos += 2;
                } else {
                    *pos += 1;
                }
            }
            return true;
        }
        false
    };

    while pos < n {
        if at_line_start && paren_depth == 0 {
            at_line_start = false;
            let mut indent = 0;
            while pos < n && (src[pos] == ' ' || src[pos] == '\t') {
                indent += if src[pos] == '\t' { 4 } else { 1 };
                pos += 1;
            }
            if pos >= n {
                break;
            }
            if src[pos] == '\n' {
                continue;
            }
            if starts(pos, "#") || starts(pos, "{-") {
                skip_comment(&mut pos);
                continue;
            }
            let cur = *indents.last().unwrap();
            if indent > cur {
                if indent == cur + 4 {
                    indents.push(indent);
                    toks.push(Token { tok: Tok::Indent, pos });
                } else {
                    return Err(lex(format!("indentation must increase by exactly 4 spaces (got +{})", indent - cur), pos));
                }
            } else {
                while indent < *indents.last().unwrap() {
                    indents.pop();
                    toks.push(Token { tok: Tok::Dedent, pos });
                }
                if indent != *indents.last().unwrap() {
                    return Err(lex("indentation must be a multiple of 4 spaces", pos));
                }
            }
        }

        while pos < n && " \t\r".contains(src[pos]) {
            pos += 1;
        }
        if pos >= n {
            break;
        }
        if skip_comment(&mut pos) {
            at_line_start = false;
            continue;
        }
        let start = pos;
        let c = src[pos];

        if c == '\n' {
            pos += 1;
            if paren_depth == 0 {
                toks.push(Token { tok: Tok::Newline, pos: pos - 1 });
                at_line_start = true;
            }
            continue;
        }
        if starts(pos, "..") {
            toks.push(Token { tok: Tok::Sym("..".into()), pos: start });
            pos += 2;
            continue;
        }
        if is_operator_char(c) {
            let mut end = pos;
            while end < n && is_operator_char(src[end]) {
                end += 1;
            }
            toks.push(Token { tok: Tok::Sym(src[pos..end].iter().collect()), pos: start });
            pos = end;
            continue;
        }

        let digit_at = |i: usize| i < n && src[i].is_ascii_digit();
        let leading_dot = c == '.' && digit_at(pos + 1)
            && (pos == 0 || src[pos - 1].is_whitespace() || "([{,;=+-*/%^<>!?|:$@\\".contains(src[pos - 1]));
        if c.is_ascii_digit() || leading_dot {
            let radix = if c == '0' && pos + 1 < n { match src[pos + 1] { 'x' | 'X' => 16, 'b' | 'B' => 2, 'o' | 'O' => 8, _ => 0 } } else { 0 };
            if radix != 0 {
                let mut end = pos + 2;
                while end < n && src[end].is_digit(radix) {
                    end += 1;
                }
                if end == pos + 2 || (end < n && (src[end].is_ascii_alphanumeric() || src[end] == '_')) {
                    return Err(lex("invalid radix integer", start));
                }
                let digits: String = src[pos + 2..end].iter().collect();
                toks.push(Token { tok: Tok::Int(BigInt::parse_radix(&digits, radix).unwrap()), pos: start });
                pos = end;
            } else {
                // \d+(\.(?!\.)\d*)? | \.\d+, then an optional exponent.
                let mut end = pos;
                let mut is_float = false;
                if src[end] == '.' {
                    end += 1;
                    while digit_at(end) {
                        end += 1;
                    }
                    is_float = true;
                } else {
                    while digit_at(end) {
                        end += 1;
                    }
                    if end < n && src[end] == '.' && !(end + 1 < n && src[end + 1] == '.') {
                        end += 1;
                        while digit_at(end) {
                            end += 1;
                        }
                        is_float = true;
                    }
                }
                if end < n && (src[end] == 'e' || src[end] == 'E') {
                    let mut e = end + 1;
                    if e < n && (src[e] == '+' || src[e] == '-') {
                        e += 1;
                    }
                    if digit_at(e) {
                        while digit_at(e) {
                            e += 1;
                        }
                        end = e;
                        is_float = true;
                    }
                }
                if end < n && (src[end] == 'e' || src[end] == 'E') {
                    return Err(lex("invalid numeric exponent", start));
                }
                let literal: String = src[pos..end].iter().collect();
                pos = end;
                let tok = if is_float {
                    let text = if literal.ends_with('.') { format!("{}0", literal) } else { literal.clone() };
                    let text = if text.starts_with('.') { format!("0{}", text) } else { text };
                    let text = text.replace(".e", ".0e").replace(".E", ".0E");
                    Tok::Float(text.parse::<f64>().unwrap())
                } else {
                    Tok::Int(BigInt::parse_radix(&literal, 10).unwrap())
                };
                toks.push(Token { tok, pos: start });
            }
            continue;
        }

        if "()[]{}.,;".contains(c) {
            if "([{".contains(c) {
                let close = match c { '(' => ')', '[' => ']', _ => '}' };
                delimiters.push(Delimiter { close, parens: paren_depth, indents: indents.clone(), pos: start });
                if c == '(' {
                    paren_depth += 1;
                } else {
                    if paren_depth > 0 {
                        let ls = line_start(&src, start);
                        let mut e = ls;
                        while e < n && (src[e] == ' ' || src[e] == '\t') {
                            e += 1;
                        }
                        let baseline = width(&src[ls..e]);
                        if baseline != *indents.last().unwrap() {
                            indents.push(baseline);
                        }
                    }
                    paren_depth = 0;
                }
            } else if ")]}".contains(c) {
                if delimiters.last().is_some_and(|d| d.close == c) {
                    let frame = delimiters.pop().unwrap();
                    if c == ')' {
                        let ls = line_start(&src, start);
                        let opening = line_start(&src, frame.pos);
                        let prefix = &src[ls..start];
                        if ls != opening && prefix.iter().all(|&ch| ch == ' ' || ch == '\t') {
                            let mut e = opening;
                            while e < frame.pos && (src[e] == ' ' || src[e] == '\t') {
                                e += 1;
                            }
                            if width(prefix) != width(&src[opening..e]) {
                                return Err(lex("closing ) must align with the line containing (", start));
                            }
                        }
                    }
                    paren_depth = frame.parens;
                    if c != ')' && frame.parens > 0 {
                        indents = frame.indents;
                    }
                }
            }
            toks.push(Token { tok: Tok::Sym(c.to_string()), pos: start });
            pos += 1;
            continue;
        }
        if c == '?' || c == '@' {
            toks.push(Token { tok: Tok::Sym(c.to_string()), pos: start });
            pos += 1;
            continue;
        }
        if c == '"' {
            pos += 1;
            let mut s = String::new();
            while pos < n && src[pos] != '"' {
                if src[pos] == '\\' {
                    pos += 1;
                    if pos < n {
                        s.push(escape(src[pos], '"'));
                    }
                } else {
                    s.push(src[pos]);
                }
                pos += 1;
            }
            if pos >= n {
                return Err(lex("unterminated string", start).of(crate::error::Fault::Unfinished));
            }
            pos += 1;
            toks.push(Token { tok: Tok::Str(s), pos: start });
            continue;
        }
        if c == '\'' {
            pos += 1;
            let mut ch = if pos < n { src[pos] } else { '\0' };
            if ch == '\\' {
                pos += 1;
                ch = escape(if pos < n { src[pos] } else { '\0' }, '\'');
            }
            pos += 1;
            if pos >= n || src[pos] != '\'' {
                return Err(lex("expected one character followed by closing quote", start));
            }
            pos += 1;
            toks.push(Token { tok: Tok::Char(ch), pos: start });
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut id = String::new();
            while pos < n && (src[pos].is_ascii_alphanumeric() || src[pos] == '_' || src[pos] == '\'') {
                id.push(src[pos]);
                pos += 1;
            }
            let tok = if KEYWORDS.contains(&id.as_str()) { Tok::Kw(id) } else { Tok::Ident { name: id, quoted: false } };
            toks.push(Token { tok, pos: start });
            continue;
        }
        if c == '`' {
            let mut end = pos + 1;
            while end < n && src[end] != '`' && src[end] != '\n' {
                end += 1;
            }
            if end >= n || src[end] != '`' {
                return Err(lex("a backticked name ends on its line with '`'", start));
            }
            if end == pos + 1 {
                return Err(lex("a backticked name is not empty", start));
            }
            let text: String = src[pos + 1..end].iter().collect();
            let bare = text.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'');
            if bare && !KEYWORDS.contains(&text.as_str()) {
                return Err(lex(format!("`{}` is a name: write it without backticks", text), start).hint(format!("write {}", text)));
            }
            toks.push(Token { tok: Tok::Ident { name: text, quoted: true }, pos: start });
            pos = end + 1;
            continue;
        }
        return Err(lex(format!("unexpected character '{}'", c), start));
    }

    while indents.len() > 1 {
        indents.pop();
        toks.push(Token { tok: Tok::Dedent, pos: n });
    }
    toks.push(Token { tok: Tok::Eof, pos: n });
    // True or False starting a statement or an item, before =, is the name it
    // defines, and after . the field it names; elsewhere it is the value.
    for i in 0..toks.len() {
        let name = match &toks[i].tok {
            Tok::Kw(v) if v == "True" || v == "False" => v.clone(),
            _ => continue,
        };
        let starts_item = i == 0 || matches!(&toks[i - 1].tok, Tok::Newline | Tok::Indent | Tok::Dedent)
            || matches!(&toks[i - 1].tok, Tok::Sym(s) if ["[", ",", "{", ";"].contains(&s.as_str()));
        let field = i > 0 && toks[i - 1].is_sym(".") && toks[i - 1].pos + 1 == toks[i].pos;
        let before_eq = toks.get(i + 1).is_some_and(|t| t.is_sym("="));
        if (starts_item && before_eq) || field {
            toks[i].tok = Tok::Ident { name, quoted: false };
        }
    }
    Ok(toks)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(s: &str) -> Vec<Tok> {
        lex_source(s).unwrap().into_iter().map(|t| t.tok).collect()
    }
    #[test]
    fn layout_and_literals() {
        let t = kinds("f x =\n    x + 1.5e2\n");
        assert_eq!(t[4], Tok::Indent);
        assert_eq!(t[7], Tok::Float(150.0));
        assert_eq!(kinds("[1..3]")[2], Tok::Sym("..".into()));
        assert_eq!(kinds("0x1F")[0], Tok::Int(BigInt::from_i64(31)));
        assert_eq!(kinds("'\\n'")[0], Tok::Char('\n'));
        assert_eq!(kinds("[True = 1]")[1], Tok::Ident { name: "True".into(), quoted: false });
        assert!(lex_source("f =\n  x").is_err());
    }
}
