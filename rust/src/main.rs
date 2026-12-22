// The interpreter's command line (cli.rs); `apn --ast FILE...` prints each
// file parsed (dump.rs), `apn --tokens FILE...` the highlighter's tokens, and
// `apn --corpus [--update] [--verbose] [NAME.jsonl ...]` replays the corpus
// (corpus.rs).
use apn::{cli, corpus, dump, highlight, parser};

fn main() {
    // (Deep recursion is a program's right: the evaluator runs on a large stack.)
    let worker = std::thread::Builder::new().stack_size(apn::STACK).spawn(run).expect("a thread for the interpreter");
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
    // (--tokens FILE...: the highlighter's tokens.)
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
