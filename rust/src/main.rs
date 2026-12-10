// The Rust interpreter (docs/lambda-plan.md, step 6): `apn FILE.apn` runs a
// program; `apn --corpus [--update] [--verbose] [NAME.jsonl ...]` replays the
// corpus (see corpus.rs).
// (Parts are built before the engine uses them.)
#![allow(dead_code)]

mod bigint;
mod corpus;
mod engine;
mod error;
mod json;
mod lexer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--corpus") {
        std::process::exit(if corpus::run(&args[1..]) { 0 } else { 1 });
    }
    let Some(file) = args.first() else {
        eprintln!("usage: apn FILE.apn | apn --corpus [--update] [--verbose] [NAME.jsonl ...]");
        std::process::exit(2);
    };
    let source = std::fs::read_to_string(file).unwrap_or_else(|e| {
        eprintln!("{}: {}", file, e);
        std::process::exit(1);
    });
    let mut engine = engine::Engine::new(true).unwrap_or_else(|e| {
        eprintln!("{}", e);
        std::process::exit(1);
    });
    let result = engine.run(&source);
    print!("{}", engine.stdout);
    if let Err(e) = result {
        eprintln!("{}", e);
        std::process::exit(1);
    }
}
