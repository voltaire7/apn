# Static checking and value-dependent patterns

APN checks source before execution by default, with inferred types and explicit
`Dynamic` boundaries. Files, REPL submissions, and browser builds use the same
checker. No execution flag is required:

```sh
apn examples/types/dependent-vectors.apn
apn --check examples/types/dependent-vectors.apn
apn --lint --types --json examples/types/dependent-vectors.apn
```

`--check` checks source and its statically named dependencies without running
expressions. Unknown names,
incompatible calls, and implicit unresolved boundaries are errors before any
expression in that submission runs. The REPL preserves inferred bindings and
merges function clauses between submissions. Failed static checks install no
bindings. If execution fails, the submission's binding map is restored; already
performed I/O and mutations of reference contents are not undone.

`--lint --types` and optional editor diagnostics run the same check, imports
included, and report every issue it finds rather than stopping at the first. A
file linted alone may be a module of a program further up, so its imports
search every parent folder; a standard library file is checked as its import is.

The checker infers polymorphic functions, propagates application constraints,
checks structural record fields, constructor patterns,
and dependent list lengths. Inner scopes may shadow names with another type.
Distinct typed input domains remain overloads. No `::` declaration is
required.

All code is checked, whether it runs or not: a value nothing reads (`x = "a"
+ 1` is an error even unused) and a function nothing calls, whose parameters
are of the types their uses decide. `upper x` makes `x` a `String`, so `h x =
upper x + 1` is an error; a parameter written with a type has it (`greet (name
: String) = name + 1` is one too); a function of one clause decides its
argument's type by its typed parameter (`g (n : UInt)` makes `x` in `g x` a
`UInt`), while one whose clauses choose by type leaves it open. A use that
several types fit (`x * 2`: a number, or a list element by element) leaves the
parameter one of them, and a later use none of them fits is the error (`x + 1`
then `upper x`). A function that some arguments make well-typed checks, each
call checked with its own: `area w h = w * h ++ " m2"` holds for lists, and
`size r = r.width * r.height` for records with those fields.

What a native needs of its argument beyond its type is shown by what the code
has established on the way there: `head` and `tail` take a list shown not to be
empty. A test shows it (`null xs ? 0 : head xs`, `!(null xs) ? head xs : 0`),
and so does taking the list apart (`x :: rest`); a value read twice is one value
(`null e.files ? 0 : head e.files`), and so is a call made again with the same
arguments (`h n > 0 ? 5 / h n : 0`), and a condition the path has settled is
taken the way it settled. Where nothing shows it (`head xs` for `xs` counted
from input, or the branch where `null xs` holds), the call is a static error
that says to take the list apart, test it, or mark it `Dynamic`. A list the
check computes needs nothing shown: `head [1,2]` is 1. Division and
remainder (`/`, `%`, `quotient`, `remainder`, `modulo`) take a divisor shown not
to be zero (`n == 0 ? 0 : 10 / n`, `n > 0 ? 10 / n : 0`) unless it is inexact: a
`Float` divisor needs nothing, a zero one being IEEE division, while a `Number`
may be an `Int` (`10 / sqrt t` needs a test, `10.0 / (sqrt t : Float)` none).

A refinement given a value only the run knows takes it the same way: `x :
Positive = t` (with `Positive = (n : Int) | n > 0` and `t` the clock) is an error
that says to test it first, `t > 0 ? (t : Positive) : 1` checks, and `t > 5 ? f
t : 0` does for `f (n : Positive)`, `t > 5` showing `t > 0`.

A `Vect` given a list only the run knows takes it where its length is shown:
`xs : Vect 3 Int` for an `xs` counted from input is an error that says to test
its length first, and `length xs == 3 ? (xs : Vect 3 Int) : [1,2,3]` checks.

A function is checked at each of its calls with that call's values, as a typed
parameter is ([semantics](semantics.md)): what it needs of its parameters each
call shows, so `f xs = head xs` is no error while nothing calls it, `f [1]`
checks, and `f xs` for an `xs` counted from input is the error unless `f`
tests `xs` first. Recursion on a value the check cannot know is followed once
for each set of argument types; a call that repeats them gives a value of a
type of its own.

What is shown comes from comparisons as arithmetic: `length xs > 0` shows `xs`
is not empty, and the lists the natives make have lengths of their own
(`tail xs` one less than `xs`, `map f xs` as many, `filter p xs` no more,
`xs ++ ys` the two's sum, `[1]` one), so `length xs >= 2 ? head (tail xs) : 0`
checks and `head (xs ++ [1])` needs nothing. Facts are only those the code
established before the call, never a guess about the values: what the prover
cannot show is the error.

A choice between values has either type, as a list's items do (`[1, "a"]` is
`List (Int | String)`): a conditional's branches (`x ? "yes" : False` is
`String | Bool`), a `match`'s alternatives and a function's clauses. Such a
value is used where every choice fits (`(c ? 1 : 2.5) + 1`, `func x == "yes"`,
`print`), or narrowed by a pattern: a `match`, or clauses for each type, which
each choice reaches as the runtime dispatches it. So `func x ++ "!"` is an
error, since a `Bool` cannot be appended, and so is a block statement that is
an action on one branch only. Where the checker knows which is taken (a known
condition, argument or scrutinee), the value has that one's type:
`func True ++ "!"` checks. A conditional is a `match` on its condition (see
[semantics](semantics.md)), so the two check alike, and choices that are lists of
one type keep it, lengths included. Choices unify where they can without breaking
another use: in `x > 0 ? x : "neg"`, `x` stays a number, as `x > 0` needs. Values
of one constructor hold either value (`c ? Some 1 : Some "a"` is
`Option (Int | String)`), except where a parameter is what a field's function
takes or a cell holds: a `Handler (a -> String)` takes one type, so a
`Handler Int` or a `Handler String` stays that choice. A choice of functions is
applied as each would be. So a choice of one monad's values is that monad, and
`>>=` binds it. As in Haskell
(`f a -> (a -> f b) -> f b`), `>>=` keeps its left side's monad, whichever
value its function gives: `Some n >>= k` is an error when `k` may give a list,
as is binding a choice of two monads (`c ? Some 1 : [2]`). Clauses with an earlier one's patterns but another
result type are instead an overload the context chooses
([overloading on the result type](semantics.md#overloading-on-the-result-type)).

```apn
func x = x ? "yes" : False
print (func True ++ "!")           # yes!
describe (s : String) = s ++ "!"
describe (b : Bool) = b ? "T" : "F"
print (describe (func False))      # F
# t <- currentTime; func (t > 0) ++ "!"   static error: cannot append Bool and String
```

A parameter is known from what the code does with it. Reading or assigning a
field makes it a record with that field whose other fields stay open:
`f r = { r.a = 5; r }` accepts any record with an `a`. A function parameter,
or a function read from a parameter's record (`p.call`), has one type like any
parameter (`g 1` and `g "a"` conflict), but its first call does not fix the
length of a list argument: `g [1]` and `g [1,2,3]` both check. A conditional
whose branches are lists of one length (`c ? [x,y,z] : [0.0,0.0,0.0]`) is a list
of that length holding either branch's items. Arithmetic between a `Float` and
an `Int` the checker knows fits binary64 exactly (the literal in `dt / 8`) is a
`Float`, as at runtime; with an unknown `Int` it is the general `Number`
([lossless promotion](semantics.md#inspection-and-numbers)). Matching a constructor
pattern against a `Dynamic` value (`(Got (Ok q))` for a `Got Dynamic` field) is
checked when it runs, as everything `Dynamic` is.

A function, lambda, or lazy value reads the names it uses when it runs, so
after a name is rebound (by a definition or a `[..]` opening a checked load) it calls the new
definition. The checker follows this: code that reads a rebound name is
checked again against the new definition, and so is code that reads that
code in turn. A later use is checked against the result. A definition that
no longer checks is an error only where it is used afterwards. The error
names the original problem; its hint names the chain of readers back to the
rebound name (`'d' reads 'b', which reads 'c', which was rebound ...`):

```apn
c n = n * 2
f x = c x
c s = s ++ "?"
print (f "a")                      # a?; f calls the new c
# print (f 1)                      # static error: cannot append Int and String
```

```apn
identity x = x
print (identity 123)
print (identity "hello")

unwrap (Some x) = x
unwrap None = 0
```

A known call such as `unwrap (Some "hello")` conflicts with the numeric fallback.
The function's clauses are checked together, rather than treated as unrelated
functions.

Input patterns and result constructors can make a function's inferred type
explicit in its definition:

```apn
twice (x : Int) = { x + x } : Int
# Equivalent lambda: twice = (x : Int) -> (x + x : Int)
print (typeOf twice)                   # Int -> Int
```

Here `({ ... } : Int)` is ordinary constructor application. The displayed
`Int -> Int` describes the function's type; writing that arrow in an expression
creates a lambda. See [typed definitions and function contracts](pattern-functions.md#typing-a-function-through-its-definition).

## Explicit runtime boundaries

`(expression : Dynamic)` explicitly opts that expression out of static checking.
Parsing still applies; unknown names and invalid operations inside it fail if
execution reaches them. Its result has static type `Dynamic`, and the check does
not compute it: what uses it is checked at its first use (below), and a type it
meets is its type from then on (`(d : Int)`, or a function's declared result).
Only `[..]` computes it, for the names it opens, as scope is known before the
run (`[..] <- (load "parser" : Dynamic)`). Unmarked unknowns
elsewhere still fail ordinary execution and `--check`; a boundary does not disable
checking for the rest of the file.

```apn
value = 41 : Dynamic
(value : Int) + 1                     # 42; Int validates at runtime
(("hello" : Dynamic) : Int)           # runtime error

increment : Int -> Int = (x -> x + 1 : Dynamic)
increment 41                          # 42
bad : Int -> Int = (x -> "hello" : Dynamic)
bad 1                                 # runtime error: result is not an Int

accept (x : Dynamic) = x               # explicit dynamic parameter
accept "hello"
```

A `Dynamic` value is checked at its first use: a function given one checks it
against its parameter's type at that call, and the call has the function's
result type, as with any other argument; of a function with several cases
(an operator's overloads) each the `Dynamic` may take gives a choice. `+`
takes numbers and, element by element, lists of them, so `(123 : Dynamic) +
321` is a `Number | List Number`, used as every type it may be: giving it
where a `String` is needed is a static error, and so is appending to it
unless the program narrows the `Dynamic` first (`(d : Int) + 321`). Only what
takes any value passes a `Dynamic` on as it is: a type variable's parameter
(`id`, `Some`, a list's item), `(x : Dynamic)`, a constructor's `Dynamic`
field. An ascription (`(value : Int)`), a constructor or a function contract
checks it the same way. A variant pattern such as `Some x` does not validate an
inferred payload type merely by matching its tag.

```apn
square x = x == 0 ? 0 : x * x
square (2 : Dynamic)                  # 4: checked to be a number at the call
func = (123 : Dynamic) + 321          # a Number | List Number
# func ++ "!"                         # static error: a Number is no list
total = ((123 : Dynamic) : Int) + 321 # an Int
```

A `(x : Dynamic)` parameter changes how `x` is checked, but does not hide unrelated
errors in the function body. Self-application does not need Dynamic; recursive
inference already supports it.

Runtime projections use APN's existing constructor rules, including lossless
integer conversion and explicit floating-point rounding. Function contracts
check arguments and results when called. `Vect` checks length and checks element
conversions when demanded. Dynamic keeps existing evaluation rules: `=` actions
remain repeatable, `<-` captures their result, and unused list elements stay lazy.
It preserves Mutable identity rather than copying its current contents.

### Guarded writes

Checked execution protects names installed by `[..]`, `import`, or `load` from
changing existing binding types. New names may be added, but using a
runtime-created name in checked code still requires a Dynamic boundary or an
explicitly checked projection.

These guards are conservative: existing record fields and positional list types
must be preserved, including list length. Additional record fields are allowed.
Lazy record/list payloads are checked when demanded, so a nested error can occur
on a later read. Scalar batch writes are validated before publication. Type
descriptors cannot be replaced by different descriptors this way, nor opaque
references by different references. `set` also guards existing `Mutable` payload
types in checked execution, including writes inside Dynamic expressions.

A function can be replaced only where it was captured with an explicit contract
(`(f : Int -> Int) <- return (x -> x)`), and the replacement retains it.
Replacing an uncontracted function is rejected. A deferred action declared with
`=` is also a function: the guard does not run it to discover its result type.
Use `<-` when the binding should hold the evaluated value or contract. These
restrictions protect checked assumptions without evaluating arbitrary functions
to guess their types.

For embedding, call `interpreter.enableChecking()` before the first `run`.
This installs the stateful checker and runtime guards used by the CLI. The raw
`Interpreter` API remains available for internal runtime tests and hosts that
supply their own validation; it still infers each run's types, reporting no
type errors, because typed patterns, result-type overloads and monads decide
by them. `checkedExecution = True` alone enables runtime guards; it does not
report type errors. A successful check involving Dynamic is not a promise that
its runtime checks will succeed.

See [the runnable boundary example](../examples/types/dynamic-boundaries.apn).

## Values as type arguments

`Vect n elementType` describes a list of exactly `n` elements. `n` is an
ordinary nonnegative exact integer value. The constructor validates length
and applies the element type lazily, following APN's existing lossless
conversion rules.

```apn
Ints n = Vect n Int
xs = [10,20,30] : Ints 3
print (typeOf xs)                 # Ints 3, which is Vect 3 Int
xs 0 = 40                        # still Int, still length 3

copy n (values : Ints n) = values
copy 3 [10,20,30]
# copy 3 [10,20]                 # static length error in checked mode

appendOne n (values : Ints n) (value : Int) = values ++ [value] : Ints (n + 1)
```

A name a typed pattern's type does not know yet is bound by the value:
`(xs : Vect n a)` binds `n` to the length and `a` to the elements' type, and
`(xs : List a)` binds `a`, so `first (x::_ : List _) = x` works on `[1..]` (`_`
binds nothing, as in any pattern; lint warns about a bound name nothing uses).
A type variable is the checker's: the run reads no element for it (`a` is
computed only if the body uses it, from the first of the lists sharing it that
has elements), compares it with nothing, and a conversion to a type naming it
checks nothing against it. So `(xs : Vect n a)` takes `[1, "s"]` and never
evaluates `head [missing, 2]`'s `missing`, and `reverse (xs : Vect n a) :
Vect n a` declares only that the length is kept. A free `n` takes a list whose
length the check cannot find, as a type variable takes any type. A length
bound earlier must agree: `h (xs : Vect n a) (ys : Vect n a)` requires equal
lengths, statically where they are known and when it runs otherwise. Which names a pattern binds follows
the rule for written function types: a name an earlier parameter bound is
that value; a name bound to a type or function keeps it; any other lowercase
name in a type position is bound by the pattern. A length, being a value, is
the reverse: it keeps a name bound to a value, and binds any other, such as a
function's name (even one defined later), which no length is.

The check gives a type variable one type: the first argument naming it decides
it, and each later one is of that type or a narrower one. After `f : List a ->
List a -> Int`, `f [1] [True]` is an error and `f [1, "a"] [2]` is not.

A length the check cannot find (it is computed from input, or evaluating it
spends the check's budget) is an error for a list written there, since nothing
counts it when the program runs: test it first (`n == 3 ? ... : ...`) or mark
it `Dynamic`. In a function, the length a parameter gives is each call's.

```apn
app (xs : Vect n a) (ys : Vect m a) = xs ++ ys : Vect (n + m) a
typeOf (app [1,2] [3])           # Vect 3 Int
```

Later parameter patterns can refer to earlier argument bindings. A dependent
function application substitutes the supplied index into subsequent parameter
and result types. The checker normalizes integer constants and affine index
expressions (addition, subtraction, multiplication by a known constant).
Known contradictory lengths are rejected. A list whose type leaves its length
open, passed where a length is required (a list pattern `[a,b,c]`, `Vect 3`),
has the length evaluating it finds (see below): `g (tail [0,1,2])` checks
for `g [a,b]`. Lengths evaluation cannot find and unsupported index
computations are dynamic boundaries: strict mode requires an explicit
`Dynamic` boundary, while ordinary execution retains runtime validation.

Length validation checks the list spine through the expected size plus one
cell. It rejects an infinite list promptly when the requested size is finite,
without evaluating its elements. Element conversion errors surface when those
elements are demanded. `isType (Vect n t) value` checks length and membership;
index updates retain the vector descriptor and element conversion.

Type aliases can receive values as well as types:

```apn
Choice flag = flag ? Int : String
(123 : Choice True)
("hello" : Choice False)
```

Generic variant declarations still use their existing type-parameter
behavior; value-dependent aliases and Vect provide the value-indexed layer.

### Evaluating code in types

The checker evaluates the pure code a type needs, as the program would: a
length, a condition choosing a type, or a function returning a type. It runs
your functions on what is known (literals, earlier definitions, other known
results), never performs an effect, and stops after a fixed number of steps.

```apn
SelectedType flag = flag ? Int : String
sizeFor n = n * 2
cellType 0 = Int
cellType _ = String
(5 : SelectedType (isEven 4))          # Int: isEven 4 is True
# SelectedType (isEven 3) 5            # static error: String is required
# Vect (sizeFor 2) Int [1,2,3]         # static error: expected 4, got 3
("text" : cellType 1)                  # String
```

Typing is static: outside `Dynamic`, nothing is checked when the program runs.
A type that evaluation cannot decide is a static error that says to mark the
code `Dynamic`, never a guess: one depending on program input, or on a
`Mutable` cell read out of run order (its contents depend on when it runs). A
type depending on a parameter is checked with the parameter as written (`Vect
n a` for `(xs : Vect n a)`), so a length a function declares holds for every
value of it and on each branch: after `f : (n : Int) -> Vect n Int`, `f n =
[1,2]` is an error though `f 2` alone is called, as is `f 1 = []`. So does a
function's type: after `m : Int -> Int -> Int`, `m n = k -> "a"` is an error though
nothing calls `m 1 2`. A value a type
needs (a `Vect`'s length, whether a value is in a refinement, the condition an
alias chooses its type by), through a name as written in place, that does not
finish within the step budget, or nests calls deeper than the checker follows,
is an error, as typing a call past its bound is: past it nothing tells whether
it finishes at all (`loopy n = loopy (n + 1)` in a type never does). The budget
is 2000000 steps per top-level statement, an action run taking 100 of them, so
a program that never ends (`loop (print "hi")`) starts at once;
`apn --check-budget=N` sets it, and
`--check-budget=none` lifts it, so the checker decides what takes longer, and
runs forever on what never finishes. A list's length that only sharpens a
call's type (the list a function taking lists apart by length is given) is
measured only where that is cheap, within 300 steps even with `none`, and left
unknown past them: an endless list has none to find (`rest fibs`, for
`rest (_ :: xs) = xs`, `rest [] = fail "empty"` and `fibs = 0 :: 1 ::
zipWith (+) fibs (rest fibs)`). Either way checking performs no effect: the budget bounds work, not what
the code may do.

- A type chosen by an undecided condition (`SelectedType (n > 3)` with `n` a
  parameter or from input) must take the value whichever way the condition
  goes; else it is a static error unless the value is marked `Dynamic`.
- A parameter's type may name the parameters before it, and a clause's literal
  decides them: after `show : (flag : Bool) -> SelectedType flag -> String`, the
  `n` of `show True n` is an `Int` and the `s` of `show False s` a `String`.
- A `Vect` length evaluation cannot decide (one counted from input) is a static
  error unless the code is marked `Dynamic`.
- A list a recursive function builds has the length evaluation finds:
  `(toList 3 : Vect 3 UInt)` checks, and `(toList 3 : Vect 2 UInt)` is a static
  length error.
- An expression a type needs that fails (`(xs : Vect (1/0) Int)`) fails where the
  program demands it, as any other value does: laziness means a type nothing
  uses never fails.

```apn
# "few" : SelectedType (n > 3)         # static error: n > 3 wants an Int
labelled n = ("few" : Dynamic) : SelectedType (n > 3)
labelled 2 ++ "!"                      # "few!"
# labelled 5                           # runtime error: Int expects a number
```

## Indexed families

A variant's constructor may say which type it makes, after `->`: its family's
arguments can then be values, computed from its fields (as Idris writes
`Nil : Vect Zero a` and `(::) : a -> Vect k a -> Vect (Succ k) a`). `VNil` and
`VCons` below are new constructors, so `Vec` is a type of its own; a family
naming the list's own `Nil` and `Cons` is one of lists, as `Vect` is (below).

```apn
Vec n a = VNil -> Vec Zero a | VCons a (Vec k a) -> Vec (Succ k) a
xs = VCons 1 (VCons 2 VNil)
typeOf xs                         # Vec 2 Int
typeOf VNil                        # Vec 0 a
(xs : Vec 2 Int)                  # checks; Vec 3 Int xs is a static error

append VNil ys = ys
append (VCons x rest) ys = VCons x (append rest ys)
typeOf (append xs xs)             # Vec 4 Int

len (_ : Vec n _) = n             # binds the index: len xs is 2
first (VCons x _) = x              # first VNil is a static error
```

A family's parameters may also be written as a lambda, as `f = x -> e` is
`f x = e`: `Vec = n, a -> (VNil -> Vec Zero a | VCons a (Vec k a) -> Vec (Succ k) a)`
(or `n -> a -> (...)`) declares the same `Vec`; the constructors stand in the
parentheses, on one line or each on its own line after a `|`.

A constructor without `->` makes the family with its arguments open, as for
any variant. A value's indices are the constructor's result type with the
names its fields give: `k` from the tail's own indices, `a` from the
element; they are computed when asked for (`typeOf`, a typed pattern, a
conversion). A name nothing gives is any type (`VNil`'s `a`). Applying the
family to a value of it checks the indices: statically when evaluation knows
them, otherwise when the program runs. A clause may state its result's
indices, checked the same way:

```apn
app (VNil : Vec n a) (ys : Vec m a) = ys : Vec (n + m) a
app (VCons x r : Vec n a) (ys : Vec m a) = VCons x (app r ys) : Vec (n + m) a
```

The checker proves such claims by induction, as Idris does. Indices are sums
over naturals (`Zero`, `Succ k`, literals, `+`, `*` by a literal). A constructor
pattern refines its parameter's index: `VNil` makes `n` zero, and `VCons x r`
makes it one more than `r`'s. A recursive call meets the claim of the clause
it takes, one case per clause, but only where one argument position shrinks
(a part of the parameter's pattern, like `r`) in every recursive call. A
function whose clauses are all proven gives its claim to later callers, too;
one that claims nothing gives what its body does (`two x r = VCons x (VCons x r)`
adds two), and a constructor under another name (`c = VCons`, `c = (::)`) is
that constructor.
A claim that differs from its body by a constant, in a case that can happen,
is a static error at the definition, whether or not anything calls it:

```apn
app (VNil : Vec n a) (ys : Vec m a) = ys : Vec (n + m) a
app (VCons x r : Vec n a) (ys : Vec m a) = VCons x (app r ys) : Vec (n + m + 1) a
# the claim Vec (n + m + 1) a does not hold: when r is VNil, n + m + 1 is
# m + 2 but the body's index is m + 1
```

The error names the clause whose claim is wrong, not one that only assumed
it. What the proof cannot decide (a difference that depends on the indices, a
recursion that does not shrink, a body it cannot follow) is no error at the
definition: each call's result is checked against the claim.

A vector's pattern is `(xs : Vec n a)`, which binds `n` and `a` (see
[patterns](semantics.md#patterns-variants-and-scope)). `n` is the vector's
length in the check too: a clause taking `[]` may give a `Vect n a` of no
items, and two parameters `Vect n a` and `Vect n b` are of one length.

## Inferring arguments from a vector pattern

```apn
append ([] : Vect n a) (ys : Vect m a) = ys : Vect (n + m) a
append (x::xs : Vect n a) (ys : Vect m a) =
    (x :: append xs ys : Vect (n + m) a)

append [1,2] [3,4]              # [1,2,3,4]
```

The first pattern introduces length `n`, element type `a`, and the contents.
The second introduces `m` and requires the same `a`. These are ordinary local
values available in the body. `Vector` was renamed `Vect`, which the prelude
declares as the family of lists counting their elements:

```apn
Vect n a = Nil -> Vect Zero a | Cons a (Vect k a) -> Vect (Succ k) a
```

A family of lists, one whose alternatives are the list's own constructors
(`Nil` and `Cons`, or `[]` and `a :: Vect k a`, by what the names are bound
to), is sugar for a type function's clauses: each alternative is the clause
its result names, so this is

```apn
Vect Zero a = Nil
Vect (Succ k) a = Cons a (Vect k a)
```

and an index is a pattern (`Zero` or `0`, `Succ k` or `k + 1`, a name).

`Vect 3 Int` is the type of three `Int`s, and its values are ordinary lists:
`Vect` is the prelude's `List a = Nil | Cons a (List a)` (see
[type descriptions](semantics.md#type-descriptions)) with each alternative saying its index.
Nothing about `Vect` is built in: its length, `n`, is read off its clauses by
induction (the base clause gives `d` elements, each step `c` more, so the
length is `c * n + d`), and the runtime and the checker follow any type
function of lists by that length, even where it is unknown
(`Vect (n + m) a`). With `Pairs Zero a = []` and
`Pairs (Succ k) a = a :: a :: Pairs k a` it is `2 * n`: `Pairs 2 Int` is four
`Int`s, `(xs : Pairs n a)` given `[1,2,3,4]` binds `n` to 2, an odd-length list
is a static error where it is known, and `(0 :: 0 :: xs : Pairs (n + 1) Int)`
checks. Functions of the same length are the same type (one counting `n` is
`Vect`). A function of lists of another shape (elements of other types, a
length no `c * n + d` gives) is run backwards in a pattern instead: each
clause's result is matched as a pattern, the elements' types binding its type
variables and its parameters (`Zero`, `Succ k`) built back; a value that no clause
describes does not match, and the checker leaves its parameters to the run. In a typed pattern a type's arguments take nothing after them,
so `(xs : Vect n Int)` and a program's own `(Lst n Int xs)` read alike.
`(xs : Vect n Int)` constrains the element type explicitly, and `(xs : Vect 3 a)`
constrains the length. For computed type expressions, the existing form
`((Vect (n + 1) Int) xs)` remains available.

The checker refines `n` to zero in the empty branch. In the cons branch the
tail has length `n - 1`, and so does an `x::xs` alternative of a `match` on the
vector (`xs ~ [[] -> 0, x::rest -> 1 + count rest]`): an alternative meets
the scrutinee as a clause meets its parameter. A parameter whose typed pattern
binds its length takes a list of any length, so a recursive call may pass a
shorter one. A claim around a `match` (or a ternary) is checked in each alternative under
that alternative's own facts, as a clause's is: `[]` makes the length zero,
`x :: rest` gives `rest` one less, and a name takes the scrutinee as it is.
Every alternative meeting the claim gives the `match` that length; one that
differs by a constant is a static error:

```apn
append (xs : Vect n a) (ys : Vect m a) = {
    xs ~ [
        [] -> ys
        x :: rest -> x :: append rest ys
    ]
} : Vect (n + m) a
``` An explicit result constructor supplies a recursive
signature before the body is checked; affine arithmetic establishes the sum.
The example passes strict checking without executing either branch.
Returning `(ys : Vect (n + m + 1) a)` in the empty branch is a static error.
Written with lambdas, `append = Vect n a xs -> Vect m a ys -> Vect (n + m) a
{...}`, it is checked the same way, and an empty first list leaves `a` for the
second pattern to bind.

At runtime an annotated vector supplies its descriptor without forcing its
elements. An ordinary finite list must be traversed to infer its length and
homogeneous element type; this can force elements. Mixed element types fail
the pattern. A fixed length inspects at most that length plus one cell, so an
infinite list is rejected promptly. Inferring an unknown length from an infinite
list cannot finish, but remains interruptible.

An empty unannotated list provides no element-type evidence. Its type binder
stays open for another vector argument to determine. If every argument is
empty, it remains a polymorphic empty-vector element type, displayed with the
binder name. `([] : Vect 0 Int)` supplies explicit evidence instead.

## Repeated names

```apn
same x x = x
same 3 3                         # 3
# same 3 4                       # no matching clause

(x, x -> x) 3 3                  # 3
```

Within one parameter list, the first occurrence binds and subsequent occurrences
compare using APN equality. This also applies inside list and record patterns.
The names shadow outer bindings; separate nested lambdas introduce separate
scopes. `_` is always an independent wildcard, so `(_, _ -> 1) 2 3` returns 1.
A repeat is a test the run makes. In a function's only clause the checker
requires compatible types, as no other clause could take the call (`f x x = x;
f 1 True` is an error); in one of several it decides no type, as values of
different types are unequal and the next clause is tried (`f x x = True; f x y =
False` gives `False` for `f 1 "a"`), as with a repeated type, `(x : t) (y : t)`.
Comparing infinite lists may not terminate. Function equality retains APN's
existing behavior; repeated patterns do not prove function equivalence.

## What the check reports

The check runs the program's pure code first. A failure it reaches there, with
nothing it does not know involved, happens whenever the program runs, so it is
an error before it does, whatever the failure is: `1 / 0`, `[1,2] 5`, a match
nothing fits. The run keeps only what is its own: what the program says (`fail`,
`throw`), what the host answers (a file that is not there) and what never ends.
Code that is not reached (a function nothing calls, a value nothing reads) is
checked for its types alone.

What it does not know (a parameter, input) it holds as a value of a type, and
runs the code with that:

- a parameter is of the type written with it, or of one its uses decide
  (`upper x + 1` is an error whatever `x` is); one of a function type takes and
  gives what the type says (`f (m : Int -> Int) = m "a"` is an error), one of a
  record type has its fields, one of `IO a` is an action yielding an `a`;
- a value of a declared type is each of its constructors in turn, with fields
  of the types they declare (`m ~ [Some x -> x ++ "a"; None -> ""]` is an error
  for `(m : Option Int)`), and a condition goes each way;
- a function given to `map`, a fold or `>>=` is applied to a value of the type
  it is given there, a fold's accumulator growing from its seed (`foldl (acc ->
  x -> x :: acc) [] xs` is a list of `xs`'s items);
- a value given to a typed parameter is read through as its type says, whether
  or not the function reads it: `[["a"]]` is no `List (List Int)`.

What such a function needs of its parameters' values (`head xs` a list that is
not empty) is shown at each call.

## What is checked when it runs: only Dynamic

As Haskell's checker, the check decides what it can and rejects what it
cannot prove, unless the program marks the code `Dynamic`: that is all that is
checked when it runs. A parameter applied and counted (`f xs = [xs 0, length xs]`) is a
collection, so a function given there is an error; a type function's clauses
are chosen by its arguments (`Pick True = Int`, then `5 : Pick True`); `with v
k x` is typed as `v k = x`; a record's entry replaced by a pair takes a written
key (`v 0 = ["y", 2]`); and code joined after code the check cannot follow
(`take 1 code ++ [x * 3]`) is marked `(take 1 code : Dynamic)`. A clause's
patterns choose the clause (a typed pattern takes what its type holds, the
next clause the rest): that is the program's control flow, not a check. A
converting ascription (`(x : Int)`, `[1,2] : Vect n Int`), a refinement's
condition, a type describing values by their shape (`Pairs a = [] | a :: a ::
Pairs a`) and a field read from `(r : Record)`, any record, are decided
before the run; one the check cannot decide (it depends on input) is a static
error unless marked `Dynamic`.

## Static boundaries and limits

Static checking follows literal `import` and `load` dependencies and infers their
values, each file checked in a scope of its own. Nothing opens a record but
the `[..]` pattern (which `r.(e)` is), which opens statically known records
or lists of records; a `Dynamic` one is computed for its names (above). A file
loading itself is typed as recursion is, its own load giving the value the file
turns out to have; computed loads need an explicit `Dynamic` boundary. The checker never runs a file or performs an action to discover types.

Overloaded arithmetic retains constraints in inferred functions: `f x = x + 1`
can be called with compatible numeric inputs, and `f "bad"` is rejected. List
literals retain positional types; homogeneous operations check every possible
element type. Length-preserving operations keep their input's length: `map`,
`enumerate`, `xs * f` iteration, elementwise arithmetic (`-xs`, `xs + ys`,
`xs * 2`), and the standard library's `reverse`, `sort`, `sortBy`, `sortOn`,
`zipWithIndex`, and `forceList`. `pairs record` has one pair per field, each
a `String` key and its field's value. Taking a list with known items apart
keeps their types: `head ["a", 1]` is a `String`, `tail` the rest of the items,
and so is a `x :: rest` pattern and a function of one clause taking its list
apart, as `head (x :: _) = x` does. A typed part takes its item converted, as
an argument is (`g ((x : Float) :: _) = x` gives `g [1,2]` a `Float`), and a
typed head keeps its own type beside the rest's: `(s : String) :: (n : Int) ::
_` takes a list of either, the items checked in order where they are known.
So do the parameters of a function of one clause given a list (or record)
whose items differ in type: `f p = "k" ++ head p` takes `["a", 1]` and rejects
`[1, "a"]`, its body typed for its arguments from that one on, a later one
too (`g p q = p ++ head q` takes `"!" ["a", 1]`), also through a partial
application kept as a value, or a function passed as one (`iterate step
[frontier = [0], d = 1]` types each `step` call for its state). An empty list
is an item of its own type (`[[], "a"]` is mixed, whatever its element would
be), and a record's field of unknown parts is known by its kind (`[frontier =
unique starts, distances = m]` is mixed: a `List a` is no `HashMap`).

A list known empty, anywhere, has nothing to take apart: `head []`, or `head
xs` after `xs = []`, is an error, as at runtime. A condition whose value is
known takes its branch, and a `&&` or `||` whose left side is known its side,
as the run does: the other, which never runs, is typed only where it can be,
for what it tells (`x ? return [] : Err "no"` is a `Result`), and left out
where it cannot (`False && head []`, `null xs ? 0 : head xs`, `length (head
p) == 0 || head (head p) > 1` all pass). Such a trial is typed as anywhere,
its known values evaluated and its calls typed for their arguments, within the
bound of steps a typed call has (below), past which it is an error there. A recursive
call there is its function's own type, not typed again: the run never makes it
(`f (p ++ p) (n - 1)` past `n == 0` would never end). Joining known lists
costs a step for each item, so evaluating a list that doubles stops at the
evaluation's bound. A condition over
a function's parameters is known only in a call typed for its arguments; its
own definition types both branches. A function of several clauses is typed so as
the run dispatches it: each clause that may take the arguments, up to one
that certainly does (`f [] = ""; f (x :: _) = "k" ++ x` takes `["a", 1]`),
the call any of their results. A list of unknown length that a clause may
take apart keeps its length open for the others (`g s = snd (myFoldl visit
[0, []] s)` takes `s` of any length through `myFoldl f z [] = z`). Its
clauses share what they ask of a parameter every one writes as a plain name
(`foldl f acc [] = acc`'s `f` is the other clause's), and those differing
only in list lengths share their parameters but for those lengths. So a call
that cannot be decided yet checks a function argument, and those after it,
against the function's whole type, its lists' lengths left open: `ra f seed
xs = foldl (v, _ -> f v) seed xs` rejects `ra g [1,2] [0,1,2]` where `g [a,b]
= [b, a ++ "x"]`, as the run would. A parameter passed on where a list is
asked has that list's items in its function's type and stays itself (`zip
xs ys = zipWith pair xs ys` gives pairs of `xs`'s and `ys`'s items, and
`forceList xs` is `xs`, of its own length). A call that certainly takes a clause the
types reject fails, as the run does, whatever catch-all clause follows
(`zw _ _ _ = []` after `zw f (x :: xs) (y :: ys) = f x y :: ...`), and the
results of clauses giving lists of other lengths keep their items' shapes (a
list of pairs stays one). A typed
part takes its argument converted and
checks a known value as a call does (`g [(a : UInt8), (b : String)] = a`
rejects `g [300, "x"]`). Where the typed body fails, the call does: in a
clause that certainly takes the arguments, or in every one that may (one
the run may pass over, by its guard or a value it decides, is left out where
it fails), so `f p | length p > 5 = "long"; f p = head p ++ "!"` rejects
`f [1, "a"]`. Past a bound of 20000 steps, the call is typed by the
function's own type instead, as a call given items of one type is: so `count`
over hundreds of mixed rows checks as it did, and a function whose own type
cannot take the items (`head p ++ "!"` over `["a", 1]`) is rejected; giving
them one type (`(xs : List Dynamic)`) leaves them to the run. A recursive call given the types its call is being typed for is the
type that typing finds; given others, it is typed for them in turn, each of
its arguments' items costing a step. What is known of an argument's value
(a scalar, a list's items, a record's fields, a function, which is applied)
goes with its type and decides the body's conditionals, as the run's would
(`f r = r.on ? "k" ++ r.name : "off"` takes `[on = False, name = 1]`, and `f
g p = g 1 > 0 ? "k" ++ head p : "none"` takes `(x -> x - 5) [1, "a"]`):
calls are told apart by such values where one decided a conditional. A
variable bound to a known function is that function (`mkv = mk`).
So a recursion taking its list apart is typed exactly (`g (x :: rest) = x ++
g rest` rejects `["a", 1]`, whose `1` it would append), one counting a known
`n` down follows it (`f (step p) (n - 1)`, swapping a pair, takes `["a", 1]`
for an even `n` and rejects it for an odd one; `f (p ++ p) (n - 1)` given 12
doubles twelve times), and one whose arguments grow with no known end
reaches the bound, taking the function's own type. A length a typed call cannot
find is unknown, as it is anywhere else: a checked run rejects it. Your own
functions carry lengths through too, including nested ones: a result that is an
argument, a list literal of such results, or an argument passed through those
operations (`twice xs = xs * x -> x * 2`, `h a b = [map f a, map f b]`). A
fold, cons, append, or filter makes the length unknown. So
`g [a,b] = ...; g (sort [2,1])` checks, `g (map f [1,2,3])` is a length
error, and `[1,2] + [3,4,5]` is rejected before running. Lengths follow a
function only where it is called directly by name; a function value passed
through a variable, ternary, list, or argument (`pick b = b ? sort : tail`)
gives an unknown length. A list of unknown length (`tail`, `filter`) still
needs a `Dynamic` boundary to meet a fixed-length pattern. An empty-list pattern
`[]` is the exception: lists of unknown length may reach it (recursion over
`tail` needs that), but a list known to be non-empty is a static error. An
empty-list clause and a cons clause are separate overload choices, so
`f [] = "e"; f (x::xs) = x` gives `f [5]` the cons clause's type.

When several clauses could apply, the result must fit each of them, unless one
definitely matches: then, as at runtime, clauses that come after it cannot run.
Clauses are tried in the order [clause ranking](semantics.md#clause-ranking)
gives. The checker computes the same order from argument types and, where the
value is known, from the value: `(3 : UInt)`
converts losslessly to `Int`, `300` does not fit `Int8`, and `2.5` is not an
integer. Where only an unknown value decides, it keeps both possibilities. A clause definitely matches when every argument fits
its pattern for certain: a variable or `_` (not a repeated name), a list
pattern of variables with a list of that known length, `[]` or `(x::xs)` with a
known empty or non-empty list, a literal pattern with that same literal, or a
typed pattern with its exact type (or a known value that converts losslessly). So with `f [] = [0]` before `f xs = [1,2]`,
`f []` is a one-element list, and with `f xs = [1,2]` before `f (n : Int) = [0]`,
`f 3` is too. A clause whose literal, length, or type definitely differs from
the argument is skipped. Clauses for the same kind of input must agree on their
result type, but may return lists of different lengths: with
`f (n : Int) = [1,2]` and `f 0 = [0]`, `f 0` is a one-element list and `f 3` a
two-element one. This also works through function parameters, at any depth:
with `h x = g (f x)`, the checker decides `f x` at each call of `h`, so `h 0`
uses the literal clause (as does `h 1` for `f (x - 1)`). Every literal kind
works the same way: booleans, strings, characters, floats (compared
numerically), integer ranges (`f [1..3] = ...` with `h 2`), and constructors
the argument is visibly built with (`f None = ...` with `h None`, or
`f (Some x) = ...` with `h (Some 7)`). A function's result counts too when it
is called directly by name: with `mk x = None`, `f (mk 1)` uses the `None`
clause, and `pass v = v` passes its argument's value on. Results that depend on
argument values are evaluated: the checker runs the called function's clauses
(ranked as at runtime) and its conditions (comparisons, `!`, `&&`, `||`,
arithmetic, numeric builtins such as `abs`, `floor`, `sqrt`, `min`, truthiness)
with what it knows about the arguments. Numbers use the runtime's own
arithmetic, so exact rationals stay exact (`1 / 2 == 0.5`), binary floats round
as at runtime (`0.1 + 0.2 == 0.3` is false), comparisons with NaN are false,
and an operation the runtime rejects (a lossy exact/float mix, exact division by
zero) gives no value. Fixed-width numbers keep their type: `Float32` rounds to
single precision, and fixed-width integer overflow gives no value. A numeric
conversion of a parameter (`h v = v : Float32`) is checked at each call, so
`h 0.25` is accepted while `h "x"` is not. The builtin `length` of a list or String is
evaluated when its size is known: from a literal, an argument at the call,
`x :: xs`, `xs ++ ys`, builtins that keep a list's length (`map`, `sort`), and
recursion over `[]` and `(x::xs)` clauses. Where a list's elements are known
too (literals, integer ranges such as `[1..n]` with `n` known, and lists built
from them), the pure builtins run on them as at runtime: `filter`, `map`,
`take`, `drop`, `zipWith` (and `zip`, which stops at the shorter list), `head`,
`tail`, `null`, `foldl`, `foldr`, `iterate`, `enumerate`, `upper`, `lower`,
`to String` and `from String` (booleans
and number literals); `to T x` for another type is `T x`. So do standard-library functions
written in APN, such as `takeWhile`, `dropWhile`, `words`, `splitOn`, `trim`,
`contains`, `all`, `any`, `find`, `sum`, `sort` and `isPrime`, including their
blocks of local definitions. Lists are lazy here too: `take 1 [0..]` and
`take 1 (repeat 0)` have one element. Recursion is followed as deep as the
runtime's own stack allows. Blocks follow the runtime's binding rules: a name a
block defines more than once is one binding, so lazy definitions and closures
see its latest value and eager ones (`<-`) the value where they stand. Integer
ranges are cut and indexed arithmetically (`length [1..1000000]`,
`drop 1000000 [0..]`), and other long lists are walked as far as the work
budget allows. The value whose computing spends a statement's budget (summing
ten million elements) is one only the run knows, of a type of its own, and the
check goes on with it as with input: what uses it must take it, so `s + 1`
checks, `head` of a list past the budget needs a test, and so does a divisor;
a type that needs the value itself is an error (above).

Effects are never performed while checking, but their results are known:
`print x` and `emit x` are `x`, `set` and `debug` give `[]`, and `assert c x` gives `x`. A
`Mutable` cell's contents are known when nothing checked in the session can
write a cell (no `set`, `load` or `repl`). Otherwise contents are followed
in the run's order: block statements, eager bindings (`<-`) and operands run in
order, a lazy binding is read when used, and a list element or call argument
that reads a cell is computed where it is first needed, so
`{ c = Mutable 1; a = c + 0; set c 5; a + 0 }` is 5 and
`{ c = Mutable 1; xs = [c + 0]; set c 7; head xs }` is 7. A cell defined at the
top level is followed through the top-level statements that can write it,
which the checker runs in program order before checking each one: after
`counter = Mutable 0; set counter 4`, `counter + 0` is 4. Within a statement
that writes top-level cells, each part has the value that run gave it, so with
`bump x = { set counter (counter + 1); counter + 0 }`, `counter + 0 + bump 0`
is 1 and `bump 0 + (counter + 0)` is 2; printing forces every element, in order.
A top-level value that uses a top-level cell is followed where the program
uses it: `snap = counter + 0` is computed at its first use and kept, and an
action such as `init = set counter 5` runs at each use, so after
`set counter 4; print snap; set counter 9`, `snap` is 4. A read stays unknown
when evaluation skips code or an uncertain branch, or when accesses could happen
in another order. A statement whose run is uncertain (a write under a condition
the checker cannot decide, code it cannot follow) leaves only the top-level
cells and values it can reach unknown: those its names, and the definitions
they name, refer to, including what its lazily computed values are computed
from and what a file it loads (by a literal path) names. A name
opened by `[..]` reaches the field it was opened from; one opened from a
record of unknown fields reaches everything. A function held by a pattern
binding (`h <- (x -> ...)`) runs its body where it is called. Lazily computed list elements run where the program forces
them, as at runtime: `map`'s elements when used, `filter`'s predicate as its
cells are reached, printing and `==` cell by cell, so after
`print (map (x -> set counter x) [1,2])`, `counter` is 2, and a top-level
action such as `xs = map f ys` builds its list afresh at each use. A value a statement leaves unforced matters only if it is
kept, in a top-level cell or a kept top-level value; a later statement that can
reach it runs statically too, so it is forced, once, where the program forces
it: after `set box [set counter 3]; print box`, `counter` is 3. When the interpreter checks a
program right before running it (the CLI and the REPL), `readFile`, `getArgs`
(and so `readInput`) and `readStdin` see the program's actual input, and the run
reads the same text the checker saw (`readStdin` gives what is left of it each
time, in the order the run reads it). Stdin is read ahead only when it is not a
terminal (a pipe or a redirected file), so interactive programs are unaffected;
at a terminal it stays unknown. Lint and editor checks never read input. What
the check cannot read (input it does not see, the clock, entropy) is a value of
its type all the same, whose uses are checked: `t <- currentTime` makes `t` an
`Int`, so `t ++ "ms"` and `f t` for `f (s : String)` are static errors, and
`length line` for `line <- readStdin` is an `Int`. A function
argument may be a lambda, an operator section, a named function, or a partial
application, also when passed through a parameter: `filter (> 1) [1,2]` and
`hh (> 1)` with `hh p = filter p [1,2]` both have one element. A recursive call
does not fix the length of a parameter whose pattern leaves it open, so
`go xs = null xs ? [] : go []` accepts lists of any length. So with
`safe n = n > 0 ? Some n : None`, `f (safe 4)` uses the `Some` clause and
`f (safe -3)` the `None` one. Inside another function (`h v = g (f (safe v))`)
the decision waits for `h`'s calls, where `v` is known. Where a value stays
unknown, every possible result counts. Evaluation is bounded in work, so very
long computations fall back to that. Calls through a variable that holds a function are not
evaluated. A step function used with `repeatApply` may feed its own
results back through arithmetic (`g [a,b] = forceList [b, a + b]`).
Record-template patterns convert positional lists at runtime and
are checked against their named field types. Inferred parameters do not silently
convert arguments; actual constructors and converting patterns provide conversions.

The result of `from String`, syntax inspection
with `toAST` and `eval`, debugger `step`, and native FFI/resource interfaces carries Dynamic
where its shape cannot be known statically. The metacircular evaluator declares
its runtime parser/evaluator execution as Dynamic. HTML, browser configuration,
and p5 payloads declare Dynamic fields for host-interpreted data and callbacks.
These explicit library boundaries are checked again when projected into concrete
types. They do not make arbitrary user code silently unchecked.

Successful checking does not prove termination, exhaustive matching, index bounds,
or freedom from all runtime errors. Heterogeneous lists remain legal, but using
an unknown element in a constrained operation may require additional information.
Running out of the budget is never a silent Dynamic fallback: the value whose
computing spent it is of a type of its own, which what uses it must take (above),
and a check that tries something (a clause, an overload, code a known condition
passes over) and reads a type error as its not fitting reads running out as
none. The budget is per top-level statement, so a long program or module is not
limited by its length. Depth exhaustion is a diagnostic.
Operators over values not known yet (`g x = x + 1 + 1 ...`, `x` a parameter)
wait on one another, each on the one before it, at most 96 deep: a longer chain
is that error too, and a type pattern (`g (x : Int) = ...`) decides them. An
expression nested more than 256 deep (a chain of that many operators, whatever
their operands), or deeper than the checker's stack holds, is past the depth
limit. Gradual editor diagnostics remain available separately.

## Recursion and self-application

The checker infers recursive structural types, so self-application does not
require a `Dynamic` annotation or explicit wrapping:

```apn
self f = f f
self (ignored -> 123)              # 123
# self 123                        # static type error: expected a function

factorial = (self -> n -> self self n) (self -> n -> n == 0 ? 1 : n * self self (n - 1))
factorial 5                       # 120
```

For `self`, its argument type satisfies `r = r -> a`. The checker represents
that equation as a finite graph. Unification compares recursive graphs without
unfolding forever, and polymorphic instantiation preserves their cycles and
shared variables. Recursive diagnostics use `mu rec0. ...` to bind a recursive
reference. This is inferred metadata, not new APN declaration syntax.

Ordinary recursion, `x = x`, and self-application such as
`(x -> x x) (x -> x x)` can be checked without executing them. Acceptance does
not guarantee termination. Recursive lazy values such as `xs = 1 :: xs` keep
their existing runtime behavior.

The factorial example passes strict checking with no dynamic boundary.
Runtime recursion is unrestricted, including deliberately divergent programs.

This is **not a proof-safe implementation of Calculus of Constructions**. APN still permits nontermination, effects, dynamic
environments, and effectful type computations at runtime. There are no universe
levels, totality proofs, arbitrary theorem solving, or general definitional
equality. The `typeOf` printer remains diagnostic inference, separate from the
checker and its stricter acceptance rules.

## Editor diagnostics

The LSP accepts `initializationOptions.typeChecking = True`. In Neovim's LSP
configuration this is `init_options = { typeChecking = True }`. It is disabled
by default to preserve existing sessions. No editor configuration is modified
by installing these language changes. Type diagnostics use the same inference
engine in gradual mode; ordinary execution and `--check` additionally reject remaining
implicit dynamic boundaries. Explicit `Dynamic` boundaries are accepted and
retain runtime validation.
