# Plan: one rule for functions and types, and the lambda core

A working plan, not a description of the language: [semantics](semantics.md)
says what programs mean. It records what was decided, what was rejected, and
the steps left, so work can resume without the conversation that led here.
Delete each step from this page when it is done, and the page when all are.

Last state: `master` after the Rust rewrite (step 6, done) and the decision
for static typing (step 7, the work now). Also left: the potential
directions, the rules left to merge (each needs the user's yes) and step 5.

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
  `Lambda [p] [e]` builds `p -> e` (`intrinsics.lambda`; `clauseOf`,
  `lambdaOf` in `src/interp.ts`). Several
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
  lambda), a clause of several parameters compares as the curried one. A function ascribed a type it already has is itself when
  its result type is not tied to its input (`conform`).
- `docs/lambda.md` translates the syntax to lambdas, combinators included, and
  names what the host supplies; `tests/lambda-test.ts` runs each translation
  beside its form.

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
  nothing, takes a type value apart, as `(t x y)` does, in every place. (`--loose` was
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
constructor's `_` is, written by the parser). Numbers as data (3) is
built by one rule:
any value but a record or map, given a record of functions, is taken apart by
the first key whose pattern (the constructor it names, given a field
for each it takes: `keyPattern`) matches it, so `5 [Zero = 0, Succ = k -> k]` is 4
and `[1,2] [Cons = x -> xs -> x, Nil = 0]` is 1; a record no longer indexes a
list (`xs [a = 0]` and its assignment are gone). Lists are data the same way:
`intrinsics.cons` is a constructor native (`CONSTRUCTOR_NATIVES`), `[]` the
value of the constructor of none, and a name bound to a constructor is spelled
in a pattern as the constructor is (`constructorPattern`: `Cons x xs` is
`x :: xs`, `Nil` is `[]`), so the cons and nil roles are gone.

Decided on the user's "just do the rest" (say so if any is wrong):

- **`view` is gone** (the user's call): `Zero`, `Succ` and `Lambda` are
  constructors of values the interpreter stores natively (a bigint, a
  closure), as lists and `Bool` are, each with its APN definition in
  `docs/intrinsics.md`: `construction` reads a natural as `Zero`/`Succ` (through
  the `UInt` conversion) and a one-clause function as `Lambda`, and
  `CONSTRUCTOR_NATIVES` names their constructors (`intrinsics.successor`,
  `intrinsics.lambda`). A program's own view has no spelling left.
- **Data is nominal, `==` is typed** (the user's call, option D): a
  constructed value is made only by its constructor, so `h -> h.Circle 1` is a
  function, not a `Circle`, and `==`, `:` and patterns agree. `==` between
  unrelated types is a static error (the checker's `comparable`: the number
  tower one type, a named subtype its base's, a record its pairs, types one
  kind); a side not known yet may be either. The Scott encoding stays the meaning of
  taking a value apart (`v [C = f]`). Rejected: Scott equality (it made equal
  values of different types) and tagged pairs (`["Box", 1]`, `Union "Box" 1`:
  string tags collide and are not checked).

### Lambda: what was left, and how it was settled

- **Code compared as code** (built): code with no value, because evaluating it
  needs a name it uses that is unbound where it was written, compares as
  written (`Interpreter.valueless`, `UnboundName`), for all code (`print`
  still needs values: `debug` shows code); code with a value compares by value. So `Lambda [x] [x]`
  takes `a -> a` and not `a -> b`.
- **The checker quirk** `[Lambda [x] [x] == x -> x]` was already gone; it is
  tested.
- **No code type** (replaced the code type, then the list of readers before
  it): code is passed on as any value is, and a name it leaves open is an
  error only where its value is needed (printing it, an operator, a loop
  running it), else when the run needs it; `debug`, `toAST` and `Lambda`
  take any value.
- **Builtins** (built): a native the prelude defines (`MODELED`) is that
  definition for `==`, `<=`, `&`, `|` and `Lambda` (`definitionOf`); one with
  no APN definition still matches no `Lambda`.
- **Unions** (built, the user's call): `Union` (`intrinsics.union`, a
  constructor native) takes any union apart into its members, a function of
  several clauses into its one-clause functions, `Int | String` into its
  types, and `Union xs` builds one, as `|` does; `Refine` (`intrinsics.refine`)
  takes a refinement apart into its type and condition, a name for one as its
  base. So anything a program builds it can take apart.
- **Guards are patterns** (built, the user's call): `(p | g)` is a pattern
  anywhere a pattern is, which the parser lifts into its clause's guard
  (`liftGuards`), so a clause guard stays the one representation; `Lambda`
  gives a guard on its last pattern (`[n | n > 0]`) and builds it back. The
  parser inconsistency found earlier is fixed: `[n | (n > 0)]` is no longer
  "unnecessary parentheses", since `n | n > 0` mixes `|` and `>` at one level.

### Potential direction: foreign code as a function's body

What no APN definition gives (effects, `isFunction`, `tag`) could be a
function whose body is JavaScript: one host function taking source and
giving a function, as C functions come in through `ffi.function` today, so
`Lambda p b` on `print` gives its pattern and its source. The checker never
runs such a body (effects), so it is `Dynamic` or an action there. Natives
are cases of one `switch` in `src/interp.ts` today; each would become a
function of its own first.

### Functions as SK terms (decided: the core, run as closures)

Decided by the user: `S` and `K` are what a program means (`docs/lambda.md`,
"Combinators: what a program means", which fixes the translation), and they
are the core the one-core work bottoms out at ([one core](one-core.md), step
7). The interpreter runs closures as the faster way to compute the same; a
second runner that rewrites the trees is wanted too, for testing and for fun.
What follows below was the option as first written.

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
| Applying a list, string or record indexes it (`xs 0`, `r "x"`); applying data is Scott elimination | one of them | decided by the user: keep both. A list given an index indexes; given a record of handlers it is taken apart |
| Typed patterns decide by the type the checker inferred (`(xs : List Int)` matches `[1,2.5]`), and clauses with equivalent patterns and different result types overload on the result | the checker picks the clause and passes it explicitly (as Haskell's type classes do) | the run stops depending on inference; large |
| `x : T` is membership, plus a declared conversion (`to` clauses) | membership only, conversions by name | decided by the user: keep the conversion (`x : Float = 1`, `v : Vector3 = []`, `(5 : Int32)` stay) |
| `Mutable` and `Pointer` take values where other types take types (`CONSTRUCTING_TYPES`) | constructors of their own | settled: each is a type declared alone, as `Box x = _` is (`docs/intrinsics.md`) |
| Record access and update are parser nodes, not `{ [..] = v; e }` | the expansion | needs names known before the run (see core.md, Records) |
| The interpreter and the checker each implement every surface form | one core both read | step 5 |

Not edge cases, by design: the layout and spacing rules, truthiness, infinite
recursion, structural (not extensional) function equality.

### 5. Later: one core, two programs over it

A project, not a step: translate the surface once to a small core (lambdas,
clauses, `tag`, host names) and have the run and the checker each read only
the core. Today `src/interp.ts` and `src/type-checker.ts` (about 9,500 lines)
each handle every surface form. The checker then is "the program over the
program", and could in time be written in APN over code as data. The written
design is [one core](one-core.md); nothing is built until the user agrees.

### 5b. Decided: rules all the way down (uniform laziness, free symbols)

Decided with the user; not built. It replaces the bracket rule for code, the
code type (item 5, `codeType`/`readsCode`/`takesCode` in the checker) and,
built as one engine, the checker's own evaluator (see one-core.md, Obstacles).

- **One foundation: rules.** A program is a term; every definition is a rule
  (left side a pattern, right side a term); running is rewriting the
  outermost part, only when something needs its value (laziness). A lambda is
  an anonymous rule. `K x y = x` and `S f g x = f x (g x)` are two rules in the
  prelude: they show functions need nothing more, they are not a separate
  layer. Compiling lambdas to S/K stays an implementation (the tree runner).
- **Two kinds of names.** A rule's pattern variables are filled in when it
  applies (a parameter is gone after the call). Every other name is a symbol:
  it has rules (a definition) or none.
- **A symbol with no rules is inert data**, as in Mathematica (the user's
  choice): `x + 1` with no rule for `x` is a finished term, `print [x + 1]`
  prints `[x + 1]`. Constructors are the same thing (`Box 1`). A misspelled
  name is the checker's and the linter's to report, not a run error.
- **Sequences of items** (lists, blocks, records, the top level) are one
  notion: a binding item adds a rule for the items after it, replacing that
  symbol in their own terms (not inside other rules' right sides):
  `y = 5` then `do ([y = 1] ++ [y + 1])` is 2; `code = [x = 1] ++ [x + 1]`,
  `code 0 = (x = 10)`, `do code` is 11; `f z = y + z`, `do [y = 1, f 0]` is 5.
  Changed from today: `f n = [n + 1]`, `do ([n = 7] ++ f 2)` is 3 (today 8:
  the joined binding reached the parameter).
- **`[]` is exactly `Cons`/`Nil`**: `x + 1 :: []` is `[x + 1]` in every way
  (today only bracket items keep their terms). No quote, no splice, no code
  type: `debug`, `do` and `toAST` take any value.
- **`debug` shows terms, `print` values** (`print` is `debug` after `reduce`).
  `debug` evaluates a value's shape (constructors, and fields not declared as
  a bare type parameter) and shows its contents (fields declared as a type
  parameter or untyped) as the terms that make them: `debug [1 + 1]` and
  `debug (1 + 1 :: [])` are `[1 + 1]`, `debug (Box (1 + 1))` is
  `Box (1 + 1)`, `debug (1 + 1)` is `2`, `debug (f 2)` with `f n = [n + 1]` is
  `[2 + 1]`. Showing how library functions built a term
  (`debug (take 3 [1..])` as `[1, 1 + 1, 1 + 1 + 1]`) is correct: that is
  what `debug` is for; `print` shows it clean. Sharing must not show: `debug`
  shows the original term, whatever has been evaluated.
- **Accepted**: symbols are part of code, so `[y + 1]` and `[5 + 1]` are equal
  values (`==`, `print`) but different code (joined after `[y = 1]`: 2 and
  6), as in Lisp and Mathematica. `toAST`, like `debug`, reads terms.
- **One engine for the run and the checker**: an unknown (a parameter while
  checking) is a free symbol, so the checker rewrites as far as the rules go
  and stops where the unknowns are, replacing its own evaluator over `Known`.
  Natives are rules computed in the host, giving what their APN rule gives.
  Actions stay terms that the top-level runner carries out.
- **Types are rules too** (decided): a type is a predicate (APN's sets and
  refinements already say so), and checking `x : T` is running it through
  the one engine with unknowns as free symbols. Decided there is a static
  result (`f "a"` against `(x : Int)` is a static error); stuck on an unknown
  is a static error too unless the code is marked `Dynamic` (the user's
  decision, December 2026: typing is static, and outside `Dynamic` nothing is
  checked at run time). `Dynamic` is an unknown with no information. Only inference (type
  variables, polymorphism such as `a -> a`) stays an algorithm of its own.
- **Actions are inert data** (decided, from the free-symbol choice): `print`,
  `readFile` and the other effects have no rules, so `print 1` is a finished
  term; `>>=` has ordinary prelude rules; the runner is a small loop that
  reads an action term's constructor, performs the effect, and continues with
  the term that follows (Haskell's free-monad design).
- **Closed (decided: kept)**: should typed patterns only test? No.
  Today they convert (`(x : Float)` takes `1`), and clauses are ranked by the
  value given mostly because of that (`(x : Int)` before `(x : Int8)` for a
  plain `5`); the two stand or fall together. If patterns only test, clause
  order comes from the patterns alone (written order, or most specific first
  as in Mathematica). Measured (December 2026): the run's typed patterns
  matched as today, failing wherever the match changed the value (a String
  seen as its characters, a named value as its base, and a number a type
  holds without loss, 2 as a `UInt`, counted as unchanged): 146 of 5,510
  tests fail. About 50 are function and action contracts
  (`(f : Int -> Int)`, `(a : IO _)`), which wrap the value and pass when a
  typed pattern checks lazily, as the framing below proposes. The ~95 real
  conversions: a positional list made a record (`(v : [x : _])` given `[1]`,
  `Pt = [x : Float, y : Float]` given `[1,2]`; about 50); a number's
  representation changed (`(x : Float)` keeping `1` where tests expect `1.0`,
  `2.0` given to `(x : Int)`, `Percent (x : Float)` given `150`; about 35);
  `to` instances (`f (b : Box Int)` given `4`; 4); `Char` and `Int`
  (`(c : Char)` given `98`; 4). Each would become explicit at the call
  (`([1,2] : Pt)`, `to Float n`, `to (Box Int) 4`). `UInt` is a built-in
  numeric type, not a refinement (`isType UInt 2` is `False`); making the
  sized and unsigned integers refinements of `Int` would make `2` one of them
  without conversion. The user's decision, the fourth time it was asked
  (December 4, 5 and 6 before it): typed patterns and `:` keep converting
  losslessly and clauses stay ranked by value. It fits the framing: a
  converting typed pattern is a view, `(x : T)` matching what `x : T` gives,
  sugar over `:` and case; the order clauses are tried in is the tree
  runner's host leaf. Do not reopen it.

Framing (decided): S/K is what a program means, rewriting is how it is
written and run.

- **The meaning** is a few fixed rules, the same for every program, applied by
  **uniform laziness**: the outermost part is rewritten first, an inner part
  only when an outer rule needs it, and no construct is strict by itself (a
  constructor's fields, a list's items, a definition's body all wait to be
  needed). The rules: `K x y → x`; `S f g x → f x (g x)`; **unfold** (a name
  with a definition becomes it; a binding item is a nearer definition; a
  name with none is an inert free symbol); **case** (a constructor applied to
  handlers picks its own: `Some 1 [Some = f, None = z]` is `f 1`). Grouping
  an operator chain by the fixities its operators' values carry (`regroup`
  today) is the last step of parsing, waiting until names are bound, since
  fixities travel with values: `1 + 2 * 3` is the flat chain
  `[1, (+), 2, (*), 3]`, grouped tightest first.
- **The language**: everything a program writes is a rule (clauses with
  patterns, lambdas, binding items, `do`, operators), and each is sugar over
  the fixed rules, as `->` already is (`docs/lambda.md`): clauses become S/K
  trees, matching becomes case. A new surface form gets in only with its
  translation.
- **The implementation** runs the written rules directly (faster, and terms
  stay readable for `debug`: `[2 + 1]`, not an S/K tree), which "may only
  compute faster" allows; `tests/sk-test.ts` keeps the two agreeing by
  running programs both ways.

Reviewed against the whole language: 1 and 2 decided by the user, 3 closed
(kept as it is), 4 and 5 change no program's meaning:

1. **Decided: `debug` by one layer, replacing shape and contents.** Uniform laziness
   says `debug` should rewrite exactly the layer any consumer rewrites first
   (the outermost) and show the rest as terms; no field types needed.
   `debug (1 + 1)` is still `2`, `debug [1 + 1]` still `[1 + 1]`, a written
   list still shows whole; a computed tail shows as its term
   (`debug ([1] ++ [2])` is `1 :: ([] ++ [2])`). The shape rule in the
   bullets above is superseded.
2. **Decided: laziness without exceptions.** Item 4 made a declared value evaluate
   where it is defined (`x : Int = e` runs `e` at once, so an unused
   `x : Int = loop` hangs); a typed pattern on a list is decided by the
   checker's inferred type rather than lazily. A declared value waits like any
   other (its check runs when it is needed); `seq` stays the one rule that
   rewrites one part before another, as in Haskell.
3. **Typed patterns: closed, kept as they are** (see above). As first posed, now also by laziness: a type
   checked lazily (each item when it is needed, as lazy contracts do) cannot
   choose between `(xs : List Int)` and `(xs : List String)` clauses before
   the items are needed, so choosing by element type keeps needing the
   checker's inference. Proposed: typed patterns only test the outer layer
   and wrap the rest; clauses are ordered by their patterns alone; a type is
   only a predicate (conversion by `to`, zero values written out). This
   reverses earlier decisions (conversion at `:`, ranking by value): re-measure
   and ask.
4. **Indexing is prelude rules on applied data.** `xs 0` and `v "x"` need no
   engine rule: the prelude gives application of a list or record a number or
   a key (`(x :: _) 0 = x`, ...), and case covers a record of handlers. Only
   case stays fixed.
5. **Rules found through a value.** Clauses that travel with a type
   (`Money a + Money b = ...` beside `Money`) are rules attached to a
   constructor (Mathematica's UpValues), a second place unfold looks. Keep,
   stated as such: a name's rules, then the rules its arguments'
   constructors carry.

Order (decided): what programs mean changes first, in the TypeScript
interpreter, so the corpus the Rust one must pass already specifies the final
language; how the interpreter is built changes during the Rust rewrite.

1. Before, in TypeScript, each a commit with the whole workflow green:
   1. Re-measure typed patterns that only test. Done: closed, they keep
      converting (see above), so the Rust engine's matching converts.
   2. The changes in meaning. Done: a declared value waits (110d31e);
      `debug` by one layer (bb7526b); parameters are not reached by joined
      bindings, `do ([n = 7] ++ f 2)` is 3 (4869707); `x + 1 :: []` is
      `[x + 1]` in the run and the checker (fc6340c); the code type removed
      (18d05fb); `toAST` gives terms, `Sym` names and `App` applications
      (a3f1f43), the syntax tools and the meta reader and evaluator ported
      to terms; syntax style moved to the linter (`--loose` gone: every program
      is read loosely, the linter warns).
   3. Extract the language-neutral corpus (`.apn` programs and their expected
      output) from the tests. Inert free symbols are built in the Rust engine
      (the user's choice: the TypeScript interpreter is no rewriting engine,
      and every native, match and condition would have to give stuck terms):
      the corpus marks their cases (`print [x + 1]` printing `[x + 1]`) as the
      Rust engine's to pass, and the TypeScript reference keeps failing them.
      Done: `tests/corpus/` (its README says how to extract and replay it),
      one `.jsonl` per test file, every session a fresh interpreter
      reproduces; runs stopped by an interrupt are left out.
2. During the Rust rewrite (step 6), building only, no change in meaning: the
   rewriting engine (match, replace, outermost strategy, native rules); one
   engine for the run and the checker (unknowns as free symbols); types as
   predicates run through it, with inference on top; actions as inert data
   and the runner loop; memory first (cycles such as `x = 1 :: x` need an
   arena or a tracing collector). The TypeScript interpreter stays the
   reference until the Rust one passes the corpus.

### 6. Last: convert the interpreter to Rust

Asked for by the user, once everything above is done. Port the run (and the
checker) to Rust, keeping the language as it is then and the test suite as
its definition. Two things go with it: AGENTS.md describes a dependency-free
Deno/TypeScript interpreter, so that rule and the workflow change when this
step starts; and the one core (step 5), if built first, is what makes the
port small, since only the core's evaluator and checker would need porting,
the surface translating to the core as it does now.

Done (December 2026): `apn` runs the Rust interpreter, and `src/` and its
tests are gone. The corpus is the test suite: every session passes but the
planned ones, and 52 sessions that record what only the TypeScript
interpreter gave (its checker's inference and wording) are marked
`"typescriptOnly"` and kept, not run (`tests/corpus/README.md`). The
prototype of `compile` was ported, as executables cargo builds with the
interpreter and the program's snapshot
([runtime compilation](runtime-compilation.md)). The crate, in `rust/`, has no
dependencies; it was built in this order, each part committed when
`cargo test` and the corpus run were green (AGENTS.md, Run / verify):

1. Done: exact integers (`bigint.rs`), the lexer (`lexer.rs`, token for token
   the TypeScript one's on every `.apn` file in the repository), and the
   corpus runner (`corpus.rs`), which keeps `rust/corpus-passing.txt` as a
   ratchet: a listed session that stops passing fails the run.
2. Done: the parser, ported faithfully (`parser.rs`, `ast.rs`, and the
   numeric tower it folds literals with, `numbers.rs`). House style is left to
   the linter. `apn --ast` and `tests/corpus/ast.ts` print the two parsers'
   trees in one canonical form; they agree on every `.apn` file in the
   repository and every program in the corpus.
3. Started: the engine for unchecked programs (`engine.rs`, `value.rs`,
   `show.rs`). Built: values and scopes with versions, thunks, the
   tail-calling evaluator, clauses with typed patterns, declarations, the
   natives the prelude runs on, rendering; it runs `tests/bench/` with the
   TypeScript output; modules (`import`, `load`), records written as items,
   clauses joined by type and ranked by value, code as data (items keep how
   they were written; `toAST`, `written`, `eval`, `Lambda`, `debug`, code
   lists and joining code), the printer, operators over collections,
   templates, the numeric types, HashMaps, assignment, `Mutable`, `to`/`from`,
   list families (`Vect`), function types and contracts, type variables in
   typed patterns, the numeric natives, `typeOf` of functions (a port of
   `describeType`), monads through method instances with undecided `return`
   and `throw`, named subtypes, JSON, endless ranges as values, `List T`
   conversions, records that know their bound fields from their slots,
   clauses tried most specific first (`clausePlaces`), resources (`bracket`,
   `withFile`), unions of list types that unfold as they are read, a
   partly applied function shown as what is left of it, a list of text's
   Chars named String where a type variable read off text names it,
   overloads that differ only in result type, methods shown with their
   instances, `step`. 4,888 of the 4,891 corpus sessions not marked TypeScript-only pass (December 2026; the other 3 are planned),
   and
   `examples/features.apn` runs to its end; `apn --corpus --verbose` lists
   the others, checked ones marked (they wait for step 4). Until the checker
   exists, an undecided value is decided by `describeType`'s inference of
   its expression where TypeScript reads the checker's. Of the rest, about
   half need the checker (sessions run checked, or expecting a type error);
   of the 128 sessions left, most need inference (step 4): typed patterns
   that choose by the type the checker inferred for code not yet run
   (`map f xs`), a choice used as each type it may be. A typed pattern
   decides by the parts already known (a literal `"a"` is no `Int`). 108 of the 121 programs in
   `examples/` print what the TypeScript interpreter prints. Known gaps: cycles between values (an
   engine frees them when it is dropped, not before), speed (a declared
   function's checks, thunks per argument). The engine for unchecked programs: the rewriting design of 5b (outermost
   first, sharing so that a term is rewritten once, inert actions and the
   runner loop), the numeric tower, the natives, the prelude. The corpus's
   unchecked sessions without an error (about 3,500 of 4,943) come first,
   then the errors.
4. The checker (956 sessions run checked), as one engine with unknowns as
   free symbols. Started: a checked program first runs statically in the
   same engine (`Engine::check`), cells written beside themselves and
   nothing printed; what it cannot know (a clock, entropy, input when no
   run follows) leaves the names its statement binds
   unknown, and the statements after it are checked (`t <- currentTime`
   then `5 ++ "!"` fails); a condition on what it cannot know, or a
   literal's pattern (`g 0 = "zero"`, not a constructor's, which may be an
   overload for one type an unknown of no known type is not taken as), is
   taken each way, the statement run once for each path, so a choice is
   used as every type it may be (`(t > 0 ? "yes" : False) ++ "!"` fails): a
   type's failure on any path is the program's, a value's (a length, a
   range, a call that fails) only when every path reaches one; a value
   through `Dynamic` leaves its
   failures to the run, and the failures the TypeScript checker decides
   (list lengths, ranges, refinements, failing calls, operators no value
   fits, a condition it cannot decide) are type errors in its words. Each
   function then runs with its parameters unknown (a `Kind::Unknown`
   failure where one is read, its choices taken each way), so a failure
   that does not depend on them is found too (`d y = h 2` with `h x = g -x`); a `fail`
   written in the clause is its purpose, not an error, and a cell it reads
   but did not write holds what it will when the function runs, unknown. A walk of the code
   the run did not reach finds names bound nowhere and constructors no
   declaration makes. Not yet: inference and the static rule of 5b, which
   step 7 builds.
5. Done: the command line, the REPL, the modules and the effects that need
   the host (files, HTTP, FFI); then `apn` runs the Rust interpreter and
   `src/` goes. `cli.rs` takes the TypeScript command line's options, checks a
   file before running it (`--check` checks alone) and shows a failure as
   `formatError` does, at the place the parser recorded for the innermost
   expression the program wrote; `repl.rs` is the REPL (the line loop for
   piped input, `editor.rs` the line editor on a terminal, with the
   highlighter `highlight.rs` and fish's word motions `word_motion.rs`,
   each checked against the TypeScript one), its `:help` the file
   `rust/src/repl-help.txt`, and `repl` opens it from a
   program; Ctrl+C stops an evaluation at the engine's next step. `fetch`
   reads `data:` URLs itself, speaks `http://` over a socket and hands
   `https://` to the host's `curl` (TLS is not in Rust's standard library);
   `--no-prelude` leaves the intrinsics alone. C interop (`ffi.rs`) opens a
   library with the C library's `dlopen` and calls a function by passing its
   integer and float arguments in their register classes, one call shape per
   result class (x86-64 and AArch64, up to six integer and eight float
   arguments). `--html` and `--site` write pages that run the interpreter
   compiled to WebAssembly (`web.rs` the app, `p5.rs` the sketches, `page.rs`
   the bundle and the pages, `rust/web/` the page's and the editor's
   scripts), built by cargo for `wasm32-unknown-unknown` when a page is
   made; every Elm, browser and p5.js example's page shows what the
   TypeScript one does in Chromium, but for clocks and randomness. `--lint`
   reports parse errors, the house style (`style.rs`) and the analyses
   (`diagnostics.rs`: unused parameters, zero divisors, calls that cannot
   shrink, read over the canonical tree as the TypeScript ones walk theirs;
   alternatives that never run and matches that leave constructors out,
   ranked by the engine's clause order); its output is the TypeScript
   linter's on every `.apn` file in the repository, its analyses agree on
   the corpus's sources, and its spacing, layout and line-length findings on
   4,000 sources with style broken at random. Parentheses are unnecessary
   where the program parses to the same tree without them, but where the
   house style keeps them (a lambda argument, an ascription, a section, a
   definition's parameters, a type). `--types` reports the static check's
   first error, where TypeScript's strict session lists each. `--lsp`
   (`lsp.rs`) answers a session as the TypeScript server does (diagnostics,
   colors, outline, completion with its import edits, hover). `--sk`
   (`sk.rs`) runs each function as its tree, printing what closures print on
   the programs `tests/sk-test.ts` compares, and builds `lambda.md`'s table
   of trees. `tests/run-pages` builds each Elm and browser example's page,
   runs it in headless Chrome and compares its text with the one recorded
   when it matched the TypeScript page (programs drawing on randomness, the
   clock or the network left out). A C signature whose result is `IO T`
   makes its calls actions.

The free-symbol sessions (`planned.jsonl`) pass only here; corpus sessions
that expect the TypeScript interpreter's unbound-name error where 5b makes a
symbol inert are re-extracted when step 3 reaches them. `tests/bench/` times
both interpreters on the same programs.

**Surface syntax is not the language (decided).** Rules that only reject a
spelling that would parse to the same thing (comma spacing, unnecessary
parentheses, line length, style of `{` placement) know nothing about the
language and belong in the linter, as warnings. Rules that decide what parses
to what stay grammar: layout (4-space indentation groups statements), and
spacing that changes meaning (`xs -2` is `xs` given `-2`). Audit the parser's
errors into these two kinds and move the first kind to the linter, with the
changes in meaning before the Rust rewrite.

### 7. Static typing (decided, December 2026)

The user's decisions: typing is static, and outside `Dynamic` nothing is
checked at run time ([static typing](gradual-and-dependent-types.md)).
`Dynamic` stays the explicit escape hatch, checked at its first use: a function
given one checks it against its parameter's type at that call, and the call
has the function's result type, so `(123 : Dynamic) + 321` is a `Number |
List Number` (what `+` gives, lists element by element).
What the checker cannot decide is a static error that says to mark the code
`Dynamic`. No dependencies: the solver below is built in.

Where it starts (measured over the repository's 162 APN files): the static run
stops at the first value it cannot know, so 379 of the 520 function clauses it
probes stop early (and the loop returns, leaving the rest unprobed), and 28
statements are skipped. `area w h = w * h ++ " m2"`, `greet (name : String) =
name + 1` and five more ill-typed functions pass while nothing calls them
(the TypeScript checker caught 3 of the 7); `solveSonar input ++ "!"` passes
`--check`; a `Vect n` counted from input passes both checkers.

The design: the one engine of 5b, where the checker holds a value where it can
compute one and the type alone where it cannot. `line <- readStdin` makes
`line` a `String` (`readStdin : IO String`), `length line` an `Int`, and
`length line ++ "!"` a static error, with no input read.

1. Types where values are not known: what effects give (by their result types),
   a call given a `Dynamic` (by the function's result type). Every native gets
   a signature, overloads listed (`+` on numbers, `Char + Int`, lists element
   by element), in one table in APN's type syntax (`describe.rs` holds about 90
   today); a native given a type computes its result's type, and arguments no
   case fits are the error the run gives today. A condition on a `Bool` it
   cannot know runs both branches and continues with their union (`c ? "yes"
   : False` is `String | Bool`), instead of forking the statement; a typed
   pattern is decided by the type, a literal's clauses each taken, a
   constructor's each constructor with fields of their declared types.
   Functions given types are evaluated with them, so each call is checked at
   its own argument types (`f g = [g 1, g "a"]; f (x -> 0)` checks).
   Started (`engine/typed.rs`): effects give values of their types, natives
   with a signature (130, the map natives' among them) give values of their result types, a
   typed pattern or an ascription decides by the type, a call given a
   `Dynamic` has its native's result type (each case the `Dynamic` may take
   giving a choice), and an argument of a union type is used as each of its
   members. Left: natives whose types the signature language cannot say
   (pairs: `enumerate`, `pairs`, `insert`'s entries; the intrinsics typed by
   their arguments), and merged conditionals (today a
   condition on such a value is still taken each way). A failure carries a
   type only as the value forced: where a value is inspected (a condition
   or a pattern that cannot decide, a native without a signature), the
   failure that escapes is of no type (`untyped`).
2. Inference: a function nothing calls runs with its parameters as type
   variables, each use a constraint (`upper x` makes `x` a `String`, so `upper
   x + 1` is an error), a conflict an error; reading a field adds a field
   constraint (`size r = r.width * r.height`). A call that repeats the
   argument types of one in progress of the same function gives a variable for
   its result, unified with what the clauses give once the outer call ends
   (`len`'s `1 + len rest` settles at `Int`). Started (`engine/typed.rs`):
   a probed function's parameters are type variables (`?0`) or the types
   written with them; the one case of a native that fits decides a variable,
   several leave it one of the types they took it as (`allowed`), a later use
   none fits being the error; a single clause's typed parameter decides one,
   overloads' do not; applying an unknown (a field, a parameter called) gives
   a fresh variable; values nothing reads are computed apart at the end of
   their scope (`check_unforced`); a typed pattern refuses by type what
   shares no value with its type (`overlaps`, by the kinds of value built-in
   types hold, `KINDS`) and no conversion reaches (numbers, a program's `to`
   instance). A call made again with the same arguments, once the first
   is no longer computing, is the value the first gave (one term, so
   `h n > 0 ? 5 / h n : 0` checks); arguments are the same when they are
   one value, through the names that pass it on. The value whose computing
   spends a statement's budget (2000000 steps, `--check-budget`; the
   user's decision) is one of a fresh type, and the statement goes on with
   an allowance of a tenth; a condition, a pattern or a native meeting the
   spent budget passes it up to that value rather than taking it as a
   choice. Approximations to replace: field reads give no record
   constraint; recursion does not settle a result variable yet; code marked
   `Dynamic` is not computed (the user's decision): a value of type
   `Dynamic` with its computation kept for `[..]`, which reads its names
   (`skipped`); std's `reverse`, `sortBy` and `zipWithIndex` no longer mark
   their bodies `Dynamic` (it hid a length the check could not show, now
   `Vect n` with `n` a symbol is left). Settled with the user:
   a parameter used at two types needs nothing more, as each call is checked
   with its own values (`m g = [g 1, g "a"]`: `m (x -> 0)` checks, `m (x -> x
   + 1)` fails at its call); clauses that cannot cover their argument's type
   stay as they are, the call failing when it runs (`f 0 = "zero"` given an
   `Int` the checker cannot know: the user's decision, do not propose it
   again); the unchecked engine stays for the corpus and embedders only.
3. The solver (Liquid Haskell's way: no proofs written by the program). The
   checker hands it the conditions on values it cannot compute; it proves
   them or names a counterexample, and one it cannot prove is a static error
   naming the condition, unless the code matches or is marked `Dynamic`. The
   fragment: linear arithmetic over exact integers and rationals (reusing
   `bigint.rs` and `numbers.rs`; simplex, then a step for integers),
   equalities, booleans, and functions as opaque symbols with a few facts
   (`null xs` false means `length xs > 0`). Started: values only the run
   knows have terms (`Term`: an atom, a scalar as written, a native given
   terms, a field read), a path learns a condition's truth and a matched
   `x :: rest`, and `head` and `tail` need their list shown not empty
   (`NEEDS`); a Bool given handlers is a choice, as `not` is. The
   arithmetic (`engine/solve.rs`): comparisons are linear constraints over
   terms, lengths by the measures of the natives that make lists, proven by
   Fourier-Motzkin over exact rationals (strict ones over lengths tightened
   by one); a divisor needs showing not zero unless it is inexact (a
   `Number` may be an `Int`). What a function needs of its
   parameters is shown at each call (the documented rule for typed
   parameters), not in its probe; a path's facts settle a condition before
   it branches; a look (`look`) evaluates apart and decides nothing; a
   thunk whose value only the run knows keeps it (one term per value).
   Refinements on unknown values: a typed pattern or ascription to one needs
   its condition shown, as `head` does (overloads that choose by refinement
   take it as an obligation too, not a choice yet). A `Vect` of a written
   length given a list only the run knows needs the length shown. Left: a
   `Vect n` whose `n` is a variable bound from such a list (a symbol), and
   the rest of the measures.
   Facts come from code that ran: a
   condition's branch, a pattern that matched (`x :: rest`), a parameter's
   refinement (`(n : Positive)`); one is assumed only after what established
   it has run, so code that never finishes never lends a false fact and no
   termination check is needed (proof terms stay out: `p = p` would prove
   anything). It covers refinements on unknown values, `Vect` lengths
   (`n + m + 1`, replacing a separate normalizer; the induction proofs of
   indexed families use it), and the prelude's partial functions, whose
   conditions become refinements (`head` and `tail` a non-empty list, exact
   division a nonzero divisor; a zero `Float` divisor is IEEE division). What
   may still fail when the program runs: `fail`, memory, interrupts, and
   `Dynamic`. In the repository today: `head` 84 lines in `lib/` and 28 in
   examples, `tail` 60 and 14, `/` 24 and 127; most are guarded already
   (`null xs ? ... : head xs`, a literal divisor).
4. With each stage: the library, examples, corpus sessions and docs it makes
   wrong, and the `typescriptOnly` sessions re-judged. Done for 43 of the 52:
   where Rust's result is the language's (the user's decisions on first use
   and on parameters used at two types, the budget rule, failures caught
   before the run, more precise displays and wording, `zp 1 2` being `[]`),
   the session holds it and runs. Left marked: a `Vect` length proof (`n + m
   + 1`, wanting `n` as a symbol), a list template ascribed (`map ([n,t] ->
   n) (zip ...)` as `List String`), a walk of 10^10 steps the TypeScript
   checker skipped, code written outside the list it is spliced into (`take
   1 [x = 1, x + 1] ++ [x + 2]`), the wording TypeScript gave better (two
   types named `Int`; a `Type (a)` parameter), and two display choices.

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
- `renderString` prints `["a","b"]`; `print` prints `["a", "b"]`.
- `x : T` is parsed as the application `T x` marked `ascribed`; the run's
  ascription is `typeValue(valuesType(type), value)`.
