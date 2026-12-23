// Tolerant lexical colors: highlighting goes on while a
// document is incomplete. The REPL and the language server color with these
// tokens; their names form the LSP legend. Positions are characters.

pub const TOKEN_TYPES: [&str; 8] = ["number", "string", "comment", "keyword", "function", "type", "operator", "punctuation"];

// Catppuccin Frappé's color for each token type, on a dark terminal.
pub fn dark(kind: &str) -> &'static str {
    match kind {
        "number" => "#e5c890",
        "string" => "#a6d189",
        "comment" => "#737994",
        "keyword" => "#ca9ee6",
        "function" => "#8caaee",
        "type" => "#99d1db",
        "operator" => "#ef9f76",
        _ => "#838ba7",
    }
}

// Catppuccin Latte's color for each token type, on a light page.
pub fn light(kind: &str) -> &'static str {
    match kind {
        "number" => "#df8e1d",
        "string" => "#40a02b",
        "comment" => "#9ca0b0",
        "keyword" => "#8839ef",
        "function" => "#1e66f5",
        "type" => "#04a5e5",
        "operator" => "#fe640b",
        _ => "#8c8fa1",
    }
}

// A source as HTML: each token a span of class t-TYPE.
pub fn html(source: &str) -> String {
    let escape = |text: &[char]| text.iter().map(|c| match c {
        '&' => "&amp;".to_string(),
        '<' => "&lt;".to_string(),
        '>' => "&gt;".to_string(),
        c => c.to_string(),
    }).collect::<String>();
    let lines: Vec<Vec<char>> = source.split('\n').map(|l| l.chars().collect()).collect();
    let mut html = vec![String::new(); lines.len()];
    let mut ends = vec![0; lines.len()];
    for t in tokens(source, &mut vec![0]) {
        let line = &lines[t.line];
        let (start, end) = (t.start.min(line.len()), (t.start + t.length).min(line.len()));
        html[t.line] += &format!("{}<span class=\"t-{}\">{}</span>", escape(&line[ends[t.line].min(start)..start]), t.kind, escape(&line[start..end]));
        ends[t.line] = end;
    }
    lines.iter().enumerate().map(|(n, line)| format!("{}{}", html[n], escape(&line[ends[n].min(line.len())..]))).collect::<Vec<_>>().join("\n")
}

// A hex color as a truecolor escape.
pub fn ansi(hex: &str) -> String {
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
    format!("\x1b[38;2;{};{};{}m", part(1), part(3), part(5))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub kind: &'static str,
}

const KEYWORDS: [&str; 10] = ["import", "load", "do", "return", "else", "loop", "for", "while", "True", "False"];

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '\''
}

// A name is a function where it is applied: at the head of an application
// (after what starts an expression, a line's start, ( [ { , ; = or an
// operator), with an argument after it on its line. A name a statement or
// item defines is not applied.
fn applied(s: &[char], start: usize, end: usize) -> bool {
    if defined(s, start, end) {
        return false;
    }
    let mut before = start as isize - 1;
    // (A field, model.zone, is applied as the chain it ends is.)
    if before >= 0 && s[before as usize] == '.' {
        while before >= 0 && (word_char(s[before as usize]) || s[before as usize] == '.') {
            before -= 1;
        }
    }
    while before >= 0 && matches!(s[before as usize], ' ' | '\t') {
        before -= 1;
    }
    let p = if before < 0 { '\n' } else { s[before as usize] };
    let heads = p == '\n' || "([{,;=".contains(p) || "+-*/%^!<>$&|?\\`@~:".contains(p);
    let mut after = end;
    while after < s.len() && matches!(s[after], ' ' | '\t') {
        after += 1;
    }
    let n = s.get(after).copied().unwrap_or('\0');
    let next = s.get(after + 1).copied().unwrap_or(' ');
    // (A spaced - or ! against its operand passes a negated argument: f -1.)
    let negated = after > end && (n == '-' || n == '!') && !(next.is_whitespace() || ")]},;".contains(next));
    let argument = n.is_ascii_alphanumeric() || "_([{\"'".contains(n) && n != '\0' || n == '.' && next.is_ascii_digit() || negated;
    heads && argument
}

// Whether the name at start..end begins a statement or an item that
// defines it: an = follows within it, at its own level or its group's,
// outside strings, not part of another operator.
fn defined(s: &[char], start: usize, end: usize) -> bool {
    let mut before = start as isize - 1;
    while before >= 0 && matches!(s[before as usize], ' ' | '\t') {
        before -= 1;
    }
    if before >= 0 && !"\n([{,;".contains(s[before as usize]) {
        return false;
    }
    let (mut depth, mut later) = (0i32, false);
    let mut i = end;
    while i < s.len() && s[i] != '\n' {
        let c = s[i];
        if c == '"' || c == '\'' {
            i += 1;
            while i < s.len() && s[i] != c && s[i] != '\n' {
                if s[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
            if depth < 0 {
                depth = 0;
                later = false;
            }
        } else if depth == 0 && (c == '#' || c == '?') {
            return false;
        } else if depth == 0 && (c == ',' || c == ';') {
            later = true;
        } else if c == '=' && depth == 0 && !later && !(i > 0 && "=<>!:".contains(s[i - 1])) && !s.get(i + 1).is_some_and(|n| "=>".contains(*n)) {
            return true;
        }
        i += 1;
    }
    false
}

// A number's length at s[i..]: hex, binary, octal, or decimal with a
// fraction and exponent.
fn number_at(s: &[char], i: usize) -> usize {
    let at = |k: usize| s.get(i + k).copied().unwrap_or('\0');
    if at(0) == '0' && "xXbBoO".contains(at(1)) && at(1) != '\0' {
        let radix = match at(1) {
            'x' | 'X' => 16,
            'b' | 'B' => 2,
            _ => 8,
        };
        let mut k = 2;
        while at(k).is_digit(radix) {
            k += 1;
        }
        if k > 2 {
            return k;
        }
    }
    let mut k = 0;
    while at(k).is_ascii_digit() {
        k += 1;
    }
    if k > 0 {
        // (1. is a number, 1.. a range.)
        if at(k) == '.' && at(k + 1) != '.' {
            k += 1;
            while at(k).is_ascii_digit() {
                k += 1;
            }
        }
    } else if at(0) == '.' && at(1).is_ascii_digit() {
        k = 1;
        while at(k).is_ascii_digit() {
            k += 1;
        }
    } else {
        return 0;
    }
    if "eE".contains(at(k)) && at(k) != '\0' {
        let mut e = k + 1;
        if "+-".contains(at(e)) && at(e) != '\0' {
            e += 1;
        }
        if at(e).is_ascii_digit() {
            while at(e).is_ascii_digit() {
                e += 1;
            }
            k = e;
        }
    }
    k
}

// The tokens of a source; ternaries carries open ?: across calls, for text
// given a line at a time.
pub fn tokens(source: &str, ternaries: &mut Vec<usize>) -> Vec<Token> {
    let s: Vec<char> = source.chars().collect();
    let mut out = vec![];
    let (mut i, mut line, mut column) = (0, 0, 0);
    let mut take = |i: &mut usize, length: usize, kind: Option<&'static str>, out: &mut Vec<Token>| {
        let text: Vec<char> = s[*i..(*i + length).min(s.len())].to_vec();
        let mut start = column;
        let mut width = 0;
        for c in &text {
            if *c == '\n' {
                if let Some(kind) = kind {
                    if width > 0 {
                        out.push(Token { line, start, length: width, kind });
                    }
                }
                line += 1;
                column = 0;
                start = 0;
                width = 0;
            } else {
                column += 1;
                if *c != '\r' {
                    width += 1;
                }
            }
        }
        if let Some(kind) = kind {
            if width > 0 {
                out.push(Token { line, start, length: width, kind });
            }
        }
        *i += length;
    };
    while i < s.len() {
        let c = s[i];
        if c == '#' {
            let end = s[i..].iter().position(|x| *x == '\n').map(|p| i + p).unwrap_or(s.len());
            let n = end - i;
            take(&mut i, n, Some("comment"), &mut out);
            continue;
        }
        if c == '"' || c == '\'' {
            let mut end = i + 1;
            while end < s.len() {
                if s[end] == '\\' {
                    end += 2;
                    continue;
                }
                end += 1;
                if s[end - 1] == c {
                    break;
                }
            }
            let n = end.min(s.len()) - i;
            take(&mut i, n, Some("string"), &mut out);
            continue;
        }
        if c == '.' && s.get(i + 1) == Some(&'.') {
            take(&mut i, 2, Some("punctuation"), &mut out);
            continue;
        }
        let n = number_at(&s, i);
        if n > 0 {
            if c == '0' && s.get(i + 1).is_some_and(|x| "xXbBoO".contains(*x)) && n > 2 {
                take(&mut i, 1, Some("number"), &mut out);
                take(&mut i, 1, Some("operator"), &mut out);
                take(&mut i, n - 2, Some("number"), &mut out);
            } else {
                // (An exponent's e and sign are operators between digits.)
                let end = i + n;
                while i < end {
                    let ch = s[i];
                    if "eE+-".contains(ch) {
                        take(&mut i, 1, Some("operator"), &mut out);
                    } else {
                        let mut k = i;
                        while k < end && !"eE+-".contains(s[k]) {
                            k += 1;
                        }
                        let n = k - i;
                        take(&mut i, n, Some("number"), &mut out);
                    }
                }
            }
            if s.get(i) == Some(&'i') && !s.get(i + 1).is_some_and(|x| word_char(*x)) {
                take(&mut i, 1, Some("operator"), &mut out);
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut end = i;
            while end < s.len() && word_char(s[end]) {
                end += 1;
            }
            let word: String = s[i..end].iter().collect();
            let kind = if KEYWORDS.contains(&word.as_str()) {
                Some("keyword")
            } else if c.is_ascii_uppercase() {
                Some("type")
            } else if applied(&s, i, end) {
                Some("function")
            } else {
                None
            };
            let n = end - i;
            take(&mut i, n, kind, &mut out);
            continue;
        }
        if "([{".contains(c) {
            ternaries.push(0);
        }
        if ")]}".contains(c) && ternaries.len() > 1 {
            ternaries.pop();
        }
        if c == '?' {
            *ternaries.last_mut().unwrap() += 1;
        }
        if c == ':' && *ternaries.last().unwrap() > 0 {
            *ternaries.last_mut().unwrap() -= 1;
            take(&mut i, 1, Some("operator"), &mut out);
            continue;
        }
        if c == ';' || c == ',' {
            *ternaries.last_mut().unwrap() = 0;
        }
        // (A run of operator characters is one operator, as lexed.)
        let mut run = i;
        while run < s.len() && "!$%&*+-/<=>\\^|~:".contains(s[run]) {
            run += 1;
        }
        if run - i > 1 {
            let n = run - i;
            take(&mut i, n, Some("operator"), &mut out);
            continue;
        }
        let kind = if "+-*/%^!<>$&|?\\`@~".contains(c) {
            Some("operator")
        } else if "(){}[];,:.=".contains(c) {
            Some("punctuation")
        } else {
            None
        };
        take(&mut i, 1, kind, &mut out);
    }
    out
}

// One line of source colored for a terminal; ternaries carries open ?: from
// line to line.
pub fn line(text: &str, ternaries: &mut Vec<usize>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    for t in tokens(text, ternaries) {
        out.extend(&chars[at.min(chars.len())..t.start.min(chars.len())]);
        out.push_str(&ansi(dark(t.kind)));
        out.extend(&chars[t.start..(t.start + t.length).min(chars.len())]);
        out.push_str("\x1b[0m");
        at = t.start + t.length;
    }
    out.extend(&chars[at.min(chars.len())..]);
    out
}

#[cfg(test)]
mod tests {
    fn colors(source: &str) -> Vec<(String, &'static str)> {
        let lines: Vec<Vec<char>> = source.split('\n').map(|l| l.chars().collect()).collect();
        super::tokens(source, &mut vec![0]).into_iter().map(|t| (lines[t.line][t.start..t.start + t.length].iter().collect(), t.kind)).collect()
    }
    fn colored(source: &str, want: &[(&str, &str)]) {
        let found = colors(source);
        assert_eq!(found.iter().map(|(s, k)| (s.as_str(), *k)).collect::<Vec<_>>(), want, "{source}");
    }
    // Those of some texts, or the texts of a kind.
    fn of(source: &str, texts: &[&str]) -> Vec<(String, &'static str)> {
        colors(source).into_iter().filter(|(s, _)| texts.contains(&s.as_str())).collect()
    }
    fn applied(source: &str) -> Vec<String> {
        colors(source).into_iter().filter(|(_, k)| *k == "function").map(|(s, _)| s).collect()
    }

    #[test]
    fn a_numbers_marks_are_operators() {
        let (n, o, p) = ("number", "operator", "punctuation");
        colored("0xFF 0b10 0o77 2i 1e-3 -1 1/3 2@0", &[
            ("0", n), ("x", o), ("FF", n), ("0", n), ("b", o), ("10", n), ("0", n), ("o", o), ("77", n),
            ("2", n), ("i", o), ("1", n), ("e", o), ("-", o), ("3", n), ("-", o), ("1", n), ("1", n), ("/", o), ("3", n),
            ("2", n), ("@", o), ("0", n),
        ]);
        colored("2^3", &[("2", n), ("^", o), ("3", n)]);
        colored("[1..10] .1", &[("[", p), ("1", n), ("..", p), ("10", n), ("]", p), (".1", n)]);
    }
    #[test]
    fn a_ternarys_colon_is_an_operator() {
        let kinds = |s: &str| of(s, &[":", "::", "="]).into_iter().map(|(_, k)| k).collect::<Vec<_>>();
        assert_eq!(kinds("x = True ? [x : Int] : (1::[])"), ["punctuation", "punctuation", "operator", "operator"]);
        assert_eq!(kinds("True ? False ? 1 : 2 : 3"), ["operator", "operator"]);
    }
    #[test]
    fn a_name_is_a_function_where_it_is_applied() {
        colored("import print Some True \"hello\" # comment", &[
            ("import", "keyword"), ("Some", "type"), ("True", "keyword"), ("\"hello\"", "string"), ("# comment", "comment"),
        ]);
        colored("double' x = 'a'", &[("=", "punctuation"), ("'a'", "string")]);
        let words = ["load", "do", "return", "else", "loop", "for", "while"];
        colored(&words.join(" "), &words.map(|w| (w, "keyword")));
        for (source, names) in [
            ("map add1 [1,2]", "map"),
            ("map (add 1) [1,2]", "map add"),
            ("x = 5\nprint (sqrt x)\nfoldr map z xs", "print sqrt foldr"),
            ("wallis : Int -> Float\nwallis n = f n\nprint [a = g 1]\nh 1 == 2", "f print g h"),
            ("print [double x = x * 2, double 3]\n{ inc y = y + 1; inc 2 }", "print double inc"),
            ("[f x, g y] = [x, y]\nprint [[h 1, 2], k 3]\nz = map (add 1) xs", "print h k map add"),
            // (A - or ! against its operand passes it negated; a spaced one subtracts.)
            ("func -1\nf !b\ng -x\nx - 1", "func f g"),
            // (A field is applied where the chain it ends starts an application.)
            ("minute = to String (toMinute model.zone model.time)\nintrinsics.add 1 1\nprint (std.text.upper s)", "to toMinute add print upper"),
        ] {
            assert_eq!(applied(source).join(" "), names, "{source}");
        }
    }
    #[test]
    fn unfinished_code_is_colored() {
        colored("[\"😀\nhello", &[("[", "punctuation"), ("\"😀", "string"), ("hello", "string")]);
    }
}
