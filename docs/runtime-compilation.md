# Runtime compilation

A program compiles another while it runs:

```apn
main = print "hi"
compile main [name = "hi"]
```

`compile entry opts` is an action, as every effect is: run, it writes an
executable that runs `entry`, or a browser page that shows it. Compiling
happens at run time, so whatever the program computed before `compile` is
already a value: a table, a parsed configuration, code it generated. There is
no second, compile-time language, and the static checker still never performs
an effect (see [gradual and dependent types](gradual-and-dependent-types.md)).
A build is then an ordinary program, which may compile several entries.

## Options

`opts` is a record, each field optional:

- `name`: the file to write, `main` by default, where the program runs
  (`.exe` is added for Windows, `.html` for a page).
- `target`: `"native"` (the default), an executable for this machine; a
  platform triple (`"aarch64-apple-darwin"`, `"x86_64-pc-windows-msvc"`, ...),
  which needs that target installed (`rustup target add`) and its linker; or
  `"browser"`, a page.

An executable's entry is an action (`main`, `greet "x"`). A page's is what a
page shows: a view, a browser program or a p5.js sketch, as `main` is for
[`apn --html`](browser-html.md). The two differ in what runs where: `--html`
bundles a program that all runs in the browser, its top-level actions too;
`compile` runs the program here and gives the page what its actions gave.

```apn
std <- import "std"
[text] = std.html
[..] = std.io
built <- readFile "notes.txt"
page = text built
compile page [name = "notes", target = "browser"]
```

## What an entry carries

The result is the interpreter with a snapshot of the program
(`rust/src/compile.rs` writes it, `rust/src/snapshot.rs` reads it back).
Cargo builds the interpreter for it the first time, which takes about a
minute; later calls take seconds.

- **Definitions** run again there. Only actions have effects, so they give the
  values they gave; one not computed yet is computed when it is read.
- **What each `x <- m` at the top gave** travels as data, written as the
  expression that makes it. One holding a function or an action (a module,
  `std <- import "std"`) is no data, and its statement runs again. No other
  action runs again: the program's prints and writes stay with the run that
  compiled.
- **A cell** a top-level name holds, or a field of its record, travels with its
  contents when `compile` ran.
- **Files**: the standard library and the program's folder travel with it, as
  [a browser page](browser-html.md) carries them.

```apn
std <- import "std"
[..] = std.io
greeting <- return "made before compile ran"
count = Mutable 10
set count 42
main = {
    print greeting
    print (count + 0)
    args <- getArgs
    print args
}
compile main [name = "demo"]
```

`./demo one two` prints `made before compile ran`, then `42`, then `["one","two"]`.

## What compile refuses

Before it builds, `compile` restores the snapshot and checks the entry in it as
`apn --check` checks a program, performing nothing: the values the run gave are
known there, the arguments and input of later runs are not. What it finds is
`compile`'s error, so the result runs unchecked and starts without checking.

A value that cannot be written (an endless list, a C pointer, a cell inside a
value, a cell holding a function) is refused where the entry reaches it, by
name:

```text
type error: xs cannot be compiled: it is an endless or unfinished list
```

One the entry never reaches is no error. Code marked `Dynamic` is checked when
it runs, there as here.

`python3 tests/compile-test.py` builds executables and runs them, and
`tests/run-pages` a page.
