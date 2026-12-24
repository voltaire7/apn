# Implementation notes

What must stay true of the interpreter (`rust/src/`) that no single function's
comment can say: the rules several parts keep together, and the tests that
guard them. What programs mean is in [semantics](semantics.md) and the
documents it links to; how one function works is in the comment above it.
Tests are named by their corpus file (`tests/corpus/NAME.jsonl`).

## Architecture

- **Pipeline.** `lexer.rs` → `parser.rs` (`ast.rs`'s `Expr`, `Pattern`,
  `TopLevel`) → `engine.rs`, which evaluates the tree itself: there is no
  compiled form.
- **`Value`** (`value.rs`) is shared by `Rc`. A list is `Nil`/`Cons` cells, or
  a `Str` (text from a byte offset on) or an endless `Range`, so code that
  takes lists reads them with `cell()` or `elements()`, never by matching
  `Cons` alone. Adding a kind means updating `show.rs` and every exhaustive
  match.
- **`Env`** is a chain of scopes. A rebinding starts a *version*, a scope that
  continues its parent's (`bind_names`), so code written before it keeps
  reading the old value. A new name goes to the scope's `root`, visible to all
  of it.
- **Sugar** is expanded by the parser where the expansion needs no scope
  (`e : T`, declarations, `[..] = e`), else where it runs, once per expression
  (`do_expansion`, `update_expansion`). The written node is kept where printing
  reads it.
- **Side tables.** What the engine knows of a value beside the value (its
  declared type, its code, the literal it was) is kept by the value's address.
  An address is reused once its value is freed, so an entry holds a `Weak` and
  is checked against it, or holds the value itself. A table that grows with the
  run is swept when it has doubled (`declared_kept` and the like).
- **Errors** are `error.rs`'s `Error`. `placed` gives a failure the innermost
  expression the program wrote. `of_run` marks one that is the run's own (the
  stack, an interrupt), which a static run never reports as the program's.

## Evaluation

Tests: `semantics`, `tail-call`, `do`, `io`, `monad`, `eager-binding`.

- **Forcing.** `force` computes the outer value only; `reference` does so and
  keeps a `Mutable` cell as the cell. Neither may walk a list. A thunk that
  fails goes back to being uncomputed and its failure is remembered
  (`failed`) until the next action or statement, so reading it again does not
  repeat the work.
- **Tail calls.** `eval_loop` continues with a function's body, a chosen
  alternative or a block's last statement instead of calling itself. What must
  happen to the result (a declared result type) waits in `Tail`, where equal
  types are kept once. A native that ends in a call returns `Step::Tail` or a
  deferred value.
- **Depth.** Anything else nests, up to `STACK_LIMIT`, and the thread's stack
  (`STACK`) is large enough to reach it. Threads that evaluate must be spawned
  with that size.
- **Interrupts and budgets.** `tick` runs at each turn of the loop. A native
  that can take long without evaluating must read `INTERRUPTED` itself, as
  `http.rs` does.
- **Actions** (`Value::Io`) act only in `run_io`, which loops on the action's
  last step (`IoStep::Then`), so a recursive action uses no stack. A native that
  acts returns an action and does nothing when applied. An action run again
  computes its written arguments again (`Written::call`).
- **Undecided monads.** `return x` and `throw e` are `Value::Pending` until a
  context names the monad: `realize` makes it there, `decided` where the
  expression's inferred type (`describe.rs`) names one. A statement decides IO.
- **Clause order.** One order serves calls, matches and unions: the score of
  each argument (`pattern_score`), then `clause_places`, most specific first.
  Nothing else may choose among clauses.
- **Joining.** Clauses written for a type beside it join a function
  everywhere. A method's (`METHODS`) go to `instances`, any other function's to
  `attachments` under the function a name finally is (`function_root`). A fast
  path for a native must step aside when clauses have joined it, as `counted`,
  `direct` and `whole_pair` do.
- **Fast paths and the check.** A static run spends the same steps on the same
  code whatever is made faster: what the budget covers is what a program is
  told, so a shortcut that skips steps (`direct`) is the run's alone. Work that
  grows with a value's size takes a step for each part (`cell`, `tick`).
- **Fixity.** A file sees the prelude's fixities and its own. A chain with an
  operator from elsewhere is marked `reassociate` and grouped where it runs.
- **Trees** (`apn --sk`, `sk.rs`) run a function as its tree of `S` and `K`,
  with what the tree takes from the run as host functions. They must compute
  what the closure computes: `sk`, and the test on `docs/lambda.md`'s table.
  `reduced` applies `S` and `K` to parts of the tree in place, and what it did
  stays done when it stops; a call's arguments are reduced first (`settled`),
  so a loop's turn holds no turn before it.

## Memory

- Values are counted, so only cycles need collecting. They all pass through a
  scope (a block's names, a local function naming itself), so `collect.rs`
  looks at scopes alone. What it cannot look into (an action, a deferred value)
  counts as holding what it holds: it frees too little, never too much.
- A collection has two passes. **Settling** cuts what a loop's state holds of
  earlier turns: a parameter, field or item that is computed, or only names
  another value, becomes that value and forgets how it was written. **Counting**
  then finds the scopes nothing outside holds. Nothing may be changed while
  counting, since a value given a holder once counted would be freed in use.
- A static run reads how values were written, so it settles nothing.
- A value never computed keeps its scope, as laziness has it: a loop passing on
  an accumulator nothing reads holds every turn's.
- Collections are frequent and small on purpose (`FEWEST`): what they read is
  then still in the processor's cache. The more a collection finds in use, the
  longer the next waits.

- A native that reads a list to its end lets go of its argument first
  (`foldl`): a cell read is then freed at once, not held by the call.
- A converted value passed on converts nothing again: a record's field and a
  map's entry (`field_as`) already of the type stay as they are, a list's cells
  are marked (`converted`). Else a loop's state gains a layer each turn.
- `Value`, `Thunk` and `Error` are kept small (80, 32 and 8 bytes): every step
  moves or makes them. What few values need goes behind a pointer.
- Small blocks come from `alloc.rs`'s lists, one set a thread, and are kept for
  reuse until the program ends.

`collect.rs`'s test runs loops of each shape of state and bounds the scopes.

## Code as data

Tests: `syntax`, `sugar`, `lambda`, `load`.

- Code is kept per item, not per list: a list literal's item is a thunk with
  the expression and scope it was written in (`Written`), and `written` sees
  through names it was passed by, so functions that move items keep their code.
- Only `++` and an item update run items again (`append_code`, `assign`). `++`
  stays lazy in the spine (`cycle xs = xs ++ cycle xs`) and runs again only the
  items that read a name the left side binds.
- A record keeps the code it was written as in `record_code`.
- `toAST` and the printer in `lib/std/syntax/` are the same tree read twice.
  `fromAST`'s text is parsed by the parser itself, so evaluated code cannot
  drift from written code. `printer.rs` (functions shown as code, `debug`) puts
  parentheses only where the parser needs them.

## Numbers

Tests: `numeric-tower`, `bigint`, `type-system`, `float-range`,
`numeric-interrupt`.

- `numbers.rs` owns the tower. Exact values are never rounded: a float is
  compared with a number no double holds as the fraction it is.
- A rational is in lowest terms with a positive denominator, which
  multiplication relies on (it cancels across, without a gcd of the product).
- A number may carry the numeric type it was made as. Arithmetic keeps and
  checks it (`typed_arithmetic`), and conversions are strict (`cast_numeric`):
  no wraparound, no lost imaginary part.
- `counted` does small integer arithmetic at once instead of making a thunk. It
  may only do what neither fails nor can be told from waiting.

## Records, lists and templates

Tests: `record-keys`, `record-assignment`, `index-assignment`,
`computed-assignment`, `template-application`, `zero-initialization`,
`collection-shapes`.

- Collections are never changed in place. An assignment binds a copy
  (`assign`), keeps the type the collection was made as, and gives the new value
  the type the slot requires (`assign_slot`). A key is checked before anything
  is bound.
- Replacing a slot never computes what it held: an action stored there does not
  run, and skipped items and tails stay lazy.
- A record's key is a name, a backticked one included. `key_source` writes it
  back.
- A type in a record's field is a slot when it was declared (`x : Float`), a
  value when it was bound (`x = Float`): `bound_fields` tells them apart.
- A default is supplied only for a field a template's argument leaves out.

## Patterns and types

Tests: `typed-pattern-forms`, `pattern-functions`, `type-shape-pattern`,
`constructor-function`, `indexed-family`, `list-family`, `natural-numbers`,
`core`.

- `(p : T)` matches what `x : T` gives: `member` decides both, converting
  without loss. A function type is a contract, checked at each call
  (`NativeKind::Contract`), and its type variables are decided per call. A
  function is never run to guess its type.
- A constructor's pattern is its value applied to handlers, so one reading
  (`builtin_get`, `matches`) covers values stored natively: lists, naturals
  (`Z`, `S k`), functions (`Lambda`), unions and refinements. The natives a
  pattern takes apart are in `TAKEN_APART`.
- A capitalized definition names the type it gives (`named`, `remembered`). A
  scalar one is a subtype of its base: operators and natives read the base
  (`base_value`) and the result keeps the name where the value stays in it.
- A family of lists whose index is its length (`Vect`, or any clauses
  `counting_of` can read) is one type, `counts` items per step. Any other keeps
  its constructor's indices, computed on demand (`indices`).
- `typeOf` of a function describes how it is written (`describe.rs`) and
  evaluates nothing. A native's description is its signature in
  `engine/typed.rs`.

## Static checking

Behavior: [static typing](gradual-and-dependent-types.md). Tests:
`default-checking`, `strict-checking`, `dynamic-boundary`, `gradual-types`,
`indexed-family`, `recursive-inference`, `stdlib-length`, and `examples/types/`.

- **The check is a run.** `Engine::check` runs the program with `checking` set,
  in a trial scope it throws away. It is the same evaluator, so the two cannot
  disagree about what code means. A rule added to the run is the check's too;
  code that differs under `checking` needs a reason written beside it.
- **It performs no effect.** Printing is skipped, a cell's contents are written
  beside the cell (`Checking::cells`), and a request, a clock or chance gives a
  value only the run knows. It reads the program's files, and its input only
  where the run follows, from the copy the run will read (`stdin`).
- **A value only the run knows** is an error of kind `Unknown` that carries its
  type and its term (`engine/typed.rs`), so it travels as any failure does and
  needs no kind of `Value`. A native given one gives its signature's result. So
  every native a program can reach needs a signature.
- **Choices.** A condition or pattern on such a value is taken each way it may
  go, the statement run once per path (`explore`). A type error on any path is
  the program's. A failure of a value (a length, a range) is only when every
  path meets one. What a path computed after its first choice is forgotten
  before the next. A choice is known by its place in the code and what that is
  given (`code_site`, `given_site`), or the value it is of (`site_of`), the same
  on every path and every run: never by an address made during the check. The
  next path takes the way tried least, so each way is taken first; then, within
  `MORE` and `MORE_STEPS`, each way of each use of a choice, and in turn those
  `engine/together.rs` plans, from what each code read and what that was made
  from. So whatever reads a value already computed says so (`made`). `CHOICES`
  bounds how often a path repeats one choice (a loop's).
  A union's value is one member on a path (`as_member`), which `force` gives
  wherever the value is read; it is chosen only where members differ, as each
  choice multiplies the paths.
- **Facts.** A path keeps what its choices taught it, and `engine/solve.rs`
  proves conditions from that. It answers "shown" or "not shown", never "false".
  A fact is assumed only after the code that establishes it. What a number is
  between comes from its type and the natives that made it (`bounds_of`), whether
  it is whole from `is_whole`.
- **Code that did not run** is run on unknown parameters: each function not
  called (`probe_uncalled`), each value nothing read (`check_unforced`), each
  function given a function's type (`probe_contract`). Recursion on unknown
  values stops at a repeated call (`repeated_call`).
- **Budget.** Each statement has `CHECK_BUDGET` steps. The value whose
  computation spends it becomes one of a type of its own, and the check goes
  on. The checker's own small looks have limits of their own (`with_steps`),
  where running out only means "not known".
- **Claims about indices** (`engine/proofs.rs`) are proven from the code alone.
  An error needs a constant difference in a case that can happen. Anything not
  proven is left to the claim's own check.
- **`Dynamic`** code is not computed by the check. A value crossing into a type
  from it is checked at its first use, when the program runs. A static error is
  never silenced by inserting such a check.

Comparing exit codes of `apn --check` over every APN source, before and after a
change here, finds what the corpus does not (AGENTS.md).

## Modules and files

Tests: `load`, `std-import`, `package-import`, `use`, `dynamic-boundary`.

- `resolve` is the one place an import's path becomes a file, for the run, the
  check and the page builder. It searches up to the program's folder and no
  further. Files are read through `files.rs`, so a browser's bundle and the disk
  look alike.
- A module runs once, against the prelude alone (`run_module_file`), never its
  importer's scope. A folder's modules are imported with it. A load runs its
  file every time.
- `source_dir` is the folder of the code running and is restored however a file
  ends.
- `[..] = r` binds in the scope it is written in, so a function that opens a
  record gives its caller nothing.

## Resources, C and HTTP

Tests: `http`, `c-interop`, `./tests/run-c-interop-tests`.

- `bracket` and `withFile` release what they hold however the callback ends, and
  a handle kept past the end is closed, not dangling.
- `withLibrary` marks its library closed when it ends. Every pointer and
  function it gave holds that mark and refuses to work afterwards. A pointer
  into memory APN allocated keeps the memory and its bounds through offsets, and
  through C when C gives it back.
- C types are of fixed width and conversions lossless: `Int` maps to no C type.
- `http.rs` speaks HTTP itself and hands HTTPS to the host's `curl`. Both loops
  stop on an interrupt.

## Browser pages

Tests: `html`, `p5`, `elm-examples`, `p5js-examples`, `tests/run-pages`.

- A page runs this interpreter compiled to WebAssembly. Text crosses as JSON in
  the module's memory (`web.rs`), and `rust/web/runtime.js` holds no table of
  the language's: which p5 methods exist and which give a value is `p5.rs`'s.
- The page may call into the module while a call is under way (p5 calling an APN
  function), so its state is reached through a pointer, not a cell.
- Commands and subscriptions are APN data until `web.rs` reads them. A message
  from a command is applied after the update under way.
- The page writes only what changed (`patch`), and listens passively where it
  does not prevent the event: scrolling must not wait for an update.
- `page.rs` checks a program from its bundle, so a build succeeds only when the
  browser will find every module.

## Tools

Tests: the unit tests of `lint.rs`, `style.rs` and `lsp.rs`; `repl-*`;
`python3 tests/repl-interrupt-pty.py`.

- The linter and the language server never evaluate a program, except by the
  check, on request (`--types`). Their findings are warnings and fail nothing.
- House style is the linter's alone (`style.rs`). Parentheses are unnecessary
  only when the program parses to the same tree without them; when unsure, say
  nothing.
- The REPL and the language server color with one tokenizer, `highlight.rs`,
  which must take text that does not parse.
- In `--lsp` mode standard output carries only the protocol. Its columns are
  UTF-16; everything inside counts characters.

## Metacircular evaluator

`lib/std/meta/` evaluates APN in APN. It must never hand its program to the
host's `parse`, `toAST` or `load`, and must stay within the subset its own reader
takes. After a change run `metacircular` and `./apn
examples/metacircular-self.apn`, which runs the evaluator on itself.
