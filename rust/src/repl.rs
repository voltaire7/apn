// The REPL (docs/repl.md): each input a statement, run as a
// file's are, its value echoed unless it binds, prints, is a module or is an
// action's empty result. Piped input gets this line loop; a terminal, the
// line editor (editor.rs).

use crate::ast::{is_use, Expr, TopLevel};
use crate::engine::Engine;
use crate::error::Error;
use crate::value::Value;
use std::io::{IsTerminal, Write};

pub const HELP: &str = include_str!("repl-help.txt");

// Whether a parse error means the input is still incomplete.
fn incomplete(message: &str) -> bool {
    ["'EOF'", "end of file", "unterminated", "expected '->'", "expected an expression after", "unexpected 'newline'", "unexpected 'indent'", "unexpected 'dedent'"].iter().any(|m| message.contains(m))
}

// Whether a chunk's last statement echoes nothing: a binding, or a call of
// print, debug or emit, which shows its own output.
fn silent(source: &str) -> bool {
    let Ok(program) = crate::parser::parse(source) else { return false };
    match program.statements.last() {
        Some(TopLevel::Expr(e)) => {
            if is_use(e).is_some() {
                return true;
            }
            let mut e = e.clone();
            loop {
                match &*e.clone() {
                    Expr::App { f, .. } if matches!(&**f, Expr::Var(n) if matches!(&**n, "print" | "debug" | "emit")) => return true,
                    Expr::Pipe { f, .. } => {
                        if matches!(&**f, Expr::Var(n) if matches!(&**n, "print" | "debug" | "emit")) {
                            return true;
                        }
                        e = f.clone();
                    }
                    _ => return false,
                }
            }
        }
        Some(_) => true,
        None => true,
    }
}

// A chunk run: its value's text, or None where it echoes nothing.
pub fn run_chunk(engine: &mut Engine, source: &str) -> Result<Option<String>, Error> {
    let quiet = silent(source);
    let v = engine.run(source)?;
    if quiet || engine.is_module(&v) {
        return Ok(None);
    }
    let v = engine.force(&v)?;
    if engine.ran_action && matches!(&*v, Value::Nil) {
        return Ok(None);
    }
    crate::show::render(engine, &v, false).map(Some)
}

pub fn main() -> i32 {
    println!("APN interpreter v{}", crate::cli::VERSION);
    println!("Applicative Polish Notation — lazy, statically checked with inference and Dynamic boundaries.");
    if std::io::stdin().is_terminal() {
        println!(":help :quit  |  Up/Down history  |  Tab complete/indent  |  Ctrl+C/D quit");
    } else {
        println!("Commands: :help :quit\n");
    }
    let mut engine = match crate::cli::new_engine() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}", crate::cli::format_error(&e, None, false));
            return 1;
        }
    };
    engine.echo = true;
    engine.interactive = Some(session);
    session(&mut engine);
    0
}

// A session on the engine's scope: it returns when the input ends or on
// :quit.
pub fn session(engine: &mut Engine) {
    let file = std::mem::replace(&mut engine.file, false);
    if std::io::stdin().is_terminal() {
        crate::editor::session(engine);
        engine.file = file;
        return;
    }
    let color = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let prompt = ">>> ";
    let mut out = std::io::stdout();
    let _ = write!(out, "{prompt}");
    let _ = out.flush();
    let mut pending = String::new();
    // (Line by line, a program's readLine taking the one after it.)
    loop {
        let mut line = String::new();
        if !matches!(std::io::stdin().read_line(&mut line), Ok(n) if n > 0) {
            break;
        }
        let line = line.trim_end();
        if line.is_empty() && pending.is_empty() {
            let _ = write!(out, "{prompt}");
            let _ = out.flush();
            continue;
        }
        if pending.is_empty() && matches!(line, ":quit" | ":q") {
            println!("bye");
            engine.file = file;
            return;
        }
        if pending.is_empty() && matches!(line, ":help" | ":h") {
            print!("{HELP}");
            let _ = write!(out, "{prompt}");
            let _ = out.flush();
            continue;
        }
        pending = if pending.is_empty() { line.to_string() } else { format!("{pending}\n{line}") };
        // (A chunk the parser finds unfinished waits for more lines.)
        match run_chunk(engine, &pending) {
            Ok(Some(text)) => println!("{text}"),
            Ok(None) => {}
            Err(e) if matches!(e.kind, crate::error::Kind::Parse | crate::error::Kind::Lex) && incomplete(&e.message) => {
                let _ = write!(out, "... ");
                let _ = out.flush();
                continue;
            }
            Err(e) => {
                let _ = out.flush();
                println!("{}", crate::cli::format_error(&e, Some(&pending), color));
            }
        }
        pending.clear();
        let _ = write!(out, "{prompt}");
        let _ = out.flush();
    }
    println!();
    engine.file = file;
}
