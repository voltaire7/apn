# Benchmarks

Programs timed on both interpreters, to measure the Rust rewrite
(`docs/lambda-plan.md`, step 6). Each runs as a file, startup included:

    deno run --allow-read main.ts tests/bench/fib.apn
    rust/target/release/apn tests/bench/fib.apn

| Program | What it exercises | TypeScript | Rust |
| --- | --- | --- | --- |
| `startup.apn` | reading and checking the prelude | 0.68 s | |
| `fib.apn` | calls and arithmetic (`fib 25`) | 1.63 s | |
| `fold.apn` | a lazy list and a fold (`[1..1000000]`) | 1.02 s | |
| `sieve.apn` | lazy streams (1000 primes) | 1.38 s | |
| `examples/features.apn` | the language tour | 1.41 s | |

TypeScript times: Deno 2.8.0, December 2026, one run each on a 4-core
container; the Rust column is filled in as the engine runs each program.
