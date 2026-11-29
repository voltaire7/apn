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
- A function's set is its clauses, in no order: `f <= g` when every clause
  of `f` is one of `g`'s written alike, `f & g` the clauses both have, `==`
  both ways round (`clausesWithin`, `sameClause`, `sharedClauses` in
  `src/interp.ts`); a builtin's set is itself. A more general clause does
  not cover a specific one yet (`(0 -> 0) <= x -> x` is `False`).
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
- **`Takes Int (x -> Gives (x + 1))` as a way to build a function**: a form
  equivalent to `->` that needs `->` inside it is pointless.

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
Positive <= Int                     # False: a refinement is a type of its own (step 3)
(Some 1 -> 1) <= ((Some x -> x) | (None -> 0))   # False: bodies differ (1, x)
```

Mixing the two (`Int | (x -> x)`, `Int <= (x -> x)`) stays an error: only
contrived programs reach it (KISS in AGENTS.md).

## Steps

Run the whole workflow (AGENTS.md) after each step and commit it on its own.
Deno may be missing in a fresh container: install Deno 2.8 or newer and put
it on `PATH` before `./apn` or `deno test`.

### 3. Refinements: every refinement is a type its values carry

Decided by the user: rule B everywhere. A refinement's point is an invariant
that travels with the value: every operation keeps it or fails, as `Int32`
does. "Check once and forget" (today's list refinements) is what a guard
already does (`f (xs : [Int,Int]) | ordered xs = ...`), so nothing is lost.

Today (`docs/semantics.md`, "Refinement types"): a named refinement of a
scalar is a named subtype (`Positive <= Int` is `False`, values carry the
name); any other refinement is a subset (`Ordered <= [Int,Int]` is `True`,
`typeOf ([1,2] : Ordered)` is `[Int,Int]`, `isType Ordered [1,2]` is `True`).
Wanted, for `Ordered = ([a,b] : [Int,Int]) | a <= b`:

```apn
xs : Ordered = [1,2]
typeOf xs               # Ordered
isType Ordered [1,2]    # False: a plain list until ascribed
Ordered <= [Int,Int]    # False, as Positive <= Int
xs 0                    # 1: read as its base is
f [a,b] = a + b
f xs                    # 3: patterns take it as its base
xs + [5,0]              # error: [6,2] is not Ordered (results checked again)
```

Where: `Interpreter.namedValue` (`src/interp.ts`) makes a named refinement a
named subtype only when `scalarRefinement(value)` holds; dropping that
condition makes the run carry the name, and the existing named-subtype paths
(`builtinGet` reads a subtype's value as its base's) take over. The checker
then types such a value as `Dynamic` ("Dynamic requires an explicit
conversion to Vect 2 (a | b)" for `f xs`): it needs named subtypes whose base
is a list or record, as it has them for scalars (search `base` on variant
types in `src/type-checker.ts`). Also: which operations keep the name. For
numbers it is arithmetic with itself or a plain value (`Money 1 + 1.0` is a
`Money`); the same for lists would be the operators (`+`, `++`), with
prelude functions defined by patterns (`tail`, `map`) giving plain lists.
Ask the user if that split is wanted before building it.

Then update "Refinement types" in `docs/semantics.md` (drop the "Any other
refinement" paragraph's subset rule), the tests that pin it (search
`Ordered <=`, `isType Ordered`), and state the type rule of "The model"
above for types.

### 4. `Takes` and `Gives`: building is taking apart backwards

The user's rule: anything you can take apart, you can build. So `Takes` keeps
its builder, and building what a match took apart gives the same value back.
Today it does not:

```apn
f = (x : Int) -> x + 1
g = f ~ [Takes t k -> Takes t k]
g 2                         # 3
g == f                      # False: should be True
```

The matcher gives `[intrinsics.inputOf f, (f : Dynamic)]` and the builder
makes `(k : t -> b)`, a contract around `k` (`lib/prelude.apn`, `Takes`).
Make the builder give `k` itself when `k` already takes only `t` (as `f`
does), so the round trip is the identity; check `Gives v` is `v` (it is).
Add the round trip to `tests/lambda-test.ts`. Consider writing the rule into
`docs/symmetry.md`, which lists forms spelled alike on both sides.

### Open option: functions as SK terms, taken apart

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
source is kept for printing and errors. It complements `Takes`/`Gives` (which
take a function apart by what it does) as `S`/`Z` complements a number's
value. Not started; the user wants it recorded as an option.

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
