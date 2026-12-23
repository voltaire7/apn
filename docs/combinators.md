# Self-application and combinators

```apn
selfFactorial = (self -> n -> self self n) (self -> n -> n == 0 ? 1 : n * self self (n - 1))
selfFactorial 5  # 120
```

This is the supplied Scheme factorial translated directly into APN. `self`
replaces `!`, which APN reserves for negation. The definition does not refer to
`selfFactorial`: recursion comes from passing a function to itself.

## The classical combinators

A combinator is a function whose body uses only its own parameters. The ones
Haskell names are in `std/function`, under Haskell's names:

```apn
std <- import "std"
[..] = std.function
```

| Classical | APN | Equation |
| --- | --- | --- |
| `I` | `id` | `id x = x` |
| `K` | `const` | `const x y = x` |
| `S` | the operator `<*>` | `(f <*> g) x = f x (g x)` |
| `B` | `compose`, or the operator `\` | `compose f g x = f (g x)` |
| `C` | `flip` | `flip f x y = f y x` |
| `W` | `join` | `join f x = f x x` |
| `Y` | `fix` | `fix f = f (fix f)` |

`<*>` and `map` are any functor's, functions included ([monads](semantics.md#monads-and-instances)):
`map f g` is `compose f g`, and `(/) <$> foldl (+) 0 <*> length` is the average
of a list. Haskell's `join` works in any monad; functions are none here, so this
one is of functions alone. The others Haskell has no name for, and they are short enough to write where
they are used: `KI` is `const id`, `T` is `flip id`, `V` is `x, y, f -> f x y`,
`M` is `x -> x x`.

`const` and `<*>` are enough to write every other one: `id` is
`const <*> const`, `compose` is `const (<*>) <*> const`. They are the `K` and `S`
every function is made of ([lambda calculus](lambda.md#combinators-what-a-program-means)).
`const` leaves its discarded argument unevaluated.

## Fixed points and laziness

```apn
factorialStep recurse n = n == 0 ? 1 : n * recurse (n - 1)
fix factorialStep 5                       # 120
yCombinator f = (x -> f (x x)) (x -> f (x x))
yCombinator factorialStep 5               # 120
```

`yCombinator`, Curry's `Y`, uses self-application and no recursive binding.
APN's laziness lets it produce a value without chasing the self-application
forever, so no variant that delays it (`Z`) is needed. `(x -> x x) (x -> x x)`
is the divergent term Omega.

`fix` uses a shared lazy knot instead. Its one-element list ensures the binding
is a memoized value rather than a repeatable application action:

```apn
fix f = {
    result = [f (head result)]
    head result
}

take 5 (fix (xs -> 1 :: xs))  # [1,1,1,1,1]
```

A fixed point need not terminate: `fix id` has no productive outer value.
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
