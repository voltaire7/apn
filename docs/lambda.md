# Lambda calculus

The lambda calculus has three forms: a name `x`, a function `x -> e`, and an
application `f e`. This page writes each APN form in those three where it can,
and lists the forms it cannot. [Semantics](semantics.md) stays authoritative
for what a program means; each row links to its rule, and
the corpus (`lambda.jsonl`) runs the rows beside their translations.

The page reduces in steps: the sugar in [equivalence](equivalence.md) brings a
program to definitions, matches, blocks and constructors, and the rows below
bring those to lambdas.

## Functions

| Written | In lambdas | See |
| --- | --- | --- |
| `f x y = e` | `f = x -> y -> e` | [functions](semantics.md#functions-and-conditionals) |
| `f p = a`, `f q = b` | `f = (p -> a) \| (q -> b)` | [functions](semantics.md#functions-and-conditionals) |
| `x ~ [p -> a, q -> b]` | `((p -> a) \| (q -> b)) x` | [functions](semantics.md#functions-and-conditionals) |
| `(p -> a) \| (q -> b)` | one function: `p -> a` where `p` fits, `q -> b` where `q` does, the more specific pattern first | [values are sets](semantics.md#values-are-sets) |

A function is a set of (argument, result) pairs, so `|` on two functions is
their union: a function defined where either is. A definition's clauses are
that union, and a match is the union applied, so the three spellings are one
function:

```apn
f 0 = "zero"
f n = "many"
g = (0 -> "zero") | (n -> "many")
f == g                          # True
3 ~ [0 -> "zero", n -> "many"]  # "many", as g 3
```

What is left is a lambda whose parameter is a pattern. A name is the
calculus's own parameter; a constructor's pattern is the value applied to
handlers ([data](#data)); a literal pattern is an equality (`0 -> a` is
`n -> n == 0 ? a : ...`, the `...` being the clauses after it).

## Bindings

| Written | In lambdas | See |
| --- | --- | --- |
| `{ x = e; rest }` | `(x -> { rest }) e` | [sugar](semantics.md#sugar) |
| `{ e }` | `e` | [sugar](semantics.md#sugar) |
| `{ x = 1 }` | `(x -> ["x",x]) 1` | [blocks are do-blocks](semantics.md#blocks-are-do-blocks) |
| `fact n = ... fact (n - 1) ...` | `fact = fix (fact -> n -> ... fact (n - 1) ...)` | [bindings](semantics.md#bindings-and-output) |
| `f = ... g ...`, `g = ... f ...` | `[f,g] = fix (r -> [f = ... r.g ..., g = ... r.f ...])` | [bindings](semantics.md#bindings-and-output) |

A name is bound for its whole scope, so a definition may use itself; the
library's `fix` (`fix f` is `f (fix f)`, `std/function`) gives the calculus
that, with no named recursive call:

```apn
fact = fix (f -> n -> n == 0 ? 1 : n * f (n - 1))
fact 5                          # 120
```

## Data

A constructed value is a function of a record of functions by constructor,
giving its own constructor's applied to its fields (the Scott encoding, with
the handlers named; [variants](semantics.md#patterns-variants-and-scope)).
Its code names its constructor, so values of two constructors that hold the
same still differ:

| Written | In lambdas |
| --- | --- |
| `Box x = _` | `Box = x -> h -> h.Box x` |
| `Option a = Some a \| None` | `Some = x -> h -> h.Some x`, `None = h -> h.None` |
| `unbox (Box x) = x` | `unbox b = b [Box = x -> x]` |
| `o ~ [Some y -> y + 1, None -> 0]` | `o [Some = y -> y + 1, None = 0]` |
| `True`, `False` | `True = h -> h.True`, `False = h -> h.False` |
| `c ? a : b` | `truthy c [True = a, False = b]` |

```apn
[..] <- import "std/option"
Some 123 [Some = y -> y, None = 0]  # 123
None [Some = y -> y, None = 0]      # 0
Pair a b = _
Pair 1 2 [Pair = a -> b -> a + b]   # 3
True [True = 1, False = 2]          # 1
```

A list is `Cons` and `Nil`, so in lambdas `x :: xs` is `h -> h.Cons x xs`
and `[]` is `h -> h.Nil`: `[1,2] [Cons = x -> xs -> x, Nil = 0]` is `1`. A
record is made from the list of its (key, value) pairs (`intrinsics.record
[["x", 1]]`), and `r.x` is a lookup in it; a written record is a block's
bindings and that record of the names they bind. A number is stored as a
bigint, not as `S (S Z)`, but it is that data: `Z` is
`h -> h.Z` and `S k` is `h -> h.S k`.

```apn
5 [Z = 0, S = k -> k]            # 4
[1,2] [Cons = x -> xs -> x, Nil = 0]  # 1
```

The encoding is what taking a value apart does, not what the value equals: a
constructed value is made only by its constructor, so a function written
`h -> h.Box 1` is a function, not a `Box`, and `==` between the two is a type
error ([equality](semantics.md#patterns-variants-and-scope)).

## Types, actions and code

These are lambdas too, each but for one piece the program does not define:

- **Types are data**: `Vect 3 Int` is a constructor applied, as `Box 5` is,
  so in lambdas `k -> k 3 Int`. What is not a lambda is the **judgment**
  `x : T`: the checker decides it, a program whose input is the program and
  whose values are types. It runs the same evaluator on what a type needs
  (`Vect (factorial 3) Int`), the run's on values: one calculus, read twice.
- **Actions** are functions of a world: `m >>= f` is
  `w -> { [a, w2] = m w; f a w2 }` and `return x` is `w -> [x, w]`. The world
  is a name the host supplies and no program defines.
- **Code as data** is constructors: `[x + 1]` is a tree like
  `App (App (Var "+") (Var "x")) (Lit 1)` with the scope it was written in,
  and running it is an evaluator written in APN
  ([metacircular evaluator](metacircular-evaluator.md)). What is primitive is
  the **quote**: being handed code as written.
- **Forcing** is a match: matching a constructor's pattern forces the value,
  so trying `Lambda` on it and then taking anything, `seq a b = a ~ [Lambda _ _ -> b, _ -> b]`,
  is `intrinsics.seq`.

```apn
seq a b = a ~ [Lambda _ _ -> b, _ -> b]
seq 5 "ok"                      # "ok"
seq (head []) "ok"              # error: head of empty list
```

## Combinators: what a program means

Below lambdas there are two constants, and they are what an APN program
means:

```
K x y   = x
S f g x = f x (g x)
```

These are the calculus's names, not APN's: a program writes them `const`
([std/function](combinators.md)) and `<*>`, and its `S` is the natural number
after another.

Every lambda is sugar for `S`, `K` and application, by three rules (bracket
abstraction, `[x] e` read as "`x -> e` without `->`"): `[x] x` is `S K K`;
`[x] e` is `K e` where `e` has no `x`; `[x] (f g)` is `S ([x] f) ([x] g)`. So
`x -> x` is `S K K`, since `S K K x = K x (K x) = x`, and `x -> 5` is `K 5`.
A program is then a tree of `S`, `K`, applications and what the host supplies
(below), and running it rewrites the tree by the two rules.

So nothing binds a name: `->` is syntax, and a name is only where an argument
goes.

### The translation

The translation takes what the sections above leave (lambdas whose parameter
may be a pattern, applications, names, literals) to a tree. It is fixed,
because a program can see it (`==` compares trees, and a function can be
taken apart as one). Write `⟦e⟧` for the tree of `e`, and `[x] t` for taking
the name `x` out of the tree `t`:

```
⟦f a⟧        = ⟦f⟧ ⟦a⟧
⟦x -> e⟧     = [x] ⟦e⟧
⟦x, y -> e⟧  = [x] ([y] ⟦e⟧)          the same tree as x -> y -> e
⟦x⟧          = x                       a name, or a leaf (below)

[x] x        = S K K
[x] t        = K t                     when x is not in t
[x] (f a)    = S ([x] f) ([x] a)
```

The three abstraction rules are tried in that order and are the only ones: no
`I`, `B` or `C`, and no eta rule, so `x -> f x` is `S (K f) (S K K)`, not
`f`. Examples:

| Written | Tree |
| --- | --- |
| `x -> x`, `y -> y` | `S K K` |
| `x -> 5` | `K 5` |
| `x, y -> x`, `x -> y -> x` | `S (K K) (S K K)` |
| `(+ 1)`, `x -> x + 1` | `S (S (K (+)) (S K K)) (K 1)` |
| `x -> 1 + x` | `S (K ((+) 1)) (S K K)` |
| `x -> f x` | `S (K f) (S K K)` |

`x + 1` is the call `(+) x 1`, so the section and the lambda are one tree, and
`1 + x` is another.

**Names.** A name an enclosing `->` binds is taken out by `[x]`. Any other
name stands for the tree of what it names, shared rather than copied; a
definition that mentions itself makes the tree a cycle, which is what `fix`
means (`fix f = f (fix f)`). So `f = x -> x` and `g = y -> y` are one tree,
and `f == g`.

**Leaves.** What the host supplies (below) is a leaf: a number, a character
or a string written as a literal (a string is the list of its characters, a
leaf only for speed), a native, the world. `S` and `K` are leaves too, the
two everything else is made of.

**Patterns.** A function of several clauses (or a match's alternatives, or a
lambda whose parameter is a pattern) is one lambda over a fresh name per
parameter. Each clause is a function of `next`, the clauses after it given the
same arguments (written once, not copied into each test), that tests its
patterns in turn, then its guard, then gives its body:

| Pattern on `v` | Tests and binds |
| --- | --- |
| a name `x` | `(x -> rest) v` |
| `_` | `rest` |
| any other `p` | `truthy (fits v) [True = rest, False = next]`, `rest` given each name `p` binds |
| a guard `\| g` | `truthy g [True = rest, False = next]` |

`fits` is the run's test of `p` on `v`, a leaf as `==` is: a constructor's
pattern takes `v` apart (`v [C = a -> b -> rest, D = next]`), a literal is
`v == 0`, `(p : T)` is `isType T v` with `p` matched on `v : T`, and a pattern
may name what the patterns before it bound (`copy n (xs : Vect n Int)`). The
clauses are tried in the run's order for the arguments, the most specific
first (a value taken as it is before one converted), so that order is a leaf
too: given the arguments and the clauses, it gives each the ones after it, the
last `fail "no clause of f matches"`. A record of handlers is data (a list of
pairs), and `truthy` and the tests are functions, so a match is S, K and
leaves as well.

**Building a function from code.** `Lambda [x] [e]` is `x -> e` written as
code, so its tree is the same: `[x] ⟦e⟧` (a parameter that is a pattern goes
through the table above first). The interpreter stores it as a closure, as it
does every lambda, and the tree runner (below) builds the tree: the rules are
written once, there. What stays the host's is the quote: being handed code as
written (`[x + 1]`, in the scope it was written in).

What follows from the translation:

- **Equality.** Functions written alike are the same tree, whatever their
  parameters are called, so `==` comparing code written alike, parameters
  renamed alike, is equality of trees: `(+ 1) == x -> x + 1`, and
  `Lambda [x] [Lambda [y] [x]] == x -> y -> x`.
- **Code as data.** A function is its tree, so taking one apart needs no
  primitive of its own. `Lambda ps b` shows it as written, its patterns and
  body, rather than as the tree: every function keeps the source it was
  written from, which is the same function told readably.
- **How it runs.** The interpreter runs lambdas as closures, a faster way to
  compute the same thing, as it stores numbers as integers rather than as
  `S (S Z)`. Whatever it computes must be what the tree computes.
  `apn --sk` runs the trees instead, and prints the same (`rust/src/sk.rs`,
  whose test builds this page's table). A function becomes its tree, applied by
  the host's `S` and `K`, with each part of its body that mentions none of its
  names a leaf; clauses and matches go through the table above, and a block of
  definitions is the lambdas of [bindings](#bindings) over one fixed point the
  host ties as a cycle. A body whose bound names stand in another form (a block
  with an action or a pattern binding, a value given a type, a definition
  starting a new version of a name) runs as a closure, and so does a function
  whose patterns name one thing twice. A call in tail position takes no more
  stack, as in a closure, and an argument that `S`, `K` and arithmetic on whole
  numbers already computed reduce to a number is one
  ([tail calls](semantics.md#tail-calls-and-recursive-loading)).
- **What is written stays written.** Two host functions keep, in a tree, what
  the run reads of code, each given the bound names the code mentions. The
  quote gives the code itself: a list, a record, and a function made inside
  another, which so shows as written (`f 1` is `x -> x + y` after
  `f y = x -> x + y`) and runs as its tree once given its arguments. The other
  is applied to a part's value: it keeps the code an argument was written as
  (`debug (Some (x + 1))`) and what the checker decided of it (an undecided
  `return`'s monad, a `String`'s name), as Haskell passes type classes.

## What the host supplies

What no lambda defines, as names a program is given:

- numbers, characters and their arithmetic, kept exact and printed as written
  rather than as Church or Scott numerals;
- telling kinds of value apart: which constructor made a value (`tag`), and
  whether a value is a function (`intrinsics.isFunction`);
- the world: the effects (`print`, `Mutable`, files);
- `fail`, which stops with a message.

The binder (`->`) is not among them: it is sugar for `S` and `K`. Reading a
function's code (`Lambda`'s matcher) is reading its tree, shown as the source
it was written from.
