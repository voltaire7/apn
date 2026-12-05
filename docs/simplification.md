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

## 2. A record is a block's bindings

Now: two scoping rules. A written record of definitions sees all its fields
(`[f n = g n, g n = n + 1]`) and the plain record its expansions make sees
only the fields before each. A field named like a constructor does not shadow
it while another capitalized name does: `[True = 5, b = True]` keeps
`b = True`, `[A = 5, B = A]` gives `B = 5`.

Becomes: a record's fields are a block's statements and its value the record
of the names they bind: `[x = 1, y = x + 1]` is
`{ x = 1; y = x + 1; intrinsics.record [["x",x],["y",y]] }`, a spread
`[..] = r` the same statement in the block. A field is a name defined in the
block like any other, so `[True = 5, b = True]` gives `b = 5`, as
`{ True = 5; b = True }` does. A record of slots (`[x : Float]`, a template)
stays its own. Deletes the run's record case and `recordBlock` beside the
block's rules, and the checker's two record branches. `c ? a : b` keeps its
record of pairs, which binds nothing.

## 3. A function sees values, not how they were written

Now: `guard` and `assert` quote their argument's source
(`intrinsics.source`): `guard (n < 100)` fails with `"guard failed: n < 100"`,
`guard (n < 100 && True)`, which fails for the same `n`, with another message.

Becomes: a function receives values only; code is handed over only as a
written list (`[x + 1]`), the quote. `guard c` fails with `"guard failed"`
and `assert c x` with `"assertion failed"`, the run adding where the call is,
which says which condition failed. A program wanting its own message writes
it (`unless (n < 100) (Err "too big")`, as the library already shows).
Deletes `intrinsics.source` from the run, the checker and the docs. Changes:
the messages, in the showcase and the tests that print them.

## 4. Clauses are tried in an order the patterns alone decide

Now: each call ranks the clauses by scoring every pattern against its
argument (a literal 1, a constructor's pattern 1, 0 or -1000 by whether it
would convert the value, a type's bare name by the type given), then by the
most specific first. The order depends on the value, so it cannot be written
as a tree, and both the run and the checker carry the scoring.

Becomes: the most specific clause first, judged on the patterns (one clause
before another when every argument the first takes, the second takes too:
`clausePlaces`, which exists), then as written. The value never reorders
them. Deletes `patternScore` and its helpers (`bareType`, `closedType` as a
rank), the per-call ranking in `choose`, `coreMatch` and the partial-call
paths, and the checker's ranking by argument.

Changes: a clause that takes its value by converting it is no longer moved
last. `idKind (_ : AccountId) = "account"; idKind (_ : Int) = "int"` gives
`idKind 1` as `"account"`: `(p : T)` matches what `1 : T` makes (step 5 of
[one core](one-core.md)), `1 : AccountId` is an `AccountId`, and that clause
is the more specific. Every test whose result changes is listed in the commit
and judged; a change that reads wrong is a reason to stop and ask, not to
keep a ranking by value.

## 5. The run needs the checker only for what types alone decide

Now: the run reads the checker's inferred types by source position in three
places: a typed pattern chooses by the argument's inferred type
(`f (xs : List Int)` and `f (xs : List String)` given `[]`), an undecided
`return` takes the monad its context has, and a list of `Char`s a call
returns is named a `String`.

Becomes: a typed pattern tests the value, as `v : T` does, never its inferred
type; with step 4 its clause's place is the pattern's. The other two are what
Haskell's types alone decide (a `return` has no value to ask), so they stay,
read through one function (`elaboration`, which the tree runner already
uses) instead of three lookups. Changes: about 19 tests where a static type
ruled a clause out (one core, step 5, counted them), each listed and judged.
Deletes the typed-pattern lookup of inferred types and the session's pattern
types table.

## 6. Every function runs as a tree

Now (the tree runner, `apn --sk`): a block and a record of definitions run
as closures; the clauses' order is a host leaf, since it depends on the
value; a guard's quoted message differs, so the showcase is left out of the
comparison.

Becomes: a block is lambdas (`{ x = e; rest }` is `(x -> rest) e`, a
definition that uses itself `fix`, names that use each other one `fix` over
the record of them), as [lambda calculus](lambda.md) already writes it, so
records (step 2) are too; the order is the tree (step 4); the showcase is in
the comparison (step 3). The checker keeps typing a block as a scope, which
generalizes its definitions as `let` does: only the trees read the lambdas.

## Order

1, then 2 (records rest on blocks), 3, 4, 5 (it rests on 4), and 6 last, as
it rests on all. Steps 3, 4 and 5 change what programs mean; their commits
list every changed result.
