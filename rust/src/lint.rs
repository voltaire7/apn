// apn --lint: a file's diagnostics, as an editor shows them:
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
        // (One in a file this imports is shown at the start, naming its place.)
        let elsewhere = e.src.as_ref().and_then(|s| Some((s, s.file.as_ref()?.file_name()?)));
        let message = match (elsewhere, e.pos) {
            (Some((s, file)), Some(pos)) => format!("{} (in {}, line {})", e.message, file.to_string_lossy(), 1 + s.text.chars().take(pos).filter(|c| *c == '\n').count()),
            _ => e.message.clone(),
        };
        let start = e.pos.filter(|_| elsewhere.is_none()).unwrap_or(0).min(src.len());
        let line_end = src[start..].iter().position(|c| *c == '\n').map_or(src.len(), |n| start + n);
        // (A parse error points at a token: its length.)
        let len = e.len.or_else(|| tokens.iter().find(|t| t.pos == start).map(crate::style::token_length)).unwrap_or(1);
        let end = line_end.min(start + len.max(1));
        Diagnostic { start: position(&src, start), end: position(&src, end), severity: 1, code: code.into(), message }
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
            // A file linted alone may be a module of a program further up,
            // so its imports search every parent folder.
            engine.source_dir = directory.to_path_buf();
            engine.program_dir = std::path::PathBuf::from("/");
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

#[cfg(test)]
mod tests {
    use super::*;
    fn here() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }
    fn found(source: &str) -> Vec<Diagnostic> {
        lint(source, false, &here())
    }
    // The diagnostics of one code: their line, column and message.
    fn of(source: &str, code: &str) -> Vec<(usize, usize, String)> {
        found(source).into_iter().filter(|d| d.code == code).map(|d| (d.start.0, d.start.1, d.message)).collect()
    }
    fn messages(source: &str, code: &str) -> Vec<String> {
        of(source, code).into_iter().map(|d| d.2).collect()
    }
    const UNUSED_Y: &str = "'y' is never used; write _ to discard it";

    // Real layout and syntax errors, without running the program.
    #[test]
    fn syntax_and_layout() {
        assert!(found("print \"do not execute\"\nx = x\nload \"missing-file\"\n").is_empty());
        assert_eq!(found("foo =")[0].code, "parse");
        assert_eq!(found("f = {\n  1\n}")[0].code, "lex");
        assert_eq!(found("x = `add")[0].start, (0, 4));
    }
    // Unused parameters warn; _ and _-prefixed names discard.
    #[test]
    fn unused_parameters() {
        assert_eq!(of("f x y = x", "unused"), vec![(0, 4, UNUSED_Y.to_string())]);
        assert!(of("f x _ = x\ng _y = 1", "unused").is_empty());
        assert_eq!(messages("return x = MkCounter (s -> [1,s])", "unused"), vec!["'x' is never used; write _ to discard it"]);
        assert!(of("xs = [0,0]\ni = 0\nxs i = 1\nSome v = Some 1", "unused").is_empty());
        // (A field update reads the record and binds no new names.)
        assert!(of("f model t = {\n    model.time = t\n    model.[width,height] = [t,t]\n    model\n}", "unused").is_empty());
        assert_eq!(of("copy n (xs : Vect n Int) = xs\nk = x, y -> x", "unused"), vec![(1, 7, UNUSED_Y.to_string())]);
        // (A lambda where a type is expected is a function type, not code.)
        assert!(of("f (g : a -> b) = g\nt = ((a -> b) -> List a -> List b) == typeOf map\nu = isType (a -> b) 5\nv = (a -> b).(x -> x)\nC a = | MkC (a -> b)", "unused").is_empty());
        assert!(found("handlers = [\n    Some y -> print y\n    None -> []\n]").is_empty());
        // ((t x) binds t as well; (_ x) discards it.)
        assert_eq!(messages("f (x : t) = x\ng (x : _) = x", "unused"), vec!["'t' is never used; write _ to discard it"]);
        // (name k = v on a parameter assigns an item; on another name it defines a function.)
        assert!(of("put k v xs = { xs k = v; xs }", "unused").is_empty());
        assert_eq!(messages("f x = { g k = 1; x }", "unused"), vec!["'k' is never used; write _ to discard it"]);
        // (A name a typed pattern's type binds is a parameter too; repeating it is a use.)
        let a = "'a' is never used; write _ to discard it".to_string();
        assert_eq!(messages("first (x::_ : List a) = x\ng (_ : Vect n a) = n", "unused"), vec![a.clone(), a.clone()]);
        assert!(of("h (_ : Vect n a) (_ : Vect n a) = n\nk (x::_ : List _) = x\ncopy n (xs : Vect n Int) = xs", "unused").is_empty());
        assert!(of("f (xs : Vect n a) (ys : Vect m a) = [n,m,xs,ys]\ng = (xs : Vect n a) -> (ys : Vect m a) -> [n,m,xs,ys]", "unused").is_empty());
        assert_eq!(messages("f (xs : Vect n a) = [n,xs]", "unused"), vec![a]);
        // (A name bound twice compares the two.)
        assert_eq!(messages("f x x = 1\ng (k : a) (m : HashMap a b) = [k,m]", "unused"), vec!["'b' is never used; write _ to discard it"]);
        // (A function type uses its input.)
        assert!(of("f (g : a -> b) = g\nh t k : Int = k : t -> Int", "unused").is_empty());
    }
    // A literal zero divisor warns, except IEEE division with a Float on either side.
    #[test]
    fn zero_divisors() {
        let zero = |s: &str| found(s).into_iter().filter(|d| d.code == "zeroDivisor").map(|d| (d.start.0, d.start.1, d.end.1)).collect::<Vec<_>>();
        assert_eq!(zero("a = 1 / 0\nb = (/ 0)\nc = quotient 7 -0\nd = 7 % 0.0\ne = modulo 7 0"), vec![(0, 8, 9), (1, 7, 8), (2, 15, 17), (3, 8, 11), (4, 13, 14)]);
        assert!(zero("a = 1.0 / 0\nb = 1 / 0.0\nc = 1 / x\nd = safeDiv 1 0").is_empty());
    }
    // Recursion with no smaller argument where the call is certainly evaluated.
    #[test]
    fn calls_that_cannot_shrink() {
        let endless = |s: &str| found(s).into_iter().filter(|d| d.code == "termination").map(|d| d.start.0).collect::<Vec<_>>();
        assert_eq!(endless("loop x = loop x\nup n = up (n + 1)\nspin n = n > 0 ? spin n : 0\ncount n = 1 + count n"), vec![0, 1, 2, 3]);
        let fine = ["down 0 = 0", "down n = down (n - 1)", "len [] = 0", "len (_::xs) = 1 + len xs", "nats n = n :: nats (n + 1)",
            "fact Z = 1", "fact (S k) = (k + 1) * fact k", "rest xs = null xs ? 0 : rest (tail xs)",
            "act n = {", "    print n", "    act (n + 1)", "}", "xs = [1,2]", "xs 0 = xs 1", "f g = x -> f g x",
            "body (Lambda p b) = body b"].join("\n");
        assert!(endless(&fine).is_empty());
    }
    // Positions are UTF-16 and stay within the document.
    #[test]
    fn positions() {
        let chars: Vec<char> = "\"😀\"\nfoo".chars().collect();
        assert_eq!(position(&chars, 6), (1, 2));
        let error = &found("\"😀\"\nfoo =")[0];
        assert_eq!((error.start.0, error.end.0), (1, 1));
        assert!(error.end.1 <= 5, "range beyond the end");
    }
    // Type diagnostics, asked for, check a file as a run does, imports included.
    #[test]
    fn types_check_imports_as_a_run_does() {
        for file in ["examples/standard-library.apn", "examples/p5js/snake.apn", "examples/packages/shapes/solid/box.apn"] {
            let path = here().join(file);
            let source = std::fs::read_to_string(&path).unwrap();
            let types: Vec<String> = lint(&source, true, path.parent().unwrap()).into_iter().filter(|d| d.code == "type").map(|d| d.message).collect();
            assert!(types.is_empty(), "{file}: {types:?}");
        }
        let source = "f (x : Int) = x\nf \"bad\"";
        assert_eq!(lint(source, false, &here()).iter().filter(|d| d.code == "type").count(), 0);
        assert_eq!(lint(source, true, &here()).iter().filter(|d| d.code == "type").count(), 1);
    }
    // A value a declared type refuses is a type error where the value is
    // written, in a definition and a record's field alike.
    #[test]
    fn declared_types_place_their_errors() {
        let place = |s: &str| lint(s, true, &here()).into_iter().find(|d| d.code == "type").map(|d| (d.start, d.end));
        assert_eq!(place("print 1\nx : Int = \"a\""), Some(((1, 10), (1, 13))));
        assert_eq!(place("r = [x : Int = \"a\"]\nprint r.x"), Some(((0, 15), (0, 18))));
    }
    // An alternative that never runs.
    #[test]
    fn unreachable_alternatives() {
        let unreachable = |s: &str| found(s).into_iter().filter(|d| d.code == "unreachable-clause").map(|d| d.start.0).collect::<Vec<_>>();
        // (Clauses are tried most specific first: one after a clause taking any argument still runs.)
        assert!(unreachable("f xs = 0\nf [a,b] = a + b\ng x = 0\ng (x :: _) = x\nk x = 0\nk y = 9").is_empty());
        assert!(unreachable("std <- import \"std\"; [..] = std.option\nm _ = 0\nm (Some y) = y").is_empty());
        // (A match's alternative an earlier one takes every value of never runs.)
        assert_eq!(unreachable("v = 3 ~ [\n    x -> 0\n    [a] -> 5\n    y -> 1\n]"), vec![3]);
        assert_eq!(found("v = 3 ~ [\n    x -> 0\n    y -> 1\n]")[0].message, "This alternative never runs: an earlier one takes every value it does.");
        assert!(unreachable("v = 3 ~ [\n    x -> 0\n    1 -> 5\n]").is_empty());
        assert!(unreachable("v = 3 ~ [\n    x | x > 0 -> 0\n    y -> 1\n]").is_empty());
    }
    // The constructors of the modules and files a program opens.
    #[test]
    fn constructors_of_opened_modules() {
        let cards = here().join("tests/fixtures/lint");
        let missing = |s: &str| lint(s, false, &cards).into_iter().filter(|d| d.code == "non-exhaustive-match").count();
        assert_eq!(missing("cards <- import \"cards\"\n[..] = [cards]\nv = Hearts ~ [Hearts -> 1]"), 1);
        assert_eq!(missing("c <- load \"cards\"\n[..] = c\nv = Hearts ~ [Hearts -> 1]"), 1);
        assert_eq!(missing("load \"cards\"\nv = Hearts ~ [Hearts -> 1]"), 0);
        assert_eq!(missing("opt <- import \"std/option\"\n[..] = [opt]\nf = Some 1 ~ [Some x -> x]"), 1);
        assert_eq!(missing("opt <- import \"std/option\"\nf = Some 1 ~ [Some x -> x]"), 0);
    }
}
