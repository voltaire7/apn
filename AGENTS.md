# AGENTS.md

## PROJECT RULES — READ FIRST

1. **The workflow is mandatory.** For ANY change (add, change, or remove a
   feature), you MUST:
   1. Edit the relevant `src/` module (or `main.ts` for entry-point changes).
   2. Type-check and test:
          deno check main.ts
          deno test --allow-read --parallel tests/*-test.ts
   3. Confirm output matches expectations before declaring done.
   Do not end a task without completing all steps. A change under `rust/`
   runs that crate's workflow instead (Run / verify). Some areas need extra
   checks; see the index below. A change to docs only runs just the tests
   that read docs (`grep -l docs/ tests/*-test.ts`), not the whole workflow.
2. **Keep it green.** If a change breaks any existing feature, fix it before
   finishing. Do not leave the project in a broken state.
3. **Keep the docs true.** When behavior changes, update the matching file in
   `docs/` (and the REPL `:help` block for new syntax). `docs/semantics.md` is
   authoritative for language behavior; `docs/implementation-notes.md` holds
   only implementation constraints and must not restate it. Do not grow this file into a feature log.
4. **Layout:** `main.ts`, `apn`, `readme.md`, and `AGENTS.md` stay in the root.
   `src/` interpreter, `lib/` standard library, `examples/` runnable examples,
   `tests/` regression tests, `docs/` documentation, `rust/` the Rust
   interpreter being built to replace `src/`. No dependencies.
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
`Dynamic` boundaries), implemented as a dependency-free Deno/TypeScript
interpreter with a REPL. A dependency-free Rust interpreter (`rust/`) is being
built to replace it (`docs/lambda-plan.md`, step 6); the TypeScript one stays
the reference until the Rust one passes the corpus (`tests/corpus/`).

Key files:
- `main.ts` — thin entry point (CLI dispatch); keep logic out of it
- `apn` — sh launcher; checks the Deno version, sets permissions, no logic
- `src/lexer.ts`, `src/parser.ts`, `src/ast.ts` — syntax
- `src/interp.ts` — `Interpreter` (eval/apply/demand)
- `src/natives.ts` — every native and each fact about it (arity, effects, module)
- `src/types.ts` — runtime `Value` union, `Env`, `valueToString`
- `src/numbers.ts`, `src/type-system.ts` — numeric tower and numeric types
- `src/type-checker.ts`, `src/checking-session.ts` — static checking (evaluates pure code, never performs effects)
- `src/errors.ts` — `APNError`, `didYouMean`
- `src/repl.ts` — REPL editor and drivers
- `lib/std/*.apn` — standard library (`[..] <- import "std/option"`, `std <- import "std"`, ...)
- `examples/features.apn` — a short tour of the language in the manner of
  Odin's overview, not a list of every feature; `tests/semantics-test.ts`
  asserts observable evaluation rules

## Run / verify

Deno 2.8.0 or newer (the first release that loads the interpreter's
`with { type: "text" }` imports; `apn` enforces it). From the repo root:
- Language tour: `deno run --allow-read main.ts examples/features.apn`
- Tests: `deno test --allow-read --parallel tests/*-test.ts` (Deno.test, no
  package.json; files run in parallel, about 5 minutes)
- Type-check: `deno check main.ts` (plus `src/browser-runtime.ts` and `src/editor.ts` for browser changes)
- REPL / run a file: `./apn` or `./apn FILE.apn` (adds write/env flags so
  history persists in `~/.apn_history`)
- Rust (`rust/`, from the repo root): `cargo test --release --manifest-path
  rust/Cargo.toml`, then `cargo run --release --manifest-path rust/Cargo.toml
  -- --corpus --update`: no session listed in `rust/corpus-passing.txt` may
  stop passing; commit the list it writes. `tests/bench/` times both. Its
  `--html`/`--site` build the interpreter for WebAssembly
  (`rustup target add wasm32-unknown-unknown` once); after a browser change,
  run `tests/run-rust-pages` (Elm and browser examples against the TypeScript
  pages) and run the p5.js examples' pages in a browser.

## Conventions

- TypeScript, 4-space indent, no formatter. `Value` is a discriminated union:
  when adding a kind, update `valueToString`, `eval`, and every
  `force`/pattern/equality switch — they are exhaustive.
- Every user-facing failure is an `APNError` (parse/lex/runtime/type) with a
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
  list recursively; consume spines with `cell()`/`elements()` and demand
  elements with `demand()`. Self-referential lists (`x = 1:x`, Fibonacci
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
  as one; `tests/house-style-test.ts` checks lib, examples and fixtures).
- **Bindings:** code cannot change a value in an outer scope without
  `Mutable`: `name = value` defines a new name for its whole scope or starts a
  new version of a visible one, which stays in that scope and which code written
  before keeps not seeing (`f = x -> ...` is a clause of `f`, like
  `f x = ...`); records and lists are never mutated in place (updates bind a
  modified copy). Only `Mutable` cells mutate, and only through IO actions.
- **Purity:** effectful builtins return IO actions and never act when applied;
  only statements, `<-` and running do-blocks run actions (`runIO`, keeping
  recursive actions in constant stack). Operators are prelude functions
  (`lib/prelude.apn`); intrinsics are named functions, not syntax.
- **Static checking** evaluates the pure code a type needs, in its own
  step-bounded evaluator, and never performs effects; lint/LSP never evaluate
  user code beyond that checker. What it cannot decide (a parameter, input, a
  cell's contents out of run order) becomes a runtime check, never a guess; a
  value a type needs whose evaluation runs out of the budget is an error. It reads program input only when the interpreter checks
  right before a run, through the snapshot that run uses (stdin only when it is
  not a terminal).
- **File mode never auto-prints**; the REPL echoes expression results but
  not assignments.

## Where to find details

Read the relevant doc and its tests before changing an area:

| Area | Docs | Tests / extra checks |
| --- | --- | --- |
| Evaluation, laziness, operators, IO, records, indexing, sugar | `docs/semantics.md`, `docs/implementation-notes.md` | `tests/semantics-test.ts`, `tests/operators-test.ts`, `tests/io-test.ts`, `tests/sugar-test.ts` |
| Numbers and numeric types | `docs/semantics.md`, `docs/implementation-notes.md` | `tests/numeric-tower-test.ts`, `tests/bigint-test.ts`, `tests/type-system-test.ts` |
| Static/gradual/dependent types, `Dynamic` | `docs/gradual-and-dependent-types.md`, `docs/type-and-resource-rules.md` | `tests/strict-checking-test.ts`, `tests/default-checking-test.ts`, `tests/dynamic-boundary-test.ts`, `tests/gradual-types-test.ts` |
| Templates, type aliases, zero initialization | `docs/templates-and-types.md`, `docs/zero-initialization.md` | `tests/template-application-test.ts`, `tests/zero-initialization-test.ts` |
| Patterns and function contracts | `docs/pattern-functions.md` | `tests/pattern-functions-test.ts`, `tests/dotted-pattern-test.ts` |
| Arrays and numeric collections | `docs/arrays.md` | `tests/array-test.ts` |
| Intrinsics (built-in types and natives, in APN) | `docs/intrinsics.md` | `tests/intrinsics-test.ts` |
| Standard library | `docs/standard-library.md`, `docs/combinators.md` | `tests/standard-library-test.ts`, `tests/http-test.ts`; also run `deno test --allow-read --allow-net tests/http-test.ts` |
| REPL | `docs/repl.md` | `tests/repl-*-test.ts`, `tests/repl-interrupt-pty.py` |
| Error rendering | `docs/errors.md` | `tests/cli-options-test.ts` |
| Editor tooling (lint, LSP) | `docs/editor-tooling.md` | `tests/lsp-test.ts` |
| Metacircular evaluator | `docs/metacircular-evaluator.md` | `tests/metacircular-test.ts`; also run `deno run --allow-read examples/metacircular-self.ts` |
| Browser HTML / p5.js | `docs/browser-html.md`, `docs/p5.md` | `tests/html-test.ts`, `tests/p5-test.ts`, `tests/elm-examples-test.ts`, `tests/p5js-examples-test.ts`; also `deno check src/browser-runtime.ts src/editor.ts` |
| C interop (FFI) | `docs/c-interop.md` | `tests/c-interop-test.ts`; also run `./tests/run-c-interop-tests` |
| Runtime compilation (`compile`, prototype) | `docs/runtime-compilation.md` | `tests/compile-test.ts`; also run it with `--allow-all` |
| Rust interpreter (being built) | `docs/lambda-plan.md` (step 6), `tests/corpus/README.md` | `cargo test` and the corpus run (Run / verify) |

Per-feature invariants (record keys, eager `<-` binding, tail calls, `[..]`/
`import`, resources, dotted patterns, selection assignment, and more)
are in `docs/implementation-notes.md`, each with the tests that guard it.
