# Self-application and combinators

```apn
selfFactorial = (self -> n -> self self n) (self -> n -> n == 0 ? 1 : n * self self (n - 1))
selfFactorial 5  # 120
```

This is the supplied Scheme factorial translated directly into APN. `self`
replaces `!`, which APN reserves for negation. The definition does not refer to
`selfFactorial`: recursion comes from passing a function to itself.

```apn
factorialStep recurse n = n == 0 ? 1 : n * recurse (n - 1)
Y factorialStep 5      # 120
Z factorialStep 5      # 120
Theta factorialStep 5  # 120
fix factorialStep 5    # 120
```

The combinators are the prelude's, with no import. `S` and `K` are given
([intrinsics](intrinsics.md)): they are what every function is made of
([combinators](lambda.md)). Every other one is a term in them.

## The classical combinators

There are infinitely many combinators; this is a conventional useful collection,
not a claim to enumerate all of them. Each one's equation is what it does; its
definition is how it is made from `S` and `K`.

| Name | Equation | Definition |
| --- | --- | --- |
| `K` | `K x y = x` | given |
| `S` | `S f g x = f x (g x)` | given |
| `I` | `I x = x` | `S K K` |
| `KI` | `KI x y = y` | `K I` |
| `B` | `B f g x = f (g x)` | `S (K S) K` |
| `C` | `C f x y = f y x` | `S (B B S) (K K)` |
| `W` | `W f x = f x x` | `S S (K I)` |
| `M` | `M f = f f` | `S I I` |
| `T` | `T x f = f x` | `C I` |
| `V` | `V x y f = f x y` | `B C T` |
| `B1` | `B1 f g x y = f (g x y)` | `B B B` |
| `Q` | `Q f g x = g (f x)` | `C B` |
| `U` | `U f = f (f f)` | `S I M` |
| `Y` | `Y f = f (Y f)`, Curry's | `B M (C B M)` |
| `Theta` | `Theta f = f (Theta f)`, Turing's | `M (B (S I) M)` |
| `Z` | `Z f = f (x -> Z f x)` | `B M (C B (C (B S (B K M)) I))` |

`S K K == I`, since they are one tree. `M M` is the divergent term Omega; it is
intentionally not evaluated in demonstrations. `K` and `KI` leave their
discarded argument unevaluated.

## Fixed points and laziness

`Y`, `Theta` and `Z` use self-application, not named recursive calls. APN's
laziness lets `Y` produce values without immediately chasing self-application
forever. `Z` delays recursive application behind a lambda; APN still evaluates
it lazily, and `Z` is intended for function-valued fixed points. It is not a
switch to eager evaluation.

`fix` uses a shared lazy knot instead. Its one-element list ensures the binding
is a memoized value rather than a repeatable application action:

```apn
fix f = {
    result = [f (head result)]
    head result
}

take 5 (fix (xs -> 1 :: xs))  # [1,1,1,1,1]
```

A fixed point need not terminate: `fix I` has no productive outer value.
Strict recursion still has the host interpreter's bounded evaluation depth.

## What Haskell can express

Ordinary Haskell rejects the direct unwrapped `x x` pattern used here: assigning
one monomorphic type to `x` would require that type to contain itself as its
function argument type. That does not make fixed points or factorial impossible
in Haskell. Haskell supports recursive bindings and provides
[`Data.Function.fix`](https://hackage-content.haskell.org/package/base-4.19.1.0/docs/src/Data.Function.html),
with type `(a -> a) -> a`:

```haskell
factorial = fix (\recurse n -> if n == 0 then 1 else n * recurse (n - 1))
```

The distinction is the direct self-application encoding under the type system,
not whether the language can express recursion. APN accepts this encoding
because values do not have to satisfy that static type equation.

Run `apn examples/combinators.apn` for the complete demonstration.
