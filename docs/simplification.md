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

## 5. The run needs the checker only for what types alone decide (kept as it is)

The rule: the run reads the checker's inferred types by source position in
three places: a typed pattern chooses by the argument's inferred type
(`f (xs : List Int)` and `f (xs : List String)` given `[]`), an undecided
`return` takes the monad its context has, and a list of `Char`s a call
returns is named a `String`. Each is a decision types alone make, as Haskell's
types choose an instance: elaboration.

Built and measured: a typed pattern testing only the value changed 21 tests
to read wrong. A list's items are checked as they are used (laziness: a
pattern never forces a whole list), so `(xs : List Int)` took `["a"]` and
`(x : Option Int)` `Some "a"`, and an empty list could not tell its clause.
Deciding it now would force every list a typed pattern meets, endless ones
included. The inferred type is what decides it without running the list, so
it stays. Folding the three lookups into the one function the tree runner
uses would move code, not delete it.

## 6. Every function runs as a tree (done)

Now (the tree runner, `apn --sk`): a block and a record of definitions ran
as closures.

Becomes: a block of definitions and then its value is lambdas over all its
names, given the parts of one fixed point
(`{ f = ef; g = eg; body }` is
`(t -> (f, g -> body) (t 0) (t 1)) (fix (r -> [(f, g -> ef) (r 0) (r 1), ...]))`),
as [lambda calculus](lambda.md) writes it, a function's clauses joined
wherever written; the fixed point is the host's, a cycle (`fix` written in
APN is itself a block). The checker keeps typing a block as a scope, which
generalizes its definitions as `let` does: only the trees read the lambdas.
What stays a closure: a block with an action or a pattern binding (a
do-block), one defining again a name bound outside it (a new version), and a
written record, whose value is the names it binds. The clauses' order stays a
host leaf (step 4). Every example and the showcase print the same both ways.

## Order

1, then 2 (records rest on blocks), 3, 4 and 5 (each kept as it is), and 6
last, as it rests on all. Step 3 changed what programs mean; its commit lists
every changed result.
