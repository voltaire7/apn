// apn --lint (src/lint.ts): a file's diagnostics, as an editor shows them:
// its parse error, else the house style's warnings (style.rs), and with
// --types its static check's error. Positions are lines and UTF-16 columns,
// as the language server's protocol counts them.

use crate::json::quote;

pub struct Diagnostic {
    pub start: (usize, usize),
    pub end: (usize, usize),
    // 1 an error, 2 a warning.
    pub severity: u8,
    pub code: String,
    pub message: String,
}

impl Diagnostic {
    // As the language server's protocol writes one.
    pub fn json(&self) -> String {
        format!("{{\"range\":{},\"severity\":{},\"source\":\"apn\",\"code\":{},\"message\":{}}}", range(self.start, self.end), self.severity, quote(&self.code), quote(&self.message))
    }
}
pub fn range(start: (usize, usize), end: (usize, usize)) -> String {
    format!("{{\"start\":{{\"line\":{},\"character\":{}}},\"end\":{{\"line\":{},\"character\":{}}}}}", start.0, start.1, end.0, end.1)
}

// A character index as a line and a UTF-16 column.
pub fn position(src: &[char], index: usize) -> (usize, usize) {
    let index = index.min(src.len());
    let line = src[..index].iter().filter(|c| **c == '\n').count();
    let start = src[..index].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1);
    (line, src[start..index].iter().map(|c| c.len_utf16()).sum())
}

// directory: where the source's imports are resolved from.
pub fn lint(source: &str, types: bool, directory: &std::path::Path) -> Vec<Diagnostic> {
    let src: Vec<char> = source.chars().collect();
    let tokens = crate::lexer::lex_source(source).unwrap_or_default();
    let failure = |e: &crate::error::Error, code: &str| {
        let start = e.pos.unwrap_or(0).min(src.len());
        let line_end = src[start..].iter().position(|c| *c == '\n').map_or(src.len(), |n| start + n);
        // (A parse error points at a token: its length.)
        let len = e.len.or_else(|| tokens.iter().find(|t| t.pos == start).map(crate::style::token_length)).unwrap_or(1);
        let end = line_end.min(start + len.max(1));
        Diagnostic { start: position(&src, start), end: position(&src, end), severity: 1, code: code.into(), message: e.message.clone() }
    };
    let program = match crate::parser::parse(source) {
        Ok(p) => p,
        Err(e) => {
            let code = if e.kind == crate::error::Kind::Lex { "lex" } else { "parse" };
            return vec![failure(&e, code)];
        }
    };
    let tree = crate::json::parse(&crate::dump::placed_program(&program)).unwrap_or(crate::json::Json::Arr(vec![]));
    let mut found = match crate::cli::new_engine() {
        Ok(mut engine) => crate::diagnostics::matches::run(&program.statements, &src, directory, &mut engine),
        Err(_) => vec![],
    };
    found.extend(crate::diagnostics::all(&tree, &src));
    let mut out: Vec<Diagnostic> = found.into_iter().map(|f| Diagnostic {
        start: position(&src, f.start),
        end: position(&src, f.end),
        severity: 2,
        code: f.code.into(),
        message: f.message,
    }).collect();
    out.extend(crate::style::findings(source).into_iter().map(|f| Diagnostic {
        start: position(&src, f.pos),
        end: position(&src, f.pos + f.len),
        severity: 2,
        code: "style".into(),
        message: match f.hint {
            Some(h) => format!("{} ({h})", f.message),
            None => f.message,
        },
    }));
    if types {
        let checked = crate::cli::new_engine().and_then(|mut engine| {
            engine.source_dir = directory.to_path_buf();
            engine.program_dir = directory.to_path_buf();
            engine.check_only(source)
        });
        if let Err(e) = checked {
            out.push(failure(&e, "type"));
        }
    }
    out
}

pub fn main(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let types = args.iter().any(|a| a == "--types");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--json" && *a != "--types").collect();
    if files.is_empty() {
        eprintln!("usage: apn --lint [--json] [--types] FILE.apn [...]");
        return 2;
    }
    let mut results = vec![];
    let mut failed = false;
    for file in files {
        let source = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                failed = true;
                let error = format!("NotFound: {e}");
                if !json {
                    eprintln!("{file}: {error}");
                }
                results.push(format!("{{\"file\":{},\"error\":{}}}", quote(file), quote(&error)));
                continue;
            }
        };
        let directory = std::path::Path::new(file).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
        let diagnostics = lint(&source, types, directory);
        failed |= diagnostics.iter().any(|d| d.severity == 1);
        if !json {
            for d in &diagnostics {
                println!("{file}:{}:{}: {}[{}]: {}", d.start.0 + 1, d.start.1 + 1, if d.severity == 1 { "error" } else { "warning" }, d.code, d.message);
            }
        }
        let shown: Vec<String> = diagnostics.iter().map(Diagnostic::json).collect();
        results.push(format!("{{\"file\":{},\"diagnostics\":[{}]}}", quote(file), shown.join(",")));
    }
    if json {
        println!("[{}]", results.join(","));
    }
    if failed { 1 } else { 0 }
}
