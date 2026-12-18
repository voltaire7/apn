// compile entry opts (docs/runtime-compilation.md): an executable that runs
// entry, built by cargo: this crate, the interpreter, with a snapshot of the
// program. The snapshot holds the program's source (each run that
// succeeded), the files it reads (the standard library and its folder, as a
// browser page bundles them), what each x <- m at its top gave, each cell's
// contents, and the entry as written. The executable runs the definitions
// again, which give the values they gave (only actions have effects), binds
// what the actions gave instead of running them, puts the cells' contents
// back, and runs the entry with its own arguments.
//
// What an action gave travels as data, written as the expression that makes
// it. One holding a function or an action (a module, std <- import "std")
// is no data: its statement runs again in the executable. One that cannot
// be written (an endless list, a C pointer, a cell inside it) is an error
// where the executable uses it, not when compile runs.

use crate::ast::{TopLevel, E};
use crate::engine::Engine;
use crate::error::{runtime, Result};
use crate::json::{self, Json};
use crate::value::*;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

// How many steps writing one value may take: an endless list stops there.
const CAPTURE_STEPS: u64 = 1_000_000;

// Why a value is no data.
enum Unfit {
    // A function or an action is in it: its statement runs again.
    Code,
    // It cannot be written: using it in the executable fails, saying why.
    Other(String),
}

// A snapshot's expression read back.
pub fn data_expression(text: &str) -> Result<E> {
    let program = crate::parser::parse(text)?;
    match program.statements.into_iter().next() {
        Some(TopLevel::Expr(e)) => Ok(e),
        _ => Err(runtime("a snapshot this runtime cannot read")),
    }
}

// The expression that makes v, when v is data.
fn source_of(e: &mut Engine, v: &V, depth: usize) -> std::result::Result<String, Unfit> {
    if depth > 10_000 {
        return Err(Unfit::Other("a value nested too deeply to write".into()));
    }
    let x = e.force(v).map_err(|err| Unfit::Other(format!("a value that does not compute ({})", err.message)))?;
    let render = |e: &mut Engine, x: &V| crate::show::render(e, x, false).map_err(|err| Unfit::Other(err.message));
    Ok(match &*x {
        Value::Num(_, t) => {
            let text = render(e, &x)?;
            match t {
                Some(t) => format!("({text} : {t})"),
                None => format!("({text})"),
            }
        }
        Value::Bool(_) | Value::Char(_) | Value::Str(..) => render(e, &x)?,
        Value::Type(_) => format!("({})", render(e, &x)?),
        Value::Nil => "[]".into(),
        Value::Cons(..) => {
            let items = e.elements(&x).map_err(|err| Unfit::Other(if err.message.contains("budget") { "an endless or unfinished list".into() } else { err.message }))?;
            let mut out = vec![];
            for item in items {
                out.push(source_of(e, &item, depth + 1)?);
            }
            format!("[{}]", out.join(", "))
        }
        Value::Record(fields) => {
            let mut out = vec![];
            for (k, f) in fields.clone() {
                out.push(format!("{} = {}", crate::show::key_source(&k), source_of(e, &f, depth + 1)?));
            }
            format!("[{}]", out.join(", "))
        }
        // (A named value is its base ascribed: (5 : Count).)
        Value::Variant { fields, family: Some(f), .. } if f.base.is_some() && fields.len() == 1 => format!("({} : {})", source_of(e, &fields[0], depth + 1)?, f.name),
        Value::Variant { tag, fields, .. } => {
            let mut out = vec![tag.to_string()];
            for f in fields.clone() {
                out.push(source_of(e, &f, depth + 1)?);
            }
            if out.len() == 1 { out.remove(0) } else { format!("({})", out.join(" ")) }
        }
        Value::Map(pairs) => {
            let mut out = vec![];
            for (k, w) in pairs.clone() {
                out.push(format!("[{}, {}]", source_of(e, &k, depth + 1)?, source_of(e, &w, depth + 1)?));
            }
            format!("([{}] : HashMap _ _)", out.join(", "))
        }
        Value::Range(..) => return Err(Unfit::Other("an endless list".into())),
        Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) | Value::Io(_) | Value::Pending(_) => return Err(Unfit::Code),
        Value::Mutable(_) => return Err(Unfit::Other("a Mutable cell inside a value".into())),
        Value::Pointer(_) => return Err(Unfit::Other("a C pointer".into())),
        Value::Thunk(..) => return Err(Unfit::Other("a value that does not compute".into())),
    })
}

// A value written as data (Ok), its reason as a failure the executable
// raises (Err), or None when it holds code.
fn recorded(e: &mut Engine, name: &str, v: &V) -> Option<std::result::Result<String, String>> {
    match e.with_steps(CAPTURE_STEPS, |e| source_of(e, v, 0)) {
        Ok(text) => Some(Ok(text)),
        Err(Unfit::Code) => None,
        Err(Unfit::Other(why)) => Some(Err(format!("{name} cannot travel to the executable: it is {why}"))),
    }
}

// A value as far as it is computed, without computing more.
fn computed(v: &V) -> Option<V> {
    let mut v = v.clone();
    for _ in 0..64 {
        let next = match &*v {
            Value::Thunk(cell, _) => match &*cell.borrow() {
                Thunk::Done(x) => x.clone(),
                _ => return None,
            },
            _ => return Some(v),
        };
        v = next;
    }
    None
}

// The cells a computed value holds, through its record fields, with their
// paths from the name.
fn cells(v: &V, path: Vec<String>, out: &mut Vec<(Vec<String>, V)>) {
    let Some(x) = computed(v) else { return };
    match &*x {
        Value::Mutable(cell) => out.push((path, cell.borrow().clone())),
        Value::Record(fields) => {
            for (k, f) in fields {
                let mut p = path.clone();
                p.push(k.to_string());
                cells(f, p, out);
            }
        }
        _ => {}
    }
}

fn outcome(r: &std::result::Result<String, String>) -> Json {
    let mut m = BTreeMap::new();
    match r {
        Ok(text) => m.insert("value".into(), Json::Str(text.clone())),
        Err(why) => m.insert("unfit".into(), Json::Str(why.clone())),
    };
    Json::Obj(m)
}

// The snapshot of the program e ran, entry the value compile was given.
fn snapshot(e: &mut Engine, entry: &V) -> Result<String> {
    let scope = e.program_scope();
    let mut eager = vec![];
    let mut names = vec![];
    for source in e.sources.clone() {
        let Ok(program) = crate::parser::parse(&source) else { continue };
        for s in &program.statements {
            match s {
                TopLevel::Def { name, .. } => names.push(name.clone()),
                TopLevel::PatDef { pattern, eager: is_eager, .. } => {
                    let bound = crate::ast::pattern_names(pattern);
                    if *is_eager {
                        eager.extend(bound.iter().cloned());
                    }
                    names.extend(bound);
                }
                _ => {}
            }
        }
    }
    let mut kept = BTreeMap::new();
    for n in &eager {
        let Some(v) = scope.get(n) else { continue };
        if let Some(r) = recorded(e, n, &v) {
            kept.insert(n.to_string(), outcome(&r));
        }
    }
    let mut held = vec![];
    for n in &names {
        if let Some(v) = scope.get(n) {
            cells(&v, vec![n.to_string()], &mut held);
        }
    }
    let mut cell_list = vec![];
    for (path, contents) in held {
        let r = match e.with_steps(CAPTURE_STEPS, |e| source_of(e, &contents, 0)) {
            Ok(text) => Ok(text),
            Err(Unfit::Code) => Err(format!("the cell {} cannot travel to the executable: it holds a function or an action", path.join("."))),
            Err(Unfit::Other(why)) => Err(format!("the cell {} cannot travel to the executable: it holds {why}", path.join("."))),
        };
        cell_list.push(Json::Arr(vec![Json::Arr(path.into_iter().map(Json::Str).collect()), outcome(&r)]));
    }
    // (The entry as written, read in the program's scope; else the
    // definition whose value it is.)
    let written = match &**entry {
        Value::Thunk(_, Some(w)) => Some(crate::printer::source(&w.expr)),
        _ => None,
    };
    let entry_text = match written {
        Some(text) if data_expression(&text).is_ok() => text,
        _ => {
            let target = computed(entry).unwrap_or_else(|| entry.clone());
            names.iter().rev().find(|n| scope.get(n).and_then(|v| computed(&v)).is_some_and(|v| Rc::ptr_eq(&v, &target))).map(|n| n.to_string())
                .ok_or_else(|| runtime("compile's entry is a definition of the program or an expression of its definitions, as in compile main []"))?
        }
    };
    let directory = if e.program_dir.as_os_str().is_empty() { Path::new(".").to_path_buf() } else { e.program_dir.clone() };
    let files = crate::page::bundle_program(&e.sources.join("\n"), &directory)?;
    let mut top = BTreeMap::new();
    top.insert("apn".into(), Json::Num(1.0));
    top.insert("sources".into(), Json::Arr(e.sources.iter().cloned().map(Json::Str).collect()));
    top.insert("files".into(), Json::Obj(files.into_iter().map(|(k, v)| (k, Json::Str(v))).collect()));
    top.insert("recorded".into(), Json::Obj(kept));
    top.insert("cells".into(), Json::Arr(cell_list));
    top.insert("entry".into(), Json::Str(entry_text));
    Ok(Json::Obj(top).text())
}

// compile's options: the executable's name and the platform it runs on.
fn options(e: &mut Engine, v: &V) -> Result<(String, String)> {
    let (mut name, mut target) = ("main".to_string(), "native".to_string());
    let x = e.force(v)?;
    match &*x {
        Value::Nil => {}
        Value::Record(fields) => {
            for (k, f) in fields.clone() {
                match &*k {
                    "name" => name = e.text_of(&f)?,
                    "target" => target = e.text_of(&f)?,
                    other => return Err(runtime(format!("compile has no option '{other}'")).hint("its options are name and target")),
                }
            }
        }
        _ => return Err(runtime("compile's options are a record, as in [name = \"demo\"]")),
    }
    if target == "js" {
        return Err(runtime("compile's target \"js\" went with the TypeScript interpreter").hint("use \"native\" or a platform triple, as in aarch64-apple-darwin"));
    }
    Ok((name, target))
}

// compile entry opts, run: the executable written where name says.
pub fn compile(e: &mut Engine, entry: &V, opts: &V) -> Result<()> {
    let (name, target) = options(e, opts)?;
    let text = snapshot(e, entry)?;
    build(&text, &name, &target).map_err(|why| runtime(format!("compile could not build '{name}': {why}")))
}

fn build(snapshot: &str, name: &str, target: &str) -> std::result::Result<(), String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("apn-compile-{}-{stamp}", std::process::id()));
    let result = (|| {
        std::fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
        let crate_path = manifest.display().to_string().replace('\\', "/");
        std::fs::write(dir.join("Cargo.toml"), format!("[package]\nname = \"apn-executable\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\napn = {{ path = '{crate_path}' }}\n\n[workspace]\n\n[profile.release]\nopt-level = 3\n")).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("src/main.rs"), "fn main() {\n    std::process::exit(apn::compile::executable(include_str!(\"../snapshot.json\")));\n}\n").map_err(|e| e.to_string())?;
        std::fs::write(dir.join("snapshot.json"), snapshot).map_err(|e| e.to_string())?;
        // (One target folder for every executable: the interpreter builds once.)
        let target_dir = manifest.join("target/compiled");
        let mut command = std::process::Command::new("cargo");
        command.args(["build", "--release", "--quiet", "--manifest-path"]).arg(dir.join("Cargo.toml")).arg("--target-dir").arg(&target_dir);
        if target != "native" {
            command.args(["--target", target]);
        }
        let out = command.output().map_err(|e| format!("building needs cargo ({e})"))?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            let last: Vec<&str> = why.lines().filter(|l| !l.trim().is_empty()).rev().take(3).collect();
            let hint = if target != "native" { format!("\n  hint: rustup target add {target}") } else { String::new() };
            return Err(format!("{}{hint}", last.into_iter().rev().collect::<Vec<_>>().join("\n")));
        }
        let windows = if target == "native" { cfg!(windows) } else { target.contains("windows") };
        let file = if windows { "apn-executable.exe" } else { "apn-executable" };
        let built = if target == "native" { target_dir.join("release").join(file) } else { target_dir.join(target).join("release").join(file) };
        let output = if windows && !name.ends_with(".exe") { format!("{name}.exe") } else { name.to_string() };
        std::fs::copy(&built, &output).map_err(|e| format!("cannot write {output}: {e}"))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

// The executable's main: its snapshot run on the interpreter's large stack.
pub fn executable(snapshot: &'static str) -> i32 {
    let worker = std::thread::Builder::new().stack_size(4 << 30).spawn(move || run_snapshot(snapshot)).expect("a thread for the interpreter");
    worker.join().unwrap_or(101)
}

fn run_snapshot(text: &str) -> i32 {
    match restore_and_run(text) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", crate::cli::format_error(&e, None, std::io::IsTerminal::is_terminal(&std::io::stderr())));
            1
        }
    }
}

fn restore_and_run(text: &str) -> Result<()> {
    let snap = json::parse(text).map_err(|m| runtime(format!("a snapshot this runtime cannot read: {m}")))?;
    let mut engine = Engine::with_prelude(false, true)?;
    let files: BTreeMap<String, String> = match snap.get("files") {
        Some(Json::Obj(m)) => m.iter().filter_map(|(k, v)| v.str().map(|s| (k.clone(), s.to_string()))).collect(),
        _ => BTreeMap::new(),
    };
    engine.files.bundle = Some(Rc::new(files));
    engine.source_dir = "/app".into();
    engine.program_dir = "/app".into();
    engine.echo = true;
    engine.args = std::env::args().skip(1).collect();
    let outcome = |j: &Json| -> std::result::Result<String, String> {
        match (j.get("value").and_then(|v| v.str()), j.get("unfit").and_then(|v| v.str())) {
            (Some(text), _) => Ok(text.to_string()),
            (_, Some(why)) => Err(why.to_string()),
            _ => Err("a snapshot this runtime cannot read".into()),
        }
    };
    let kept: BTreeMap<String, std::result::Result<String, String>> = match snap.get("recorded") {
        Some(Json::Obj(m)) => m.iter().map(|(k, v)| (k.clone(), outcome(v))).collect(),
        _ => BTreeMap::new(),
    };
    if let Some(Json::Arr(sources)) = snap.get("sources") {
        for s in sources {
            engine.replay(s.str().unwrap_or(""), &|n| kept.get(n).cloned())?;
        }
    }
    let scope = engine.program_scope();
    if let Some(Json::Arr(list)) = snap.get("cells") {
        for c in list {
            let Json::Arr(parts) = c else { continue };
            let (Some(Json::Arr(path)), Some(value)) = (parts.first(), parts.get(1)) else { continue };
            let path: Vec<&str> = path.iter().filter_map(|p| p.str()).collect();
            let Some(mut v) = path.first().and_then(|n| scope.get(n)) else { continue };
            for k in &path[1..] {
                let x = engine.force(&v)?;
                let Value::Record(fields) = &*x else { break };
                let Some((_, f)) = fields.iter().find(|(n, _)| &**n == *k) else { break };
                v = f.clone();
            }
            // (The cell itself, not what it holds.)
            let x = engine.reference(&v)?;
            if let Value::Mutable(cell) = &*x {
                let contents = match outcome(value) {
                    Ok(text) => {
                        let e = data_expression(&text)?;
                        let made = engine.eval(&e, &scope)?;
                        engine.force(&made)?
                    }
                    Err(why) => deferred(move |_| Err(runtime(why))),
                };
                *cell.borrow_mut() = contents;
            }
        }
    }
    let entry = data_expression(snap.get("entry").and_then(|e| e.str()).unwrap_or(""))?;
    let action = engine.eval(&entry, &scope)?;
    engine.run_io(action)?;
    Ok(())
}
