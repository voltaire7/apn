# Design: simpler rules

A plan, not a description of the language: [semantics](semantics.md) says what
programs mean. It answers "is the language as simple and general as
possible?", which it was not, in six places. Each step below states the rule
now, the rule it becomes, the programs whose meaning changes, and the code it
deletes. Each is a commit that leaves every check green; a step that adds more
than it deletes is reconsidered.

## 1. Opening a record defines its names (done)

Now: `[..] = r` binds each of `r`'s fields, but checking treats a field named
like a function in scope as a write to that function and refuses it
(`r = [map = 1]; [..] = r` is "replacing a function requires an existing
explicit function contract"), while `map = r.map` is accepted. That is why a
record defining its own `V` cannot be opened now that the prelude has the
combinators.

Becomes: `[..] = r` is `x = r.x` for each field `x`: a definition, as the
same name written there would be. Nothing that ran before changes; programs
the checker refused are accepted.

## 2. A record is a block's bindings (done)

Now: a written record already runs as a block's bindings
(`[f n = g n, g n = n + 1]`, `[Box = 5, b = Box]` gives `b = 5` as
`{ Box = 5; b = Box }` does; `True` in `[True = 5, b = True]` is a literal, not
a name, in a block too). The records the language's own expansions make
(`c ? a : b`'s handlers, selections, updates) were lambdas binding each field
for those after it, a second rule no expansion wants: their values never name
their own fields, and `c ? d : True` saw a field `True`.

Becomes: a record an expansion makes is `intrinsics.record` given its pairs,
binding nothing; a written record is a block's bindings. Deletes the nested
lambdas and the second way `c ? a : b`'s handlers were read.

## 3. A function sees values, not how they were written (done)

Now: `guard` and `assert` quote their argument's source
(`intrinsics.source`): `guard (n < 100)` fails with `"guard failed: n < 100"`,
`guard (n < 100 && True)`, which fails for the same `n`, with another message.

Becomes: a function receives values only; code is handed over only as a
written list (`[x + 1]`), the quote. `guard c` fails with `"guard failed"`
and `assert c x` with `"assertion failed"`, the run adding where the call is,
which says which condition failed. A program wanting its own message writes
it (`unless (n < 100) (Err "too big")`, as the library already shows).
Deletes `intrinsics.source` from the run, the checker and the docs, and
`assert` is the prelude's; a failure with no place of its own points at the
innermost expression of the program running it ([errors](errors.md)), which
gives `fail "x"` a place it lacked. Changes: the messages, in the showcase and
the tests that print them.

## 4. Clause order: kept as it is (decided)

The rule: each call tries first the clause that takes its value as it is,
then one that converts it (a typed pattern converts: `(x : Int8)` takes 5,
`(x : Pos)` a plain 3, `Percent (x : Float)` 150), then by the most specific
pattern. The order depends on the value, so the tree runner reads it as a host
leaf.

Both fixed orders were built and measured. Converting with the most specific
first changed 23 tests to read wrong (`f 3` taking `Small` over `Int`,
`1 ~ [(x : Float) -> .., (x : Int) -> ..]` taking `Float`); a catch-all then
beat a converting typed clause (48). Typed patterns that never convert gave
the dispatch wanted, but broke conversion where no clause competes (89):
`Percent 150` for a `Float` field, typed bindings
(`[(a : UInt8), b] = [3, 3]`), the library's `take` and `drop` on `UInt`, and
`Char` from `Int`. The user chose to keep the ranking by value: it is the one
rule that gives every one of those its meaning.

## 5. The run needs the checker only for what types alone decide

Now: the run reads the checker's inferred types by source position in three
places: a typed pattern chooses by the argument's inferred type
(`f (xs : List Int)` and `f (xs : List String)` given `[]`), an undecided
`return` takes the monad its context has, and a list of `Char`s a call
returns is named a `String`.

Becomes: a typed pattern tests the value, as `v : T` does, never its inferred
type. The other two are what
Haskell's types alone decide (a `return` has no value to ask), so they stay,
read through one function (`elaboration`, which the tree runner already
uses) instead of three lookups. Changes: about 19 tests where a static type
ruled a clause out (one core, step 5, counted them), each listed and judged.
Deletes the typed-pattern lookup of inferred types and the session's pattern
types table.

## 6. Every function runs as a tree

Now (the tree runner, `apn --sk`): a block and a record of definitions run
as closures.

Becomes: a block is lambdas (`{ x = e; rest }` is `(x -> rest) e`, a
definition that uses itself `fix`, names that use each other one `fix` over
the record of them), as [lambda calculus](lambda.md) already writes it, so
records (step 2) are too; the showcase is in the comparison (step 3). The
clauses' order stays a host leaf (step 4). The checker keeps typing a block as a scope, which
generalizes its definitions as `let` does: only the trees read the lambdas.

## Order

1, then 2 (records rest on blocks), 3, 4 (kept as it is), 5, and 6 last, as
it rests on all. Steps 3 and 5 change what programs mean; their commits list
every changed result.
