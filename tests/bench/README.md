# Benchmarks

Programs timed on both interpreters, to measure the Rust rewrite
(`docs/lambda-plan.md`, step 6). Each runs as a file, startup included:

    deno run --allow-read main.ts tests/bench/fib.apn
    rust/target/release/apn tests/bench/fib.apn

| Program | What it exercises | TypeScript | Rust |
| --- | --- | --- | --- |
| `startup.apn` | reading and checking the prelude | 0.68 s | 0.005 s (no checking yet) |
| `fib.apn` | calls and arithmetic (`fib 25`) | 1.63 s | 0.37 s |
| `fold.apn` | a lazy list and a fold (`[1..1000000]`) | 1.02 s | 0.99 s |
| `sieve.apn` | lazy streams (1000 primes) | 1.38 s | 0.86 s |
| `examples/features.apn` | the language tour | 1.41 s | (not yet) |

TypeScript times: Deno 2.8.0, December 2026, one run each on a 4-core
container. Rust times: the first engine (December 2026, best of three), which
does not check programs statically yet, so its startup is not comparable; the
column is filled in as the engine runs each program, and updated as it grows.
