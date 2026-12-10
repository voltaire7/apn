# Benchmarks

Programs timed on both interpreters, to measure the Rust rewrite
(`docs/lambda-plan.md`, step 6). Each runs as a file, startup included:

    deno run --allow-read main.ts tests/bench/fib.apn
    rust/target/release/apn tests/bench/fib.apn

| Program | What it exercises | TypeScript | Rust |
| --- | --- | --- | --- |
| `startup.apn` | reading and checking the prelude | 0.68 s | 0.005 s (no checking yet) |
| `fib.apn` | calls and arithmetic (`fib 25`) | 1.63 s | 0.73 s |
| `fold.apn` | a lazy list and a fold (`[1..1000000]`) | 1.02 s | 1.54 s |
| `sieve.apn` | lazy streams (1000 primes) | 1.38 s | 1.25 s |
| `examples/features.apn` | the language tour | 1.41 s | (not yet) |

TypeScript times: Deno 2.8.0, December 2026, one run each on a 4-core
container. Rust times: the engine as it grows (December 2026, when it passed
2,994 corpus sessions), not yet tuned for speed (every number allocates, every
argument is a thunk); it does not check programs statically yet, so its
startup is not comparable. The first engine, with fewer features, ran fib in
0.37 s, fold in 0.99 s and sieve in 0.86 s.
