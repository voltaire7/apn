# APN

A lazy, pure functional scripting language implemented in dependency-free
Rust. Effects are IO actions that statements and `x <- action` run;
operators are ordinary functions defined in the prelude.

Requires Rust's `cargo` ([rustup](https://rustup.rs)); the `apn` launcher
builds the interpreter (`rust/`) the first time and again after it changes.
Browser builds (`--html`, `--site`) also need its WebAssembly target:
`rustup target add wasm32-unknown-unknown`.

Run these commands from the repository root:

```sh
./apn --help                       # command-line options
./apn                              # interactive REPL
./apn examples/features.apn         # a tour of the language
cargo test --release --manifest-path rust/Cargo.toml
./apn --corpus                     # the language's behavior, session by session
```

| Directory | Contents |
| --- | --- |
| `rust/` | Lexer, parser, interpreter, checker, REPL, linter, language server and browser runtime |
| `lib/` | Modular standard library |
| `examples/` | A tour of the language and runnable examples |
| `tests/` | The corpus (`tests/corpus/`, the language's behavior as data) and integration tests |
| `docs/` | [Evaluation semantics](docs/semantics.md), [templates and types](docs/templates-and-types.md), [zero initialization](docs/zero-initialization.md), [operator precedence](docs/semantics.md#operator-precedence-and-associativity), [IO actions](docs/semantics.md#io-actions), [symmetry](docs/symmetry.md), [equivalence](docs/equivalence.md), [the core](docs/core.md) |

Import standard modules by name from any directory (and your own files or
folders the same way, see [the standard library](docs/standard-library.md)):

```apn
std <- import "std"
[..] = std.[sequence,number,text,map]
take 10 primes
mean [1,2]                        # Some 3/2
frequencies $ words $ "one two one"
```

Bind one module without opening it with `text <- import "std/text"`.
See the [standard library reference](docs/standard-library.md) or run
`apn examples/standard-library.apn`. A file's value is its last statement's,
so a module ends in the record it gives. Imports are cached; `load "file"`
runs a file each time, relative to the current source file, yielding its value.

APN can also evaluate its own core. See the
[metacircular evaluator](docs/metacircular-evaluator.md):

```sh
apn examples/metacircular.apn
apn examples/metacircular-self.apn  # the evaluator evaluating itself
apn examples/repl.apn               # a read-eval-print loop, written in APN
```

Try the [Advent of Code examples](docs/advent-of-code.md) with a file or stdin:

```sh
apn examples/advent-of-code/run-sonar.apn examples/advent-of-code/samples/sonar.input
cat examples/advent-of-code/samples/fish.input | apn examples/advent-of-code/run-fish.apn
```

To make `apn` available on PATH (with Rust installed):

```sh
ln -s "$PWD/apn" /opt/homebrew/bin/apn
apn ~/Desktop/test.apn
```

Keep personal scratch programs outside the repository.

`apn` is the shell launcher. Contributor instructions are in
[AGENTS.md](AGENTS.md).

Build [browser apps](docs/browser-html.md) with APN HTML functions and an
`init` / `update` / `view` loop:

```sh
apn --html examples/browser/counter.apn counter.html
open counter.html
```

Ordinary file execution only defines the counter; `--html` builds its browser runtime.

Create animated canvas sketches with the [p5.js bindings](docs/p5.md):

```sh
apn --html examples/browser/p5-sketch.apn p5-sketch.html
open p5-sketch.html
```

All of [Elm's examples](https://elm-lang.org/examples) are recreated in
`examples/elm`, with commands, subscriptions, SVG, p5 canvases inside views
and a Playground. Build them as a site with an in-browser editor:

```sh
apn --site examples/elm site
open site/index.html
```

## Editor support

Run `apn --lint file.apn` to check syntax and layout without executing the file.
The linter also reports the house style (`x = 1`, `[1,2,3]`, `[x = 1, y = 2]`, `{ x }`, lines of at
most 99 characters) as warnings; the parser reads any spacing it can. `apn --no-prelude file.apn` runs (and
checks) a file without the prelude: only `intrinsics.*` and what it defines, so even `+`
is the program's to bind. `apn --check-budget=N` (or `none`) sets how many steps the
checker evaluates each statement before leaving a value to the run. `apn --sk file.apn` runs each function
as its tree of `S` and `K` ([lambda calculus](docs/lambda.md)). `apn --version` prints the
version.
Try live diagnostics, completion, hover, and an outline in a temporary Neovim
session with `./editors/neovim/try-apn examples/editor-playground.apn`.
The launcher loads your usual Neovim/LazyVim setup; its configuration files stay untouched.
See [editor tooling](docs/editor-tooling.md) for session-only LazyVim setup and limitations.

## C interop

`std.ffi` exposes typed native calls and `Pointer` memory access.
Run `./examples/c-interop/run-demo` for a compiled C example, or
`./examples/c-interop/run-donut` for a terminal donut driven by APN (Ctrl+C stops).
The scripts build temporary libraries using `cc`; nothing is installed.
See [C interop](docs/c-interop.md) for signatures, pointers, safety, and lifetimes.

Static checking and inference run by default, including in the REPL:

```sh
apn --check examples/types/dependent-vectors.apn
apn examples/types/dependent-vectors.apn
```

See [Static checking and dependent patterns](docs/gradual-and-dependent-types.md) for
`Vect n t`, inferred pattern binders, strict checking boundaries, and editor setup.
`apn file.apn`, the REPL, and `--check` reject implicit, unresolved dynamic boundaries.
`--check` checks dependencies without executing code.
Explicit `Dynamic` boundaries retain runtime checks; see
[the runnable example](examples/types/dynamic-boundaries.apn).
Gradual editor diagnostics remain available.
