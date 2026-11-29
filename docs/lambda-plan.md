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
- `<=` and `&` on functions are a runtime error ("cannot compare",
  "cannot apply '&'"), for now.
- `docs/lambda.md` translates the syntax to lambdas; `tests/lambda-test.ts`
  runs each translation beside its form.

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
Positive <= Int                     # True, as today
(Some 1 -> 1) <= ((Some x -> x) | (None -> 0))   # False: bodies differ (1, x)
```

Mixing the two (`Int | (x -> x)`, `Int <= (x -> x)`) stays an error: only
contrived programs reach it (KISS in AGENTS.md).

## Steps

Run the whole workflow (AGENTS.md) after each step and commit it on its own.
Deno may be missing in a fresh container: install Deno 2.8 or newer and put
it on `PATH` before `./apn` or `deno test`.

### 1. Correct `docs/lambda.md` (docs only)

Its last section, "What has no translation", is partly wrong. Replace it with:

- **Types are data**, so they are lambdas: `Vect 3 Int` is a constructor
  applied, like `Box 5`, so `k -> k 3 Int`. What is not a lambda is `:`, the
  **judgment** `x : T`: the checker decides it, a program whose input is the
  program (and whose values are types). The checker runs the same evaluator
  on what types need (`Vect (factorial 3) Int`): "lambda calculus over lambda
  calculus".
- **Actions are lambdas** of a world: `m >>= f = w -> { [a, w2] = m w; f a w2 }`,
  `return x = w -> [x, w]`. The world is a **free variable**: a name the host
  supplies and no program defines. So are the other primitives: numbers and
  their arithmetic, telling kinds apart (`intrinsics.isFunction`, `tag`), the
  effects, `fail`.
- **Code as data** is constructors, so lambdas: `[x + 1]` is a tree like
  `App (App (Var "+") (Var "x")) (Lit 1)` with the scope it was written in;
  running it is an evaluator in APN (`docs/metacircular-evaluator.md`). What
  is primitive is only the **quote**: being handed code as written.
- **`seq`** is definable: `seq a b = a ~ [Takes _ _ -> b, Gives _ -> b]`, as
  matching a view forces its value. Check it runs before writing it down.
- **SK combinators**: `->` is sugar over two constants, `K x y = x` and
  `S x y z = x z (y z)`, by bracket abstraction ([x] x = `S K K`;
  [x] e = `K e` when `x` is not in `e`; [x] (f g) = `S ([x] f) ([x] g)`).
  S and K are like UInt's `S` and `Z`: a term is data, a tree of `S`, `K`
  and applications, so code is data for free; the difference is that two
  rules rewrite it. Not a representation for the interpreter (terms grow
  large, errors and printing lose names); a fact for the page. Note the name
  clash: the prelude's `S` is the successor view; std/combinator calls the
  combinator `starling` (`S` only inside its `combinators` record).

Acceptance: the page states no claim the code contradicts; each new code
example runs (add the runnable ones to `tests/lambda-test.ts`).

### 2. Functions: `<=`, `&`, and order-free `==`, by clauses

In `src/interp.ts`:

1. Split `sameFunction` into a clause comparison `sameClause(c, ec, d, ed)`
   (params renamed alike, guard and body by `sameCode`; what the loop body
   does today) and use it from:
   - `clausesWithin(x, y)`: every clause of `x` has one in `y` it equals
     (first version: written alike, no generalization; see below).
   - `sameFunction(a, b)`: `clausesWithin(x, y) && clausesWithin(y, x)`,
     plus the existing native and applied-argument checks. Today it compares
     clause `i` with clause `i`, so `(0 -> a) | (n -> b)` and
     `(n -> b) | (0 -> a)` are wrongly unequal.
2. In `setKinds`, allow `"function"` for `<=` and `&` again (today only `|`).
3. In `subset` (`<=`): `function` gives `clausesWithin`. In
   `intersection` (`&`): a clauseFn of the clauses of `a` that
   `b` has; no common clause is an error saying so (a function of no
   clauses has no value to be).
4. Coverage with a more general clause (`(0 -> 0) <= (x -> x)`) needs the
   body compared under the substitution; leave it out of the first version
   and say so in the docs.

In `src/type-checker.ts`: `<=` and `&` on two `fn`/`overload` types give
`Bool` and the left type; find where `<=` on types is typed and add the case.

Docs: the "values are sets" table row for functions becomes "its clauses",
with `<=` and `&` filled in, in `docs/semantics.md`; the `|` paragraph there
already describes the join. Tests: extend `tests/lambda-test.ts` (the
"lambdas reject" cases for `&` and `<=` become examples) and add the examples
above to `tests/semantics-test.ts`.

### 3. Types: state the same rule

Mostly docs: in `docs/semantics.md` ("values are sets" and "type
descriptions"), say that a type is the set of its patterns and that `|`,
`&`, `<=` and `==` on types are the function rule with no bodies. The run's
containment code (the `type` kind in `subset`, union and intersection) is the
faster way to compute it and stays. Add tests that pin the correspondence on
examples: `Option a` against `Some a`'s pattern, `Positive <= Int`,
`Int | String == String | Int`. If a case disagrees with the rule, report it
to the user before changing behavior.

Open question for the user before going further: whether a constructor used
as a pattern set (`Some <= Option`, `Some | None == Option`) should hold.
Today `Some` is a function (`a -> Some a`), so `Some <= Option` compares a
function with a type, the mixed case above.

### 4. `Takes` and `Gives` (ask first)

`Takes`/`Gives` are the view that takes any value apart (a function, or
anything else); building a function is `->`'s job. Ask the user whether
`Takes` keeps a builder at all (today `Takes t k` builds `(k : t -> b)`) or
becomes a pattern only. Do not make `->` sugar for `Takes`.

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
| A Bool picks between two values by its own `get` clauses (`lib/prelude.apn`, `get True a = _ -> a`) | `Bool = True \| False` declared, and the Scott rule (a value takes one function per constructor) | deletes the clauses and the checker's Bool case in `application` |
| Applying a list, string or record indexes it (`xs 0`, `r "x"`); applying data is Scott elimination | one of them | lists are `Cons`/`Nil` data, so Scott would make `xs c n` the match; indexing is the convenient one. The user's call |
| `==` on functions compares clauses in order | order-free, `a <= b && b <= a` | step 2; a bug |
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
