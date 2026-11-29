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

A constructed value is a function of one handler per constructor of its type,
in the order they are declared, giving its own constructor's handler applied
to its fields (the Scott encoding;
[variants](semantics.md#patterns-variants-and-scope)):

| Written | In lambdas |
| --- | --- |
| `Box x = _` | `Box = x -> k -> k x` |
| `Option a = Some a \| None` | `Some = x -> s -> n -> s x`, `None = s -> n -> n` |
| `unbox (Box x) = x` | `unbox b = b (x -> x)` |
| `o ~ [Some y -> y + 1, None -> 0]` | `o (y -> y + 1) 0` |
| `True`, `False` | `True = a -> b -> a`, `False = a -> b -> b` |
| `c ? a : b` | `truthy c a b` |

```apn
[..] <- import "std/option"
Some 123 (y -> y) 0             # 123
None (y -> y) 0                 # 0
Pair a b = _
Pair 1 2 (a -> b -> a + b)      # 3
True 1 2                        # 1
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

## What has no translation

Each of these is a [primitive of the core](core.md#the-primitives) that a
lambda does not express:

- **Types as sets** (`x : T`, `A | B` of types, `typeOf`, typed patterns): a
  lambda cannot ask which set a value is in, nor which type the checker gave it.
- **Actions** (`print`, `<-`, `Mutable`): a lambda is applied, never run; an
  action is a function of a world no program holds.
- **Code as data** (`[x + 1]` keeping its items as written) and `==` on
  functions: a lambda can be applied but not read.
- **Evaluation order** (`intrinsics.seq`) and `fail`: no lambda tells a value
  from one that never finishes, nor stops with a message.
- **Numbers, characters and strings** are kept as primitive values, exact and
  printed as written, rather than as Church or Scott numerals.
