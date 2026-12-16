// The Rust interpreter (docs/lambda-plan.md, step 6): the command line of
// cli.rs, as the TypeScript apn's; `apn --ast FILE...` prints each parsed (see dump.rs); `apn --corpus [--update] [--verbose] [NAME.jsonl ...]` replays the
// corpus (see corpus.rs).
// (Parts are built before the engine uses them.)
#![allow(dead_code)]

mod ast;
mod bigint;
mod cli;
mod corpus;
mod describe;
mod dump;
mod editor;
mod engine;
mod ffi;
mod error;
mod highlight;
mod http;
mod json;
mod lexer;
mod numbers;
mod parser;
mod printer;
mod repl;
mod show;
mod value;
mod word_motion;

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
    // (--tokens FILE...: the highlighter's tokens, to compare with
    // src/highlight.ts.)
    if args.first().map(String::as_str) == Some("--tokens") {
        for file in &args[1..] {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            for t in highlight::tokens(&text, &mut vec![0]) {
                println!("{} {} {} {}", t.line, t.start, t.length, t.kind);
            }
        }
        return 0;
    }
    if args.first().map(String::as_str) == Some("--corpus") {
        return if corpus::run(&args[1..]) { 0 } else { 1 };
    }
    cli::main(&args)
}
