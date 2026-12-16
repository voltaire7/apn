// The Rust interpreter (docs/lambda-plan.md, step 6): `apn FILE.apn` runs a
// program; `apn --ast FILE...` prints each parsed (see dump.rs); `apn --corpus [--update] [--verbose] [NAME.jsonl ...]` replays the
// corpus (see corpus.rs).
// (Parts are built before the engine uses them.)
#![allow(dead_code)]

mod ast;
mod bigint;
mod corpus;
mod describe;
mod dump;
mod engine;
mod error;
mod http;
mod json;
mod lexer;
mod numbers;
mod parser;
mod printer;
mod show;
mod value;

fn main() {
    // (Deep recursion is a program's right: the evaluator runs on a large stack.)
    let worker = std::thread::Builder::new().stack_size(4 << 30).spawn(run).expect("a thread for the interpreter");
    std::process::exit(worker.join().unwrap_or(101));
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--ast") {
        for file in &args[1..] {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            match parser::parse(&text) {
                Ok(p) => println!("{}", dump::program(&p)),
                Err(e) => println!("error {}", e),
            }
        }
        return 0;
    }
    if args.first().map(String::as_str) == Some("--corpus") {
        return if corpus::run(&args[1..]) { 0 } else { 1 };
    }
    // (--check: the program is checked before it runs, as TypeScript's apn does.)
    let checked = args.first().map(String::as_str) == Some("--check");
    let args: Vec<String> = if checked { args[1..].to_vec() } else { args };
    let Some(file) = args.first() else {
        eprintln!("usage: apn FILE.apn | apn --corpus [--update] [--verbose] [NAME.jsonl ...]");
        return 2;
    };
    let source = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {}", file, e);
            return 1;
        }
    };
    let mut engine = match engine::Engine::new(checked) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    // (The program's folder is where its imports and loads are found.)
    engine.source_dir = std::path::Path::new(file).parent().map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
    engine.program_dir = engine.source_dir.clone();
    engine.echo = true;
    let result = engine.run(&source);
    if let Err(e) = result {
        eprintln!("{}", e);
        return 1;
    }
    0
}
