# The corpus

The language's observable behavior as data, for any implementation to run
(the plan's step before the Rust interpreter: `docs/lambda-plan.md`). Each
`.jsonl` file holds one session per line, extracted from the test file of its
name by `extract.ts`:

```json
{"test": "...", "checked": true, "steps": [
  {"source": "x = 1\nx + 1", "stdout": "", "value": "2"},
  {"source": "print missing", "stdout": "", "error": "type: unbound variable 'missing'"}
]}
```

A session is one interpreter, fresh (with the prelude), statically checked
before each run where `checked` is true. Each step runs its `source` as one
program after the steps before it, in the same scope (a REPL submission's
reading: the program's value is its last statement's). `stdout` is all it
printed. `value` is that value as `renderString` shows it (`raw`: strings
unquoted), present where the test looked at it; `error` is the error it failed
with, `kind: message` (lex, parse, type or runtime). A session is kept only if
a fresh interpreter reproduces it exactly, so it needs nothing outside APN,
and only if no step was stopped by an interrupt (where a run that never ends
stops depends on the host, not the language).

`planned.jsonl` is written by hand: sessions for decided behavior the
TypeScript interpreter does not have (inert free symbols), marked
`"planned": true`, the Rust engine's to pass.

Sessions marked `"typescriptOnly"` record what only the TypeScript
interpreter gave, when the Rust one replaced it: its checker's inference
(`inference`: a type error found by inferring types the static run does not
find), its count of unresolved dynamic boundaries where the static run decides
(`boundaries`), its wording of the same failure (`wording`), a value shown
through its inferred types or unread thunks (`display`), and its stack limit
(`limit`). They are kept as a record and not run.

- `deno run --allow-read --allow-write tests/corpus/extract.ts [NAME-test.ts ...]`
  extracts again (all test files, or those named), after a change in meaning.
  Run it with stdin at end of file (`< /dev/null`); what the tests print
  passes through to stdout (its report is on stderr). For the whole suite,
  one test file per process keeps it within memory.
- `deno run --allow-read tests/corpus/replay.ts [FILE.jsonl ...]` replays it
  here: every session reproduces, and the planned ones are counted.
- `deno run --allow-read tests/corpus/ast.ts FILE...` prints each file's
  parsed program in the canonical form `rust/target/release/apn --ast` prints,
  to compare the two parsers.
