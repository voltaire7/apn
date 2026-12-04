# Plan: one rule for functions and types, and the lambda core

A working plan, not a description of the language: [semantics](semantics.md)
says what programs mean. It records what was decided, what was rejected, and
the steps left, so work can resume without the conversation that led here.
Delete each step from this page when it is done, and the page when all are.

Last state: `master` at `0fbd4df` ("Functions join with |; a constructed value
takes one function per constructor; docs/lambda.md"), all checks green.

## Decided and done

- `f | g` on functions joins their clauses, tried most specific first:
  `f p = a; f q = b` is `f = (p -> a) | (q -> b)`, and `x ~ alts` gives what
  the joined alternatives applied to `x` give. Both sides must be functions
  written as clauses, given no arguments yet, taking as many arguments.
  (`src/interp.ts`: `joinedFunctions`, `writtenFunction`; per-clause `env` on
  `DefClause` in `src/types.ts`; `choose` uses each clause's own env.)
- A lambda right of `|` is parenthesized: `p | g -> e` is a guarded lambda
  (`src/parser.ts`, the judge in `parseOperators`).
- The checker types a union of functions as an overload of their choices
  (`src/type-checker.ts`, the `union` intrinsic's typing).
- A constructed value applied to one function per constructor of its type,
  in declaration order, is its constructor's function applied to its fields
  (Scott encoding): `Some 123 (y -> y) 0` is 123. Runtime: `Interpreter.cases`,
  reached from `builtinGet`; checker: `casesType`, reading the constructors
  from the `constructors` closure stored on the declared variant type in
  `declare` (so imported types work).
- A Bool is a constructed value of `Bool = True | False` for the Scott rule
  (`construction` in `src/interp.ts`; the prelude's `get True`/`get False`
  clauses are gone). The rule ranks as the clause `get (C fields) h`: only a
  program's `get` clause naming the constructor takes it (`namesConstructor`;
  the checker's `getTags`). A partly applied value shows as itself
  (`True 1`); two such are not `==` (a builtin carrying its own code).
- Every named refinement is a named subtype its values carry, lists too
  (`xs : Ordered = [1,2]`: `typeOf xs` is `Ordered`, `Ordered <= [Int,Int]`
  is `False`); arithmetic keeps the name and checks each result, other
  functions give plain values; an unnamed refinement stays a set. (Run:
  `namedValue`; checker: `namedSubtype`, `asType` for a list of types,
  `monadicType` falling back to the base's instances.)
- A function's set is its clauses, in no order: `f <= g` when every clause
  of `f` is one of `g`'s written alike, `f & g` the clauses both have, `==`
  both ways round (`clausesWithin`, `sameClause`, `sharedClauses` in
  `src/interp.ts`); a builtin's set is itself. A more general clause does
  not cover a specific one yet (`(0 -> 0) <= x -> x` is `False`).
- A function is taken apart into its code by `Lambda p b` (pattern and body,
  each a code list of one item, in the function's scope), and
  `Lambda [p] [e]` builds `p -> e` (`intrinsics.lambda`,
  `intrinsics.clause`; `clauseOf`, `lambdaOf` in `src/interp.ts`). Several
  patterns are parameters (`Lambda [x,y] [e]` is `x, y -> e`); taken apart,
  a function gives all its parameters, through the lambdas written in its
  body (`x -> y -> e` gives `[x,y]` and `[e]`), so a list pattern counts them
  and no rule of the interpreter's own is needed; `->` is `Lambda`'s sugar, so
  code compares and takes apart as that expansion (`asLambda`, `flatLambda`,
  one reader for `==` and the matcher): `Lambda [x] [Lambda [y] [x]] ==
  x -> y -> x`, with `Lambda` what it means where written, as a written list
  is `::` there (`preludeCons`); a definition
  given some arguments is what remains. `Takes`, `Gives` and `intrinsics.inputOf` are
  gone (each gave back the whole value, so took nothing apart). Along the way:
  functions compare by clauses whatever their storage (a definition against a
  lambda), a clause of several parameters compares as the curried one, and a
  call that reads code (`READS_CODE`, now with `Lambda`) reads all its
  arguments as code. A function ascribed a type it already has is itself when
  its result type is not tied to its input (`conform`).
- `docs/lambda.md` translates the syntax to lambdas, combinators included, and
  names what the host supplies; `tests/lambda-test.ts` runs each translation
  beside its form.

## Rejected (do not bring back)

The user rejected these explicitly; each was built and discarded:

- **Types as conversion functions**: `Int 5` meaning `5 : Int`, `map Int32 xs`
  converting each item, `(Int | String) "a"`. Wrong because a type takes no
  value: `Int32` has arity 0 and `Int32 5` would give it two arities (see
  "One arity per name" in AGENTS.md). Types are functions that do not
  evaluate, like constructors, not functions that check.
- **Type-first typed patterns**: `(Vec n a xs)`, `(Int y) = 7`, `(t x)`,
  `((Int) x)`. The one spelling is `(xs : Vec n a)`; the others stay the
  errors "a typed pattern writes its type after the value". (`--loose` was
  suggested as a way to allow them; not wanted unless the user asks again.)
- **`Takes` and `Gives`**: `Takes Int (x -> Gives (x + 1))` needs `->` to be
  equivalent to `->`, and both views gave back the whole value. Replaced by
  `Lambda`.
- **`Lambda`'s nesting written in the prelude** (`p :: rest ->
  intrinsics.lambda [p] [Lambda rest body]`, the native taking one pattern):
  it only worked with a new interpreter rule (a name in code holding code
  stands for that code), so it moved complexity instead of removing it.
  Binding several names is the same act as binding one, and the parser
  already reads `p, q -> e`: `Lambda = view intrinsics.lambda
  intrinsics.clause`, the native taking the patterns.

## The model

Every value is a set, and `|`, `&`, `<=`, `==` are union, intersection,
inclusion and equality of its elements ([values are sets](semantics.md#values-are-sets)).
The goal is that functions and types follow **one** rule:

- A **function** is a set of **clauses**: pattern (and guard) to body.
- A **type** is a set of **patterns**: a function with no bodies, which
  never evaluates. `Option a = Some a | None` is the union of its
  constructors' patterns; `Positive = (n : Int) | n > 0` is one guarded
  pattern; `Int | String` the patterns of both. A type is never applied to
  a value: `x : T` asks whether `x` matches `T`'s patterns (the checker's
  judgment, or the run's where the checker could not decide).

The one rule, shared by both: `a <= b` when every clause (pattern) of `a` is
covered by one of `b`: `b`'s pattern takes every argument `a`'s does
(`takesAll` in `src/ast.ts`, which ranking already uses), with no guard or
the same guard, and, for functions, the same body written alike (as `==`
compares bodies today, `sameCode`). A type's "body" is the value itself, so
for types only the patterns count. Then:

| | Function (clauses) | Type (patterns) |
| --- | --- | --- |
| `a \| b` | the clauses of both, most specific first | the patterns of both |
| `a & b` | the clauses both have | the values both patterns take |
| `a <= b` | every clause of `a` covered by one of `b` | every value of `a` is one of `b` |
| `a == b` | `a <= b` and `b <= a` | the same |

Examples that must hold:

```apn
f = (0 -> "zero") | (n -> "many")
(0 -> "zero") <= f                  # True: f has that clause
f & (0 -> "zero")                   # 0 -> "zero"
((n -> "many") | (0 -> "zero")) == f    # True: clause order is not part of it
Positive <= Int                     # False: a named refinement is a type of its own
(Some 1 -> 1) <= ((Some x -> x) | (None -> 0))   # False: bodies differ (1, x)
```

Mixing the two (`Int | (x -> x)`, `Int <= (x -> x)`) stays an error: only
contrived programs reach it (KISS in AGENTS.md).

## Steps

Run the whole workflow (AGENTS.md) after each step and commit it on its own.
Deno may be missing in a fresh container: install Deno 2.8 or newer and put
it on `PATH` before `./apn` or `deno test`.

### Next: data is lambdas (decided; to discuss more before building)

Built so far: the record form of 1 and 4. A constructed value, a Bool too,
applied to a record of functions by constructor gives its own's applied to
its fields (`Interpreter.cases`, `construction`; the checker's
`handlersType`, the union of what each gives); `c ? a : b` is
`truthy c [True = a, False = b]` (`ternaryExpansion`, `boolSelection`). For
that: a bare capitalized name on the left of `=` always defines it, never a
pattern (`evalDef`, the checker's `defineClauses`), `True`/`False` there being
names (the lexer's last pass), and a backticked name that is a name is an
error. Patterns as application (2) is built too: a constructor pattern
matches through `construction`, the definition `cases` applies handlers by;
`tag` and `untag` left the language (`intrinsics.tag` remains as what a
constructor's `_` is, written by the parser), and a view's matcher takes a
constructor's values apart by its pattern (`view Box (Box x -> [x])`), the
checker typing its fields from the value matched. Numbers as data (3) is
built by one rule rather than by moving `Z` and `S` into the interpreter:
any value but a record or map, given a record of functions, is taken apart by
the first key whose pattern (the constructor or view it names, given a field
for each it takes: `keyPattern`) matches it, so `5 [Z = 0, S = k -> k]` is 4
and `[1,2] [Cons = x -> xs -> x, Nil = 0]` is 1; a record no longer indexes a
list (`xs [a = 0]` and its assignment are gone). Lists are data the same way:
`intrinsics.cons` is a constructor native (`CONSTRUCTOR_NATIVES`), `[]` the
value of the constructor of none, and a name bound to a constructor is spelled
in a pattern as the constructor is (`constructorPattern`: `Cons x xs` is
`x :: xs`, `Nil` is `[]`), so the cons and nil roles are gone. Left: what
becomes of `view` (`Lambda`, `Z` and `S` are views); and whether a
hand-written `h -> h.Circle 1` may be `==` to `Circle 1`.

Decided by the user: data is functions (the Scott encoding), so `tag`, `untag`
and `view` go, and features come from syntax over `->`. What stays primitive:
`->` (binding a name in code's scope), reading a function's code (`Lambda`'s
matcher, the quote), and the identity of a constructor's values (below).

**1. `_` is the handler call.** In a constructor's body, `_` is the value that
hands its fields to the function its constructor names in a record of
functions (the decision in 4):

```apn
Box x = _                    # Box x = h -> h.Box x
Option a = Some a | None     # Some x = h -> h.Some x; None = h -> h.None
```

A constructor with logic (`Percent (Float x) = x > 100 ? Percent 100.0 : _`)
keeps its meaning, `_` being that lambda. The run keeps storing values as
`variant` objects, as the intrinsics rule allows ("may only store or compute
it faster"); they must behave exactly as these lambdas. `Interpreter.cases`
(a value applied to handlers) is that behavior today, by position
(`Some 123 (y -> y) 0`); it becomes the record form
(`Some 123 [Some = y -> y, None = 0]`) and the definition of patterns rather
than a rule beside them.

**2. A pattern is the value applied.** A constructor pattern is the value
applied to a record of functions, its constructor's taking the fields and
every other one the next clause:

```apn
f (Some y) = y + 1
f None = 0
# is: f o = o [Some = y -> y + 1, None = 0]
```

Nested and literal patterns (`Some 1`, `Some (Some x)`) fall to the next
clause from inside their handler; ranking (`clausePlaces`) and exhaustiveness
are unchanged. Implement as the meaning of constructor patterns in
`matchPattern` (and the checker's), deleting the `tag`/`untag` path, never as a
second path beside it.

**3. Numbers and functions.** A number is `Z | S UInt` data: `Z` and `S k`
take it apart as constructors do, given a record of functions or in a pattern
(built, with `Z` and `S` kept as the prelude's views, the run storing numbers
as `bigint`). Functions keep `Lambda` (its matcher is the quote). A
program's own views over values that are not data (`Nat` in
`docs/semantics.md`) have no pattern spelling left: they become functions
applied to handlers. Decide with the user what happens to `view` for them.

**4. Identity: names in the code.** Decided by the user (option B): a
constructed value's code names its constructor (`h -> h.Box x`), so
`Box 1 != Wrapper 1` because they are written differently, and `==` keeps one
rule, "written alike": `(+ 1) == x -> x + 1` and
`Lambda [x] [Lambda [y] [x]] == x -> y -> x` stay `True`. Rejected: identity by
where code was written (it would make those two `False`) and purely
structural data (`Some 1 == Ok 1`, `None == False`, named types like `UserId`
no longer distinct, values printed without names).

### Lambda: what it does not take apart yet

Each needs a decision; the user leaned as noted.

- **Code compared as code.** In `Lambda [x] [x]` the two `x` are one name, so
  they must be equal, and today that compares the two pieces of code by value,
  which fails (`a` in `a -> a` has no value: "unbound variable"). The user
  wants a repeated name in a pattern over code to mean the same code, written
  alike, and a literal pattern (`Lambda _ [0]`) the literal written. Do it
  only as a rule for all code (how two pieces of code compare everywhere),
  never as a branch for `Lambda`: the user rejected that special case.
- **A checker quirk.** `[Lambda [x] [x] == x -> x]` is rejected ("unbound
  variable x") although `Lambda [x] [x] == x -> x` alone and
  `k = Lambda [x] [x]` then `[k == x -> x]` are fine: the names `Lambda`
  reads as code leak out of an `==` inside a list item. Find where, and fix it
  for every call that reads code.
- **`READS_CODE` is a list of names** (`src/natives.ts`: `debug`, `toAST`,
  `Lambda`, ...) whose arguments the checker reads as code: a set of names
  treated apart, which AGENTS.md rule 6 forbids. The general rule: a call
  reads an argument as code when the function's parameter takes code, a fact
  of the function's type, not of its name.

- **Guards.** The user wants `p | g -> e` to be sugar over a function
  (`p -> guard g e`, a failed guard giving the value a non-matching clause
  gives, the interpreter's `nomatch`, named in the prelude). Three problems
  found: the prelude already has a monadic `guard condition` (one argument),
  so `guard c e` would give the name two arities (reuse the monadic one, a
  clause body then being in a monad where a failed guard is no match, or
  pick another name); a guard moved into the body loses its ranking (today a
  guarded clause is tried before an unguarded one with the same pattern, and
  in a definition an equivalent pattern replaces the earlier clause); and the
  parser rejects both `[n | n > 0]` (`|` and `>` share a level) and
  `[n | (n > 0)]` ("unnecessary parentheses"), an inconsistency to fix in
  any case. Until then a clause guarded after its last pattern matches no
  `Lambda`.
- **Several clauses.** A function of several is `Lambda .. | Lambda ..`, but
  in a pattern `|` is the guard, so `(g | h)` cannot take it apart. Today it
  matches no `Lambda`.
- **Builtins.** The user expects a builtin's pattern too: its `Lambda` should
  be the definition `docs/intrinsics.md` gives it (those definitions would
  have to be where the run can read them, in `lib/`). Today a builtin matches
  no `Lambda`.

### Potential direction: foreign code as a function's body

What no APN definition gives (effects, `isFunction`, `tag`) could be a
function whose body is JavaScript: one host function taking source and
giving a function, as C functions come in through `ffi.function` today, so
`Lambda p b` on `print` gives its pattern and its source. The checker never
runs such a body (effects), so it is `Dynamic` or an action there. Natives
are cases of one `switch` in `src/interp.ts` today; each would become a
function of its own first.

### Potential direction: refinements proved by a solver

Today a refinement is checked: statically on values the checker knows
(`(-3 : Positive)`), else when the program runs (`xs + [5,0]` fails then).
Idris instead asks for proofs (`Sorted xs` as a type of proof terms), which
APN cannot trust: infinite recursion is intended, so `p = p` would prove
anything. A middle way (Liquid Haskell's): the checker hands the conditions
on values it cannot run to a solver, which proves them or names a
counterexample, with no proofs written by the program. Not started; a
project of its own.

### Functions as SK terms (decided as the meaning, not the run)

Decided by the user: `S` and `K` are what a program means (`docs/lambda.md`,
"Combinators: what a program means"); `->` is their sugar, and the
interpreter keeps running closures as the faster way to compute the same.
Running on trees for real was not chosen. What follows below was the option
as first written; the pattern form of taking a tree apart is not built.

#### The option as first written

If a function is an SK term, it is its own code, and a program takes it apart
as data. Terms are a tree of three constructors, one arity each (writing
`(K x)` or `(S x y)` as patterns would give `S` and `K` several arities):

```apn
size S = 1
size K = 1
size (App f x) = size f + size x
size (App (App S K) K)      # 3: x -> x
```

A function value, evaluated as far as it goes, is one of `S`, `S x`, `S x y`,
`K`, `K x`. Gains: no quote primitive (code as data is every function's own
tree), and `==`, `<=`, `&` on functions become data operations. Costs:
different trees act alike (`S K K` and `S K S` are both `x -> x`; APN already
accepts this, `(+ 1) == x -> 1 + x` is `False`); the translation from `->`
becomes observable, so the language must fix one; names are lost unless the
source is kept for printing and errors. Not started; the user wants it
recorded as an option.

### Rules left to merge

Found while planning; each is a rule that a more general one could replace.
Each changes meaning somewhere, so each needs the user's yes before code.

| Rule today | Could become | Note |
| --- | --- | --- |
| Applying a list, string or record indexes it (`xs 0`, `r "x"`); applying data is Scott elimination | one of them | lists are `Cons`/`Nil` data, so Scott would make `xs c n` the match; indexing is the convenient one. The user's call |
| Typed patterns decide by the type the checker inferred (`(xs : List Int)` matches `[1,2.5]`), and clauses with equivalent patterns and different result types overload on the result | the checker picks the clause and passes it explicitly (as Haskell's type classes do) | the run stops depending on inference; large |
| `x : T` is membership, plus a declared conversion (`to` clauses) | membership only, conversions by name | changes `(1 : Float)` and the fixed-width types; ask |
| `Mutable` and `Pointer` take values where other types take types (`CONSTRUCTING_TYPES`) | constructors of their own | small |
| Record access and update are parser nodes, not `{ [..] = v; e }` | the expansion | needs names known before the run (see core.md, Records) |
| The interpreter and the checker each implement every surface form | one core both read | step 5 |

Not edge cases, by design: the layout and spacing rules, truthiness, infinite
recursion, structural (not extensional) function equality.

### 5. Later: one core, two programs over it

A project, not a step: translate the surface once to a small core (lambdas,
clauses, `tag`, host names) and have the run and the checker each read only
the core. Today `src/interp.ts` and `src/type-checker.ts` (about 9,500 lines)
each handle every surface form. The checker then is "the program over the
program", and could in time be written in APN over code as data. Propose it
with a written design before any code.

## How to work with this user

- Make no semantic change they did not ask for; when a request implies one
  (a pattern, a spelling, a message), say so and ask once.
- Do not over-ask: decide what has a conventional answer.
- Explain simply, with short examples.
- Few rules: one general rule beats several special ones; features should
  come out of existing syntax, not new intrinsics.
- Infinite recursion is intended; never add termination checks.

## Things learned the hard way

- `a b -> e` is one typed parameter (`b` of type `a`); two parameters are
  `a -> b -> e` or `a, b -> e`.
- `[even, odd]` with single names is written `[even,odd]` (comma spacing).
- `(None : Option Int)` alone on a right side is "unnecessary parentheses":
  write `n : Option Int = None`.
- `renderString` prints `["a","b"]`; `print` prints `["a", "b"]`.
- `x : T` is parsed as the application `T x` marked `ascribed`; the run's
  ascription is `typeValue(valuesType(type), value)`.
