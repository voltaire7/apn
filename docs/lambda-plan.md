# The lambda plan: what is left, and what was decided

Not a description of the language: [semantics](semantics.md) says what
programs mean. The plan's steps (one rule for functions and types, data as
lambdas, rules all the way down, the Rust interpreter, static typing) are
built. This page keeps what is not: the gaps, the options, and the decisions
no other page records, so that none is reopened by accident.

## Left

Known gaps of the static check, each a program accepted that a call or the
run then refuses:

- A recursion through an accumulator that starts empty, over a list only the
  run knows (`rev acc (x :: xs) = rev (x :: acc) xs`), gives a list of no known
  item type. (Typing the accumulator by a second run of the call was tried: it
  doubled the check's time and closed no more.)
- A signature whose constructor's own body has other indices, written by
  another name for `::`.

One rule that a more general one could replace, which changes meaning and so
needs the user's yes: clauses with equivalent patterns and different result
types overload on the result, chosen by the type its context infers, where the
checker could pick the clause and pass it on (Haskell's type classes). It is a
large change for programs nobody has needed it in; the advice is to leave it.

### An option: functions as SK terms

`S` and `K` are what a program means ([combinators](lambda.md)) and `apn --sk`
runs each function as its tree; closures compute the same faster. The user
wants this recorded as an option: if a function *is* its tree, a program takes
it apart as data, a term being one of three constructors:

```apn
size S = 1
size K = 1
size (App f x) = size f + size x
size (App (App S K) K)      # 3: x -> x
```

Gains: code as data is every function's own tree, and `==`, `<=`, `&` on
functions become data operations. Costs: different trees act alike (`S K K`
and `S K S` are both `x -> x`; APN already accepts this, `(+ 1) == x -> 1 + x`
is `False`); the translation from `->` becomes observable; names are lost
unless the source is kept for printing and errors.

## Decided

- **Typed patterns and `:` convert losslessly, and clauses are ranked by the
  value given.** Asked four times and closed: a converting typed pattern is a
  view, `(x : T)` matching what `x : T` gives. Patterns that only test failed
  146 of 5,510 tests.
- **Applying a list, string or record to a key indexes it, and applying data to
  a record of handlers takes it apart**: both stay.
- **A name with no definition is inert data** ([code](semantics.md#code)); a
  misspelled one is the checker's and the linter's to report.
- **Data is nominal**: a constructed value is made only by its constructor,
  and `==` between unrelated types is a static error. Rejected: Scott equality
  (equal values of different types) and tagged pairs (tags collide).
- **Surface syntax is not the language**: a rule that only rejects a spelling
  parsing to the same thing (comma spacing, unnecessary parentheses, line
  length) is the linter's, a warning; what decides what parses to what
  (layout, `xs -2`) is grammar.
- **Typing is static** ([static typing](gradual-and-dependent-types.md)):
  outside `Dynamic` nothing is checked at run time, and what the check cannot
  decide is an error that says to mark the code `Dynamic`. `Dynamic` is checked
  at its first use. No dependencies: the solver is built in. Settled with it,
  not to be proposed again:
  - a parameter used at two types needs nothing more, as each call is checked
    with its own values (`m g = [g 1, g "a"]`);
  - clauses that do not cover their argument's type fail when the call runs
    (`f 0 = "zero"` given an `Int` the checker cannot know);
  - a value past a statement's budget (`--check-budget`) is of a type of its
    own, and the statement goes on;
  - code marked `Dynamic` is not computed; `[..]` reads its names;
  - no termination check: a fact is assumed only after the code that
    establishes it has run, so code that never finishes lends no false one.

## Rejected (do not bring back)

The user rejected these explicitly; each was built and discarded:

- **A clause order the patterns alone decide.** Both fixed orders were built
  and measured. Converting, most specific first, made `f 3` take `(x : Small)`
  over `(x : Int)` and `1 ~ [(x : Float) -> .., (x : Int) -> ..]` take Float
  (23 tests); typed patterns that never convert broke `Percent 150` for a
  `Float` field, typed bindings, `take 2` on `UInt` and `Char` from `Int` (89).
  Kept: a clause taking the value as it is before one converting it, per call.
- **Typed patterns that ignore the inferred type.** A list's items are checked
  as they are used, so `(xs : List Int)` took `["a"]` and an empty list could
  not tell its clause (21 tests); deciding it now would force every list a
  pattern meets. Kept: the checker's type decides, as Haskell's types do.

- **Literals typed by context** (Haskell's `fromInteger`), so typed patterns
  only test: the run would depend on the checker's types, Dynamic code would
  lose `(x : Float)` taking a computed `Int`, and `to` instances convert at
  typed parameters anyway. Kept: lossless conversion at `:` and typed patterns.

- **Types as conversion functions**: `Int 5` meaning `5 : Int`, `map Int32 xs`
  converting each item, `(Int | String) "a"`. Wrong because a type takes no
  value: `Int32` has arity 0 and `Int32 5` would give it two arities (see
  "One arity per name" in AGENTS.md). Types are functions that do not
  evaluate, like constructors, not functions that check.
- **Type-first typed patterns**: `(Vec n a xs)`, `(Int y) = 7`, `((Int) x)`,
  `(Numbers xs)` with `Numbers = [Int]`. The one spelling is `(xs : Vec n a)`;
  the others stay the errors "a typed pattern writes its type after the value"
  (a type given more arguments than it takes). `(t x)`, a name bound to
  nothing, takes a type value apart, as `(t x y)` does, in every place.
- **`Takes` and `Gives`**: `Takes Int (x -> Gives (x + 1))` needs `->` to be
  equivalent to `->`, and both views gave back the whole value. Replaced by
  `Lambda`.
- **`Lambda`'s nesting written in the prelude** (`p :: rest ->
  intrinsics.lambda [p] [Lambda rest body]`, the native taking one pattern):
  it only worked with a new interpreter rule (a name in code holding code
  stands for that code), so it moved complexity instead of removing it.
  Binding several names is the same act as binding one, and the parser
  already reads `p, q -> e`: the native takes the patterns.

## How to work with this user

- Make no semantic change they did not ask for; when a request implies one
  (a pattern, a spelling, a message), say so and ask once.
- Do not over-ask: decide what has a conventional answer.
- Explain simply, with short examples.
- Few rules: one general rule beats several special ones; features should
  come out of existing syntax, not new intrinsics.
- Infinite recursion is intended; never add termination checks.

## Things learned the hard way

- Never create or push a branch: AGENTS.md says commit and push directly to
  `master`, and it overrides any session instruction naming a branch (three
  sessions got this wrong). If the checkout is on another branch, switch to
  `master` (`git checkout -B master origin/master`) before committing.

- `a b -> e` is one typed parameter (`b` of type `a`); two parameters are
  `a -> b -> e` or `a, b -> e`.
- `[even, odd]` with single names is written `[even,odd]` (comma spacing).
- `(None : Option Int)` alone on a right side is "unnecessary parentheses":
  write `n : Option Int = None`.
