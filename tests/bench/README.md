# Benchmarks

Programs timed, startup included. The TypeScript column records the
interpreter the Rust one replaced:

    ./apn tests/bench/fib.apn

| Program | What it exercises | TypeScript | Rust |
| --- | --- | --- | --- |
| `startup.apn` | reading the prelude and checking a program | 0.53 s | 0.005 s |
| `fib.apn` | calls and arithmetic (`fib 25`) | 1.64 s | 0.58 s |
| `fold.apn` | a lazy list and a fold (`[1..1000000]`) | 1.18 s | 0.58 s |
| `sieve.apn` | lazy streams (1000 primes) | 1.60 s | 1.29 s |
| `examples/features.apn` | the language tour | 1.43 s | 0.13 s |

Deno 2.8.0 and the Rust engine as of December 2026 (6,253 corpus sessions
passing), best of eight on a 4-core container. Both check each program
before running it. Rust's check is a static run of the program's pure code
within a step budget, so a program whose work is all pure (`fib`, `fold`,
`sieve`) pays for it about twice, up to the budget: that is about two thirds
of each time above (`--check-budget=1` leaves the run alone);
TypeScript infers types instead, and spends its time reading and checking the
prelude.
