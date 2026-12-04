# Lambda calculus

The lambda calculus has three forms: a name `x`, a function `x -> e`, and an
application `f e`. This page writes each APN form in those three where it can,
and lists the forms it cannot. [Semantics](semantics.md) stays authoritative
for what a program means; each row links to its rule, and
`tests/lambda-test.ts` runs the rows beside their translations.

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

A name is bound for its whole scope, so a definition may use itself; `fix`
(`std/combinator`, as is the self-applying `yCombinator f = (x -> f (x x)) (x -> f (x x))`)
gives the calculus that, with no named recursive call:

```apn
[yCombinator] <- import "std/combinator"
fact = yCombinator (f -> n -> n == 0 ? 1 : n * f (n - 1))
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

A list is `Cons` and `Nil`, so in lambdas `x :: xs` is
`c -> n -> c x xs` and `[]` is `c -> n -> n`; but applied to a value a list
is indexed (`xs 0`, [records](semantics.md#records)), so APN takes one apart
by its patterns only. A record is the list of its (key, value) pairs, and
`r.x` is a lookup in that list. A view's pattern is already a function: its
matcher, applied to the value, gives the fields
([views](semantics.md#patterns-variants-and-scope)). A number is not stored as
`S (S Z)`, but the views take it apart as if it were: `Z` is `s -> z -> z`
and `S k` is `s -> z -> s k`.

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
- **Forcing** is a match: matching a view forces its value, so trying
  `Lambda` on it and then taking anything, `seq a b = a ~ [Lambda _ _ -> b, _ -> b]`,
  is `intrinsics.seq`.

```apn
seq a b = a ~ [Lambda _ _ -> b, _ -> b]
seq 5 "ok"                      # "ok"
seq (head []) "ok"              # error: head of empty list
```

## Combinators

`->` is itself sugar, over two constants:

```
K x y   = x
S x y z = x z (y z)
```

Every lambda becomes `S` and `K` by three rules (bracket abstraction, `[x] e`
read as "`x -> e` without `->`"): `[x] x` is `S K K`; `[x] e` is `K e` where
`e` has no `x`; `[x] (f g)` is `S ([x] f) ([x] g)`. So `x -> x` is `S K K`,
since `S K K x = K x (K x) = x`. A term is then data, a tree of `S`, `K` and
applications, as a number is `S` and `Z` (no relation: the prelude's `S` is
the successor). Two rules rewrite it. APN does not run programs this way:
terms grow large, and printing and errors would lose the names written.

## What the host supplies

What no lambda defines, as names a program is given:

- numbers, characters and their arithmetic, kept exact and printed as written
  rather than as Church or Scott numerals;
- telling kinds of value apart: which constructor made a value (`tag`), and
  whether a value is a function (`intrinsics.isFunction`);
- the world: the effects (`print`, `Mutable`, files);
- the quote, and `fail`, which stops with a message.
