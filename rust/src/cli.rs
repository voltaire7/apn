// The command line: its options, running a file (checked first), checking
// files alone, and a failure shown with its place.

use crate::engine::Engine;
use crate::error::{Error, Kind};
use std::io::IsTerminal;

pub const VERSION: &str = "1.1.0";

pub const HELP: &str = "Usage:
  apn                             Start the REPL
  apn FILE.apn [ARGS...]           Run a file; remaining arguments go to getArgs
  apn --check FILE.apn [...]       Check types without running code
  apn --lint [--json] [--types] FILE.apn [...]
                                  Lint source without running code
  apn --html SOURCE.apn [OUTPUT.html]
                                  Build a browser app (default: app.html)
  apn --site FOLDER OUTPUT        Build FOLDER's index.apn as OUTPUT/index.html and
                                  an editor running its other examples (editor.html)
  apn --lsp                       Start the language server over stdio
  apn --version                   Show the version
  apn --help, -h                   Show this help
  apn --no-prelude ...            Any of the above without the prelude: only
                                  intrinsics.* and what the program defines
  apn --sk ...                    Any of the above running each function as its tree
                                  of S and K (docs/lambda.md) rather than a closure
  apn --check-budget=N ...        Let the checker evaluate N steps per statement
                                  (default 2000000) before leaving a value to the run;
                                  none lifts the limit (checking then may not finish)

Files and REPL submissions are statically checked by default.
Use -- before a filename beginning with '-'. Options after FILE.apn are
script arguments, not APN options. Type :help inside the REPL for language help.
The apn launcher also accepts --allow-ffi[=PATH,...] as its first argument.";

pub struct Options {
    pub args: Vec<String>,
    pub literal_file: bool,
    pub no_prelude: bool,
    pub trees: bool,
    // Steps per value; None for the default, Some(None) for no limit.
    pub check_budget: Option<Option<u64>>,
}

// The options, validated without reading the arguments a script is given.
pub fn read_options(input: &[String]) -> Result<Options, String> {
    // (--no-prelude, --sk and --check-budget=N come first, each once, in any order.)
    let mut leading: Vec<(String, Option<String>)> = vec![];
    let mut rest: &[String] = input;
    while let Some(first) = rest.first() {
        let (flag, value) = match first.split_once('=') {
            Some((f, v)) => (f.to_string(), Some(v.to_string())),
            None => (first.clone(), None),
        };
        if !["--no-prelude", "--sk", "--check-budget"].contains(&flag.as_str()) || leading.iter().any(|(f, _)| *f == flag) || (flag == "--check-budget") != value.is_some() {
            break;
        }
        leading.push((flag, value));
        rest = &rest[1..];
    }
    let check_budget = match leading.iter().find(|(f, _)| f == "--check-budget").and_then(|(_, v)| v.clone()) {
        None => None,
        Some(v) if v == "none" => Some(None),
        Some(v) => match v.parse::<u64>() {
            Ok(n) if n > 0 && !v.starts_with('0') => Some(Some(n)),
            _ => return Err("--check-budget takes a number of steps or none (--check-budget=1000000)".into()),
        },
    };
    let has = |f: &str| leading.iter().any(|(g, _)| g == f);
    let (no_prelude, trees) = (has("--no-prelude"), has("--sk"));
    let mut args: Vec<String> = rest.to_vec();
    let mut literal_file = false;
    if args.first().map(String::as_str) == Some("--") {
        if args.len() == 1 {
            return Err("expected a filename after '--'".into());
        }
        args.remove(0);
        literal_file = true;
    } else if let Some(first) = args.first().cloned().filter(|f| f.starts_with('-')) {
        if ["--no-prelude", "--sk"].contains(&first.as_str()) || first.starts_with("--check-budget") {
            return Err(format!("{} is given once, before the rest", first.split('=').next().unwrap_or(&first)));
        }
        if ["--help", "-h", "--lsp", "--version"].contains(&first.as_str()) {
            if args.len() > 1 {
                return Err(format!("{first} does not accept arguments"));
            }
        } else if ["--check", "--lint", "--html", "--site"].contains(&first.as_str()) {
            if let Some(bad) = args[1..].iter().find(|a| a.starts_with('-') && !(first == "--lint" && ["--json", "--types"].contains(&a.as_str()))) {
                return Err(format!("unknown option '{bad}'"));
            }
        } else {
            return Err(format!("unknown option '{first}'"));
        }
    }
    Ok(Options { args, literal_file, no_prelude, trees, check_budget })
}

// The command line's exit code.
pub fn main(input: &[String]) -> i32 {
    let options = match read_options(input) {
        Ok(o) => o,
        Err(message) => {
            let label = if std::io::stderr().is_terminal() { "\x1b[1;31merror:\x1b[0m" } else { "error:" };
            eprintln!("{label} {message}");
            return 2;
        }
    };
    PRELUDE.store(!options.no_prelude, std::sync::atomic::Ordering::Relaxed);
    TREES.store(options.trees, std::sync::atomic::Ordering::Relaxed);
    if let Some(steps) = options.check_budget {
        crate::engine::CHECK_BUDGET.store(steps.unwrap_or(u64::MAX), std::sync::atomic::Ordering::Relaxed);
    }
    let args = &options.args;
    let first = if options.literal_file { None } else { args.first().map(String::as_str) };
    match first {
        Some("--help") | Some("-h") => {
            println!("{HELP}");
            0
        }
        Some("--version") => {
            println!("apn {VERSION}");
            0
        }
        Some("--check") => check_files(&args[1..]),
        Some("--html") => build(args, "usage: apn --html SOURCE.apn [OUTPUT.html]", |a| {
            let output = a.get(2).map(String::as_str).unwrap_or("app.html");
            crate::page::build_html(std::path::Path::new(&a[1]), std::path::Path::new(output)).map(|()| format!("Built {output}"))
        }),
        Some("--site") => build(args, "usage: apn --site FOLDER OUTPUT", |a| {
            let output = a.get(2).ok_or_else(|| "usage: apn --site FOLDER OUTPUT".to_string())?;
            crate::page::build_site(std::path::Path::new(&a[1]), std::path::Path::new(output)).map(|()| format!("Built {}/index.html and editor.html", output.trim_end_matches('/')))
        }),
        Some("--lint") => crate::lint::main(&args[1..]),
        Some("--lsp") => crate::lsp::main(),
        _ if args.is_empty() => crate::repl::main(),
        _ => run_file(&args[0], &args[1..]),
    }
}

// A browser build: its usage when the arguments do not fit, else what it built.
fn build(args: &[String], usage: &str, run: impl Fn(&[String]) -> Result<String, String>) -> i32 {
    if args.len() < 2 || args.len() > 3 {
        eprintln!("{usage}");
        return 1;
    }
    match run(args) {
        Ok(done) => {
            println!("{done}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

// What a failed read of a file says.
fn read_failure(file: &str, e: &std::io::Error) -> String {
    let reason = match e.kind() {
        std::io::ErrorKind::NotFound => "file not found".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::IsADirectory => "is a directory".to_string(),
        _ => e.to_string(),
    };
    format!("error: cannot read {}: {}", crate::json::quote(file), reason)
}

// Whether engines have the prelude (not with --no-prelude).
pub static PRELUDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
// Whether functions run as their trees of S and K (--sk).
pub static TREES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn new_engine() -> Result<Engine, Error> {
    let mut engine = Engine::with_prelude(true, PRELUDE.load(std::sync::atomic::Ordering::Relaxed))?;
    engine.sk = TREES.load(std::sync::atomic::Ordering::Relaxed);
    Ok(engine)
}

fn engine_for(file: &str) -> Result<Engine, Error> {
    let mut engine = new_engine()?;
    let dir = std::path::Path::new(file).parent().map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
    engine.source_dir = dir.clone();
    engine.program_dir = dir;
    Ok(engine)
}

fn run_file(file: &str, args: &[String]) -> i32 {
    let source = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", read_failure(file, &e));
            return 1;
        }
    };
    let color = std::io::stderr().is_terminal();
    let mut engine = match engine_for(file) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}", format_error(&e, None, color));
            return 1;
        }
    };
    engine.echo = true;
    engine.file = true;
    engine.interactive = Some(crate::repl::session);
    engine.args = args.to_vec();
    match engine.run(&source) {
        Ok(_) => 0,
        Err(e) => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            eprintln!("{}", format_error(&e, Some(&source), color));
            1
        }
    }
}

fn check_files(files: &[String]) -> i32 {
    if files.is_empty() {
        eprintln!("usage: apn --check FILE.apn [...]");
        return 2;
    }
    let color = std::io::stderr().is_terminal();
    let mut failed = false;
    for file in files {
        let source = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                failed = true;
                eprintln!("{}", read_failure(file, &e));
                continue;
            }
        };
        match engine_for(file).and_then(|mut e| e.check_only(&source)) {
            Ok(()) => println!("{file}: checked"),
            Err(e) => {
                failed = true;
                eprintln!("{}", format_error(&e, Some(&source), color));
            }
        }
    }
    if failed {
        1
    } else {
        0
    }
}

// A failure as apn shows it: its kind and message, its hint, and the lines around its place, a caret under
// it; colored for a terminal.
pub fn format_error(e: &Error, source: Option<&str>, color: bool) -> String {
    let paint = |code: &str, s: &str| if color { format!("{code}{s}\x1b[0m") } else { s.to_string() };
    let (red, dim, yellow, green) = ("\x1b[1m\x1b[38;2;231;130;132m", "\x1b[2m", "\x1b[38;2;229;200;144m", "\x1b[38;2;166;209;137m");
    let head = match e.kind {
        Kind::Runtime | Kind::Unknown => "runtime error",
        Kind::Type => "type error",
        Kind::Parse | Kind::Lex => "parse error",
    };
    let mut out = vec![format!("{}{}", paint(red, &format!("{head}: ")), e.message)];
    if let Some(h) = &e.hint {
        out.push(format!("{}{}", paint(dim, "  hint: "), paint(yellow, h)));
    }
    if let (Some(pos), Some(src)) = (e.pos, e.src.as_ref().map(|s| &*s.text).or(source)) {
        let chars: Vec<char> = src.chars().collect();
        let (mut line, mut start) = (1, 0);
        for (i, c) in chars.iter().enumerate().take(pos) {
            if *c == '\n' {
                line += 1;
                start = i + 1;
            }
        }
        let col = pos - start + 1;
        let lines: Vec<&str> = src.split('\n').collect();
        let gutter = (line + 1).min(lines.len()).to_string().len();
        // (The code quoted is highlighted as code.)
        let show = |n: usize| {
            let text = lines[n - 1].trim_end_matches('\r');
            let code = if color { crate::highlight::line(text, &mut vec![0]) } else { text.to_string() };
            format!("{}{}", paint(dim, &format!("{:>gutter$} | ", n)), code)
        };
        // (The file, where it is not the program's own, as from here.)
        let file = e.src.as_ref().and_then(|s| s.file.as_ref()).map_or(String::new(), |f| {
            let here = std::env::current_dir().unwrap_or_default();
            format!("{}, ", f.strip_prefix(&here).unwrap_or(f).display())
        });
        out.push(paint(dim, &format!("  --> {file}line {line}, column {col}")));
        if line >= 2 {
            out.push(show(line - 1));
        }
        if line <= lines.len() {
            out.push(show(line));
        }
        // (A place spanning lines is marked to the end of its first.)
        let rest = lines.get(line - 1).map(|l| l.chars().count() + 1).unwrap_or(col).saturating_sub(col).max(1);
        let caret = format!("{}{}", " ".repeat(col.saturating_sub(1)), "^".repeat(e.len.unwrap_or(1).clamp(1, rest)));
        out.push(format!("{}{}", paint(dim, &format!("{} | ", " ".repeat(gutter))), paint(green, &caret)));
        if line < lines.len() {
            out.push(show(line + 1));
        }
    }
    out.join("\n")
}
