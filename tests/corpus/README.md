# The corpus

The language's observable behavior as data, the interpreter's test suite
(`docs/lambda-plan.md`). Each `.jsonl` file holds one session per line,
extracted from the TypeScript interpreter's test file of its name before that
interpreter was removed (December 2026); sessions are now added and changed by
hand, with the behavior they record:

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

`direct.jsonl` holds the programs the TypeScript tests gave the checker, the
parser or the linter directly, which the extraction did not see: each as that
interpreter answered it, or as the Rust one does where its answer was judged
right (its wording, a failure known before the run).

Sessions marked `"typescriptOnly"` record what only the TypeScript
interpreter gave, when the Rust one replaced it: its checker's inference
(`inference`: a type error found by inferring types the static run does not
find), its count of unresolved dynamic boundaries where the static run decides
(`boundaries`), its wording of the same failure (`wording`), a value shown
through its inferred types or unread thunks (`display`), and its stack limit
(`limit`). They are kept as a record and not run.

- `./apn --corpus [--update] [--verbose] [NAME.jsonl ...]` replays it: each
  session the list `rust/corpus-passing.txt` holds must still pass, and
  `--update` writes the list again (it only grows); `--verbose` names every
  session that does not pass, with how it differs.
- `./apn --ast FILE...` prints each file's parsed program in a canonical
  form.
