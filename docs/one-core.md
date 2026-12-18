# Design: one core, read by the run and the checker

A design, not a description of the language: [semantics](semantics.md) says
what programs mean. This is step 5 of the [plan](lambda-plan.md), written
before any code as the plan asks, about the TypeScript interpreter (`src/`)
that the Rust one has since replaced: the files and sizes it names are that
interpreter's.

## The problem

`src/interp.ts` (about 7,900 lines) and `src/type-checker.ts` (about 9,700)
each handle every surface form: 26 kinds of expression node (`src/ast.ts`,
`Expr`), 14 kinds of pattern, and the rules each form carries. Every rule of
the language is written twice, once to run it and once to type it
(`cases` and `handlersType`, `matchPattern` and `bind`, `binding` and
`boundAs`, `construction` and `knownNatural`), and the two copies drift: a
run and a check can disagree on what a program means, and every change pays
twice.

## The goal

Translate the surface once into a small core, and have the run and the
checker each read only the core. A form is then written once, as its
expansion; the run evaluates the core, the checker types it, and printing and
error messages read the written form, which stays beside its expansion.

## The core

| Node | Is | Surface forms it carries |
| --- | --- | --- |
| `var x` | a name | names, operators (`+` is the prelude's `(+)`) |
| `app f a` | application | calls, operators, sections, `$`, pipes |
| `fn clauses` | clauses: patterns, a guard, a body, most specific first | lambdas, definitions, matches (`~`), `?:` (as `truthy c [True = a, False = b]`) |
| `scope bindings body` | names bound for the whole scope (recursion) | blocks, records written as bindings, the top level |
| `lit v` | a literal value | numbers, characters, strings |
| `con tag` | a constructor | declarations (`Box x = _`), `_` |
| `quote e env` | code as written, in its scope | list items as code (`[x + 1]`), `Lambda`'s fields |
| `host name` | a native | what [intrinsics](intrinsics.md) cannot define in APN |

Patterns in the core: a name, `_`, a literal, a constructor's (`con tag`
given patterns: lists, `Succ k`, `Lambda ps b` and declared data alike), and a
typed pattern (membership). Lists, records, ranges, `x :: xs` and `[a, b]`
patterns are constructors' patterns already (`constructorPattern`), so they
reach the core as such.

Everything else is an expansion into these: a written list is `::` and `[]`,
a range `intrinsics.range`, record access `get`, update `with`, a do-block
`>>=`, a data declaration constructors plus a union, `x : T` membership (and
the declared conversion, while `:` has one), a statement's action its run.

## How the two read it

- **The run** evaluates core nodes, nothing else. Its fast paths stay, as
  representations, not forms: a list is cells, a number a bigint, a function
  a closure, as [intrinsics](intrinsics.md) allows ("may only store or
  compute it faster").
- **The checker** types core nodes and evaluates the pure ones it needs with
  the same evaluator, bounded; its `Known` values are the run's values read
  partially, so `knownNatural` and its kind disappear into the one
  `construction`.
- **Tools** (printing, errors, the linter, the language server) read the
  written form through the side table `ast.ts` already keeps (`sugar`,
  `sourceLocations`), so messages still name what the program wrote.

## The way there

One form at a time, each a commit that leaves every check green, the way
`?:`, written lists and matches already went: give the form its expansion in
`ast.ts`, make the run and the checker read the expansion, delete each one's
own code for the form. Order, least risk first:

1. Operators and sections, pipes, `$`: applications already (`regroup`).
   Prefix `-x` and `!x` are done: `prefixExpansion` (`negate x`, `not x`)
   is what the run evaluates and the checker types, and its analyses
   (truth, length arithmetic, strictness, shapes) read the call, so
   `negate x` and `-x` read alike. Learned: the checker's analyses key on
   node kinds, so each form's step moves them onto the call of the builtin
   first, then deletes the form's own case.
2. Record access and update: `get` and `with` (they mean that today); the
   obstacle below decides `v.(e)`. `v.x` is done: `fieldExpansion` (`v "x"`)
   is what the run evaluates and the checker types, so `f.x` calls `f`, code
   given a name is its binding (`code "x"`), and a record known by its uses
   (`w.x`) accepts a function of keys. Learned: the prelude's record clause of
   `get` must not read a field itself (`intrinsics.get` is one), so it reads
   the native by a pattern; and the checker's per-form inference (open records)
   moves into application and unification, where it serves `v "x"` too.
   `v.(e)` is done too: `scopedExpansion`, `{ [..] = v; e }`; and `v.[x,y]`:
   `selectionExpansion`, `[v.x, v.y]` (renamed, a record) with `v` bound once
   to a name no program can write; and updates: `updateExpansion`, nested
   keyed updates (`v "x" = y`, which runs `with`), a path's records updated
   outward. Left: `v._ = r`, a merge that keeps the old values' types where
   `with` converts them, stays a node of its own.
3. Data declarations: constructors and a union, `declare` in the checker and
   `evalTypeDef` in the run becoming one expansion. Done as far as it goes:
   what a declaration makes (the type `List`, a family of lists' clauses, a
   union of types, an extension, new constructors and an enumeration's `to`)
   is one decision, `declaration` in `ast.ts`; every kind but new constructors
   already expands to definitions. Making the constructors stays each
   reader's own, values in the run and types in the checker, as evaluating
   and typing an application do. Learned: sharing the decision moved a rule
   the run alone had (a constructor redeclared for another type) to both.
4. Do-blocks and statements: `>>=` and the run of an action. Done for
   blocks: `doExpansion` is Haskell's `>>=` and `>>` (the user's call), under
   `return [] >>= _ -> ...`, which by `return x >>= f = f x` changes nothing
   but keeps each run of a block reading its statements anew (a cell's
   contents are read in pure code, so `set c (c + 1)` built once would set one
   value forever). The run's and the checker's own do-block rules are gone;
   `>>=`'s typing checks what Haskell's does (the function gives m's monad),
   whatever an instance's clauses give. Learned: a discarded `[]` was the
   unit, skipped; as `>>`, it is the list monad's nothing, and the library's
   `seq x []` statements became `seq x next`. A file's top level still runs
   statements as it goes.
5. Typed patterns and ascription: membership, and the declared conversion.
   Done: `(p : T)` matches what `v : T` makes (the same code, `ascribe`),
   failing where it fails, and the run's own list of cases (unions,
   refinements, lists, IO, records, lists of types, variants) is gone. The
   checker already typed a typed pattern as that ascription. Learned: the run
   already follows the checker's inferred type in both modes (a run without
   checking infers too), so the obstacle below was settled as Haskell
   settles it; turning it off changes 19 tests, each a static type ruling a
   clause out (`f ["a"]` skips `(xs : List Int)`).
6. Last, the remaining checker-only rules (strictness, cells read in order),
   which become analyses of the core rather than of each form. Begun:
   `coreOf` gives the core of each sugar node that needs no scope (`-x`,
   `c ? a : b`, `v.x`, `v.(e)`, `v.[a, b]`), and every reader reads it in
   the node's place: the run, the checker's typing, its evaluator, what a
   statement certainly evaluates, shapes, the termination lint, index proofs
   and type descriptions, each without a case for these forms. A match on a
   known Bool, however written, types the alternative that never runs only
   as a trial (it was `?:`'s rule). Learned: a description that reads the
   core knows more (`not` is `a -> Bool`), so a program's `not x = 7` is a
   result overload of the prelude's clause, as `f x = True` then `f x = 7`
   always was. Operators are done too: `a op b` and `f $ x` are the call
   `(op a) b` (`operatorExpansion`), and `operands` reads an operator given
   two operands however written, so `(+) a b` and `a + b` are one thing to
   the run (its shortcut for an operator bound to its intrinsic is on the
   call), to the checker's typing (`inferOperator`, from the application
   case: the builtin's typing, or a call like any other) and to each
   analysis. Learned: a written node typed as its core spends no depth or
   step of its own; the cell tracking stopped trusting a cell once a
   statement it could not follow wrote it, and now trusts it again when a
   later statement certainly writes it. Ranges are done: `[a..c]` is
   `enumFromTo a c`, which the prelude defines as `intrinsics.range`, and
   every reader reads the call; the run's own range case and the checker's
   are gone, the checker's evaluator computes `intrinsics.range`, and a range
   call's type has the length its known bounds make, so `enumFromTo 1 2` is
   now known as `[1..2]` always was. The cell tracking was already an
   analysis of the core (its static run of each statement is the checker's
   evaluator, which reads sugar through `coreOf`); what it reads of written
   code now does too: the names a statement mentions, which decide what it
   can reach, are its core's (`0 <+> 1` reaches a cell `<+>` writes).
   Every form that needs no scope is now read through its core by the run,
   the checker and the analyses alike.

7. S and K, the bottom of the core (the user's call: `S` and `K` are what a
   program means, `docs/lambda.md`, which fixes the translation). The core
   above stops at lambdas and clauses; this step takes it the rest of the way
   while the run keeps closures:
   - done: the naturals are `Zero | Succ`, freeing `S` and `Z`; `S` and `K`
     are built in, and the other combinators are the prelude's terms in them
     (`std/combinator` is gone);
   - decided: `Lambda [x] [e]` is `x -> e` written as code, so its tree is
     `[x]` taken over `e`'s, and the run stores it as a closure as it does
     every lambda (`intrinsics.lambda`, as `->` is the parser's). An
     `abstract` in the prelude was weighed and dropped: building trees there
     would give `Lambda`'s functions a second representation beside `->`'s
     (slower, not taken apart by `Lambda p b`, not `==` to the lambda written
     alike) and needs new machinery to take code apart and read a name in
     code's scope, more than the native it would replace. The rules are
     written once, in the tree runner. `intrinsics.clause` is already gone;
   - done: clauses, guards and typed patterns translated by the pattern table,
     the match the run already performs written as its tree: each clause a
     function of the clauses after it, each pattern but a name or `_` the
     run's test of it (a leaf, given the names before it that it mentions),
     and the clauses' order the run's for the arguments (a leaf too, since a
     typed pattern's rank depends on its value: `idKind 1` takes
     `(_ : Int)` before `(_ : AccountId)`). Every example and the showcase
     print the same as trees;
   - done: a tree runner beside the closure run (`apn --sk`, `src/sk.ts`),
     rewriting by the two rules with the host's leaves, and a test that runs
     programs both ways and compares what they print (`tests/sk-test.ts`,
     which also checks `lambda.md`'s table of trees). It translates the core
     as it stands, so each form given an expansion (matches by the pattern
     table, blocks) widens what runs as trees;
   - done: a record an expansion makes is `intrinsics.record` given its
     pairs, which the run, the checker (typing the written pairs as the
     record's fields) and the trees read, so `c ? a : b`'s handlers are, and
     `?:` runs as a tree; a written record is a block's bindings. Learned: a
     tree loses what the run read of the checker by an expression's place (an
     undecided `return`'s monad, a `String`'s name), so the tree applies it as
     a host function there: elaboration, as Haskell passes type classes.
   The checker keeps typing the lambdas, the readable form of the same trees.
   Step 7 is done, and a block of definitions runs as a tree too: lambdas
   over its names, given one fixed point the host ties as a cycle.

Each step is measured by the lines it deletes from both files; a step that
adds more than it deletes is wrong and is reconsidered.

## Obstacles, known now

- **`v.(e)`** binds a record's names in `e`, and needs them before the run;
  a `Dynamic` record's are known only during it. Decided: it is
  `{ [..] = v; e }`, and opening a `Dynamic` record makes the names the checker
  cannot find in that scope `Dynamic`, checked when it runs.
- **Typed patterns choose by inferred types** (`(xs : List Int)` takes
  `[1,2.5]`), so the run depends on the checker's inference. In a shared
  core the checker would hand the run its choice (elaboration, as Haskell
  passes type classes), and a run without checking would infer the same.
  Settled: the run reads the inferred type in both modes (step 5).
- **The checker's cell tracking** (reading `Mutable` cells in statement
  order) is a rule the run has no counterpart for; it stays an analysis, of
  the core (step 6).
- **Error messages** name surface forms; the side table must reach every
  error site, or messages regress.
- **The checker's evaluator** (about 1,600 lines of `src/type-checker.ts`,
  over its own `Known` values) is a second evaluator beside the run: it
  computes what a type needs from partly known values (a list of known
  length and unknown items, a cell read in statement order, a range, a cut
  budget), which the run's values cannot hold. Its natives encode that
  knowledge: evaluating the modeled ones (`head`, `take`, `filter`, ...)
  through their prelude definitions instead failed 39 tests (strings,
  ranges, cells, million-element lists past the budget) and made the suite
  half again as slow. Merging the two means a run that evaluates partly known
  values within a budget and without effects; not started.
- **Speed**: the run's per-form shortcuts (written lists kept native,
  strings, ranges) must survive as representations; each step is timed on
  the test suite.

## Size

The expansions are a few hundred lines in `ast.ts`. The deletions are most
of each file's per-form code: by the count of `case` arms over node kinds,
on the order of half of each, several thousand lines in all. It is weeks of
steps, each small, none started until the user agrees to this design.
