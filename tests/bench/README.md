# Benchmarks

Programs timed on both interpreters, to measure the Rust rewrite
(`docs/lambda-plan.md`, step 6). Each runs as a file, startup included:

    deno run --allow-read main.ts tests/bench/fib.apn
    rust/target/release/apn tests/bench/fib.apn

| Program | What it exercises | TypeScript | Rust |
| --- | --- | --- | --- |
| `startup.apn` | reading the prelude and checking a program | 0.53 s | 0.006 s |
| `fib.apn` | calls and arithmetic (`fib 25`) | 1.64 s | 0.94 s |
| `fold.apn` | a lazy list and a fold (`[1..1000000]`) | 1.18 s | 1.18 s |
| `sieve.apn` | lazy streams (1000 primes) | 1.60 s | 1.62 s |
| `examples/features.apn` | the language tour | 1.43 s | 0.11 s |

Deno 2.8.0 and the Rust engine as of December 2026 (4,888 corpus sessions
passing), best of three on a 4-core container. Both check each program
before running it. Rust's check is a static run of the program's pure code
within a step budget, so a program whose work is all pure (these three) pays
for it about twice, up to the budget; TypeScript infers types instead, and
spends its time reading and checking the prelude.
