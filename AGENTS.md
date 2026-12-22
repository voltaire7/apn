# AGENTS.md

## PROJECT RULES — READ FIRST

1. **The workflow is mandatory.** For ANY change (add, change, or remove a
   feature), you MUST:
   1. Edit the relevant `rust/src/` module (or `lib/` for the prelude and
      the standard library).
   2. Test, from the repo root:
          cargo test --release --manifest-path rust/Cargo.toml
          ./apn --corpus --update
      No session listed in `rust/corpus-passing.txt` may stop passing; commit
      the list it writes.
   3. Confirm output matches expectations before declaring done.
   Do not end a task without completing all steps. Some areas need extra
   checks; see the index below. A change to docs only runs `cargo test`
   (one test reads `docs/lambda.md`), not the corpus.
2. **Keep it green.** If a change breaks any existing feature, fix it before
   finishing. Do not leave the project in a broken state.
3. **Keep the docs true.** When behavior changes, update the matching file in
   `docs/` (and the REPL `:help` block for new syntax). `docs/semantics.md` is
   authoritative for language behavior; `docs/implementation-notes.md` holds
   only implementation constraints and must not restate it. Do not grow this file into a feature log.
4. **Layout:** `apn`, `readme.md`, and `AGENTS.md` stay in the root.
   `rust/` the interpreter, `lib/` standard library, `examples/` runnable
   examples, `tests/` the corpus and integration tests, `docs/`
   documentation. No dependencies (the crate uses only Rust's standard
   library).
   Personal scratch programs (e.g. `~/Desktop/test.apn`) live outside the
   repository; preserve the user's edits to them.
5. **Commit and push after every task**, once the workflow is green, directly
   to `master`: `git add <files>`, a concise repo-style message, `git push`.
   Never force-push or overwrite remote work; report any blocker.
6. **No special cases.** Never make a rule that singles out one name, value
   kind, spelling or built-in (`name === "Lambda"`, a set of names treated
   apart, a branch for one native). Find the general rule the case is an
   instance of and implement that, deleting what it replaces; if there is none,
   stop and say so instead of adding the case. Before finishing, read your diff
   for such checks.

## Project

APN — **A**pplicative **P**olish **N**otation — is a lazy, Haskell-like
scripting language with default static type checking (gradual, with explicit
`Dynamic` boundaries), implemented as a dependency-free Rust interpreter
(`rust/`) with a REPL. It replaced a Deno/TypeScript interpreter in December
2026 (`docs/lambda-plan.md`, step 6); the corpus (`tests/corpus/`), extracted
from that interpreter's tests, is the language's behavior as data.

Key files (`rust/src/`):
- `main.rs`, `cli.rs` — the command line; `apn` — sh launcher that builds the
  crate when it changed and runs it, no logic
- `lexer.rs`, `parser.rs`, `ast.rs`, `printer.rs` — syntax
- `engine.rs` — the evaluator (eval/apply/force), every native, and the
  static check (a run of the pure code that performs no effect);
  `engine/typed.rs` — what that run holds where it cannot compute a value
  (the value's type) and the natives' signatures; `engine/solve.rs` — the
  prover the checker asks what the path's facts show;
  `engine/proofs.rs` — the inductive proofs of the indices a definition claims
- `value.rs` — runtime `Value` enum, `Env`; `collect.rs` — frees cycles of them;
  `show.rs` — rendering
- `numbers.rs`, `bigint.rs` — numeric tower and exact integers
- `describe.rs` — `typeOf`'s descriptions of functions (natives' from
  `engine/typed.rs`'s signatures)
- `error.rs` — `Error` (kind, position, hint), `did_you_mean`
- `repl.rs`, `editor.rs`, `highlight.rs` — REPL and its line editor;
  `repl-help.txt` its `:help`
- `lint.rs`, `style.rs`, `diagnostics.rs`, `lsp.rs` — linter and language server
- `web.rs`, `p5.rs`, `page.rs`, `rust/web/` — browser pages (WebAssembly)
- `ffi.rs`, `http.rs`, `files.rs`, `host.rs` — C interop and the host
- `sk.rs` — `--sk`, functions as trees of S and K; `compile.rs` — `compile`'s
  executables; `corpus.rs` — the corpus runner
- `lib/std/*.apn` — standard library (`[..] <- import "std/option"`, `std <- import "std"`, ...)
- `examples/features.apn` — a short tour of the language in the manner of
  Odin's overview, not a list of every feature; `tests/corpus/semantics.jsonl`
  holds observable evaluation rules

## Run / verify

Rust's `cargo` (any recent stable release); `apn` builds `rust/` in release
mode when the binary is missing or older than its sources. From the repo root:
- Language tour: `./apn examples/features.apn`
- REPL / run a file: `./apn` or `./apn FILE.apn` (history persists in
  `~/.apn_history`)
- Tests: `cargo test --release --manifest-path rust/Cargo.toml` (the parser
  on every library and example, the house style of every APN source, the
  tables in `docs/lambda.md`), then `./apn --corpus --update` (a minute
  on four cores; `--verbose` lists every session not passing, `NAME.jsonl` runs one
  file). A session marked `"typescriptOnly"` records the TypeScript
  interpreter's behavior and is not run (`tests/corpus/README.md`).
- After a static-checking change, also check every APN source: `./apn
  --check FILE` on each `git ls-files '*.apn'` outside `lib/`, comparing the
  exit codes with the ones before the change.
- Browser builds (`--html`, `--site`) compile the interpreter to WebAssembly
  (`rustup target add wasm32-unknown-unknown` once); after a browser change,
  run `tests/run-pages` (each Elm and browser example's page against the
  text recorded in `tests/pages.expected`) and run the p5.js examples' pages
  in a browser. The crate also builds for macOS on AArch64: `cargo check
  --release --target aarch64-apple-darwin --manifest-path rust/Cargo.toml`.
- Terminal and host integration: `python3 tests/repl-interrupt-pty.py`,
  `python3 tests/donut-terminal-test.py`, `./tests/run-c-interop-tests`
  (needs `cc`). `tests/bench/` times programs.

## Conventions

- Rust, 4-space indent, no formatter run over the code. `Value` is an enum:
  when adding a kind, update `show.rs`'s rendering, the engine's `eval`, and
  every `force`/pattern/equality match — they are exhaustive.
- Every user-facing failure is an `Error` (parse/lex/runtime/type) with a
  position and optional `hint:`; see `docs/errors.md`.
- Question questionable decisions. Before implementing a request (the user's
  or your own idea), check it against the language's existing rules; if it
  conflicts with them, is inconsistent, or has a simpler or more general
  alternative, say so plainly and propose the fix instead of silently
  bending the implementation to make it work.
- Less is more; avoid special cases. Make the language as simple and general
  as possible: one rule that covers every case beats several that each cover
  one (a name, a form, a type treated apart), and a change that makes a rule
  general deletes the special cases it replaces.
- Keep it simple, stupid. Make the simplest change that serves the programs
  people write, and weigh the code a change adds against what it buys. A
  limit only contrived input reaches (an expression thousands of operators
  long) stays a clear error, not a reason for new machinery; say so instead
  of building it, and offer follow-ups only when they are worth their code.
- Judge a syntax rule by the code it makes people write. Before tightening
  the syntax (an error, a required or forbidden spelling, a printer's output),
  write out the programs it forces and check what each already means in the
  language: `withFile "notes" file -> file.read` is a lambda with one typed
  parameter (as `(t1 1 t2 -> ...) (Vect 1 Int)` is), so neither printing an
  application that way nor making it an error is right. A spelling that already reads one way
  keeps that meaning (`xs -2 = 5` is `xs` given `-2`).
- A definition takes exactly the parameters it is written with. Never give one
  a hidden parameter or call it with a different arity internally (no rewriting
  `return ((Option _) x) = Some x` into a two-parameter clause on the type),
  and never give a pattern a different meaning in one place.
- **One arity per name, everywhere.** A name is written with the arguments it
  takes in every place: a call, a pattern, a type, a union's alternative. A
  constructor of one field is `Circle r`, never a bare `Circle` standing for it
  (`Shape = Circle | Square` after `Circle (r : Float) = _` is wrong). The only
  difference allowed is currying: a function returning a function takes more
  arguments, and one applied to fewer is a function. Before adding any form,
  check every name in it against the arity it was declared with.
- Things that act the same share one implementation: never special-case one
  spelling of a definition (curried or with parameters) for no reason.
- Things that differ act differently: never give clearly different spellings
  the same behavior (`v.x` is the field, `v.[x]` a list holding it, so
  `v.x != v.[x]`). If two spellings would mean the same, drop one or give
  each its own meaning.
- Redundancy is evil: say each thing once, in the language, the code and the
  docs. A form that makes a program repeat itself (a name written twice to do
  one thing, two steps that always go together) is a design flaw to fix, not
  a style to live with. Reuse an existing definition, helper, doc section or
  test instead of writing a near-copy; give a module's shared pieces one name
  and refer to it; state a rule in one doc and link to it from others; remove
  what a change makes redundant.
- Avoid keywords at all cost. A new form is a name the prelude defines, a
  function, an operator or a pattern (`import`, `load`, `else` and `[..]`
  are), never a word the parser reserves.
- Define as much of the language as possible in APN itself (`lib/prelude.apn`
  and the standard library): add a native, intrinsic or parser rule only for
  what APN cannot express, and keep it as small as it can be.
- Intrinsics don't get special treatment: a built-in type or intrinsic behaves
  exactly as its APN definition in `docs/intrinsics.md` would; the interpreter
  may only store or compute it faster. Never give a built-in a rule a program's
  own definition could not have.
- Complex syntax is sugar over a very simple base: a form expands into a few
  primitives the rest of the language already has (`Option a = Some a | None`
  into constructors made by one tagging primitive, then `=` and a union), and
  behaves exactly as its expansion does. Add a primitive only when no
  expansion can express the form.
- Favor curried (point-free) definitions when parameters are only passed
  through or discarded: `return = Some`, not `return x = Some x`.
- APN style in examples: a whole-function match uses the same-line form
  (`f x = x ~ [ ... ]`); a definition's `{` stays on the `=` line, with
  the body exactly +4 and `}` aligned with the opening line. A function's
  type goes on its own line above its clauses, as in Haskell
  (`double : Int -> Int` then `double x = x * 2`), not inline
  (`double (x : Int) : Int = x * 2`); a typed pattern that chooses between
  clauses stays in its clause. A convention, not a rule: both spellings are
  valid and mean the same.

## Invariants that are easy to break

- **Laziness:** `force()` reveals only the outer value and must never force a
  list recursively; consume spines with `cell()`/`elements()` and force
  elements one by one. Self-referential lists (`x = 1:x`, Fibonacci
  streams) must stay productive and interruptible; failed thunks release
  their busy flags.
- **Infinite recursion is intended.** A program that never finishes (`x = x`,
  `f = g` with `g = f`, a loop with no base case, a file whose last statement
  loads itself: `print "again"` then `load "again"`) runs until interrupted: that
  is its meaning, not a bug. Never turn it into an error, add cycle or
  termination detection, or propose doing so; keep it interruptible, nothing
  more. (The linter's warnings about calls that cannot shrink are advice, not
  this.)
- **Numbers:** integers and rationals are exact (`bigint`); never round
  silently, never allow integer wraparound or imaginary-part loss; indexes
  and counts require exact integers.
- **Layout:** strict 4-space indentation across the whole language; newlines
  at the same level end statements, +4 continues them. Spacing, line length
  and unnecessary parentheses are house style, not the language: the parser
  reads them, `apn --lint` warns, and every APN source in the repository keeps
  the style (lines of at most 99 characters, each literal and comment counting
  as one; `style.rs`'s test checks lib, examples and fixtures).
- **Bindings:** code cannot change a value in an outer scope without
  `Mutable`: `name = value` defines a new name for its whole scope or starts a
  new version of a visible one, which stays in that scope and which code written
  before keeps not seeing (`f = x -> ...` is a clause of `f`, like
  `f x = ...`); records and lists are never mutated in place (updates bind a
  modified copy). Only `Mutable` cells mutate, and only through IO actions.
- **Purity:** effectful builtins return IO actions and never act when applied;
  only statements, `<-` and running do-blocks run actions (`run_io`, keeping
  recursive actions in constant stack). Operators are prelude functions
  (`lib/prelude.apn`); intrinsics are named functions, not syntax.
- **Static checking** evaluates the pure code a type needs, in its own
  step-bounded evaluator, and never performs effects; lint/LSP never evaluate
  user code beyond that checker. Typing is static: outside `Dynamic`, no type
  is checked at run time. What it cannot decide (a type that needs input, a
  cell's contents out of run order) is a static error that says to mark the
  code `Dynamic`, never a guess and never a runtime check; a value past the
  budget is one of a type of its own, which what uses it must take. It reads program input only when the interpreter checks
  right before a run, through the snapshot that run uses (stdin only when it is
  not a terminal).
- **File mode never auto-prints**; the REPL echoes expression results but
  not assignments.

## Where to find details

Read the relevant doc and its tests before changing an area:

| Area | Docs | Corpus (`tests/corpus/`) / extra checks |
| --- | --- | --- |
| Evaluation, laziness, operators, IO, records, indexing, sugar | `docs/semantics.md`, `docs/implementation-notes.md` | `semantics`, `operators`, `io`, `sugar` |
| Numbers and numeric types | `docs/semantics.md`, `docs/implementation-notes.md` | `numeric-tower`, `bigint`, `type-system` |
| Static/gradual/dependent types, `Dynamic` | `docs/gradual-and-dependent-types.md`, `docs/type-and-resource-rules.md` | `strict-checking`, `default-checking`, `dynamic-boundary`, `gradual-types` |
| Templates, type aliases, zero initialization | `docs/templates-and-types.md`, `docs/zero-initialization.md` | `template-application`, `zero-initialization` |
| Patterns and function contracts | `docs/pattern-functions.md` | `pattern-functions`, `dotted-pattern` |
| Arrays and numeric collections | `docs/arrays.md` | `array` |
| Intrinsics (built-in types and natives, in APN) | `docs/intrinsics.md` | `intrinsics` |
| Standard library | `docs/standard-library.md`, `docs/combinators.md` | `standard-library`, `http` |
| REPL | `docs/repl.md` | `repl-*`; also run `python3 tests/repl-interrupt-pty.py` |
| Error rendering | `docs/errors.md` | `cli-options` |
| Editor tooling (lint, LSP) | `docs/editor-tooling.md` | `rust/src/lint.rs`, `lsp.rs`; try `./editors/neovim/try-apn` |
| Metacircular evaluator | `docs/metacircular-evaluator.md` | `metacircular`; also run `./apn examples/metacircular-self.apn` |
| Browser HTML / p5.js | `docs/browser-html.md`, `docs/p5.md` | `html`, `p5`, `elm-examples`, `p5js-examples`; also run `tests/run-pages` |
| C interop (FFI) | `docs/c-interop.md` | `c-interop`; also run `./tests/run-c-interop-tests` |
| Lambda calculus, `--sk` | `docs/lambda.md`, `docs/lambda-plan.md` | `lambda`, `sk`; `sk.rs`'s test |
| Runtime compilation (`compile`, prototype) | `docs/runtime-compilation.md` | `compile`; also run `python3 tests/compile-test.py` |

Per-feature invariants (record keys, eager `<-` binding, tail calls, `[..]`/
`import`, resources, dotted patterns, selection assignment, and more)
are in `docs/implementation-notes.md`, each with the tests that guarded it
(their sessions are the corpus file of the same name).
