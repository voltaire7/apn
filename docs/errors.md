# Error reporting

Every failure shown to a user is an `Error` (`rust/src/error.rs`) of a kind
(`lex`, `parse`, `type` or `runtime`), with its message, its place and an
optional hint. `format_error` in `rust/src/cli.rs` writes it: a headline, the
hint, `--> line L, column C` (after the file's name where that is another file
than the one run), and the source line with one line of context on each side, a
caret under what failed.

- **Parse and lex errors** point at the offending token.
- **Runtime errors** and **type errors** with no place of their own (`fail
  "x"`, `head []`, `assert False x`) point at the innermost expression of the
  program that was running: in a function's body, the part of the body that
  failed (`double : Int -> Int` then `double x = "a"` at `"a"`, wherever
  `double` is called); in the prelude's or a library's code, the program's
  call. A value a pattern or a declared type refuses points at the value
  (`x : Int = "a"` at `"a"`, `[a, b] = [1]` at `[1]`). No function reads how
  its arguments were written to say what failed.
- **An unknown name** is reported where it is written, before any other error
  its unknown value leads to: `unbound variable 'x'`, or
  `unknown constructor 'Some' in a pattern`. A name the standard library
  exports gets a hint naming the import (``add `[..] <- import "std/option"`
  to use `okOr` ``). A name the program defines locally elsewhere (in this
  input or an earlier one) is out of scope where it is read, and its hint says
  how to get it from there instead: ``hint: end `f` with `return code`, then
  `code <- f` `` (`code` and `code = f` when `f` is no action; no binding when
  `f` is a function or is itself local), or for a record's field
  ``hint: write `config.size` ``; one defined in a block no definition names
  gets none. Others get `did you mean '...'?`.
- **Other hints** say what to write instead: an action used as the value it
  yields (``bind its result first: `x <- action` ``), a list compared with one
  value, `x -1` for `x - 1`, `set` on a value that is no `Mutable`, a
  misspelled record field.
- Code in a hint is in backticks: ``bind a value with `=` ``.
- An unterminated string or bracket is a lex or parse error; the REPL reads
  one in piped input as unfinished and takes the next line.
- Errors are colored where stderr (in the REPL, stdout) is a terminal, the
  code as the REPL highlights it; a file's failure exits with status 1.
