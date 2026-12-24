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
incompatible calls, and what the check cannot decide are errors before any
expression in that submission runs. In the REPL a submission that fails, in the
check or in the run, installs no bindings; I/O already performed and cells
already written are not undone.

`--lint --types` and optional editor diagnostics run the same check, imports
included, and report every issue it finds rather than stopping at the first. A
file linted alone may be a module of a program further up, so its imports
search every parent folder; a standard library file is checked as its import is.

No type declaration is required. [What the check reports](#what-the-check-reports)
says how it reads code.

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

A type of numbers is one more refinement ([`UInt8`](intrinsics.md) is the `UInt`s
up to 255), so a number whose type does not fit it whole is shown to:

- a whole number: what `round`, `floor`, `ceiling` and `truncate` give (an
  `Integer`, `2` or `2.0`), `x` after `isInteger x` or `isType Int x`, `n / 2`
  after `n % 2 == 0`, a whole number to a power that is not negative (`n ^ 2`,
  `2 ^ n` for `(n : UInt)` or after `n >= 0`); `f : Int -> Int` with `f n = n / 2`
  or `f n = 2 ^ n` is an error, for `1/2` is no `Int` (`quotient n 2` is);
- one in range: `x >= 0 ? x : 0`, `abs x`, `x ^ 2` or `length xs` as a `UInt`,
  `min 255 (max 0 n)` or `n % 256` of a `UInt` as a `UInt8`.

A parameter with a type written may be any value of it, so this is checked where
the function is written; one with none is what its uses need, shown at each
call: `half x = x / 2 : Int` takes 4, and an `Int` shown even.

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
`String | Bool`), the alternatives of `~` and a function's clauses. Such a
value is used where every choice fits (`(c ? 1 : 2.5) + 1`, `func x == "yes"`,
`print`), or narrowed by a pattern: `~`, or clauses for each type, which
each choice reaches as the run dispatches it. So `func x ++ "!"` is an
error, since a `Bool` cannot be appended, and so is a block statement that is
an action on one branch only. Where the checker knows which is taken (a known
condition, argument or scrutinee), the value has that one's type:
`func True ++ "!"` checks. A choice of functions is applied as each would be. A
choice of one monad's values is that monad, and `>>=` binds it. As in Haskell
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

A parameter is known from what the code does with it. Reading a field makes it
a record with that field whose other fields stay open. Arithmetic between a
`Float` and an `Int` the checker knows fits binary64 exactly (the literal in
`dt / 8`) is a `Float`, as in the run; with an unknown `Int` it is the general
`Number` ([lossless promotion](semantics.md#inspection-and-numbers)). Matching a
constructor pattern against a `Dynamic` value (`(Got (Ok q))` for a `Got
Dynamic` field) is checked when it runs, as everything `Dynamic` is.

Input patterns and result constructors can make a function's inferred type
explicit in its definition:

```apn
twice (x : Int) = { x + x } : Int
# Equivalent lambda: twice = (x : Int) -> (x + x : Int)
print (typeOf twice)                   # Int -> Int
```

The displayed `Int -> Int` describes the function's type; writing that arrow in
an expression creates a lambda. See [typed definitions and function contracts](pattern-functions.md#typing-a-function-through-its-definition).

## Explicit runtime boundaries

`(expression : Dynamic)` explicitly opts that expression out of static checking.
Parsing still applies; unknown names and invalid operations inside it fail if
execution reaches them. Its result has static type `Dynamic`, and the check does
not compute it: what uses it is checked at its first use (below), and a type it
meets is its type from then on (`(d : Int)`, or a function's declared result).
Only `[..]` computes it, for the names it opens, as scope is known before the
run (`[..] <- (load "parser" : Dynamic)`). The rest of the file is checked as
usual.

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
checks it the same way. A pattern such as `Some x` checks the constructor alone,
not its payload.

```apn
square x = x == 0 ? 0 : x * x
square (2 : Dynamic)                  # 4: checked to be a number at the call
func = (123 : Dynamic) + 321          # a Number | List Number
# func ++ "!"                         # static error: a Number is no list
total = ((123 : Dynamic) : Int) + 321 # an Int
```

A `(x : Dynamic)` parameter changes how `x` is checked, but does not hide unrelated
errors in the function body. An ascription of a `Dynamic` value converts as any
ascription does, and marking a value `Dynamic` changes nothing about how it is
evaluated. A cell written inside `Dynamic` code still keeps
[its type](semantics.md#mutable-references).

See [the runnable boundary example](../examples/types/dynamic-boundaries.apn).

## Values as type arguments

`Vect n elementType` describes a list of exactly `n` elements. `n` is an
ordinary nonnegative exact integer value. Ascription checks the length and
converts each element, losslessly, when it is read.

```apn
Ints n = Vect n Int
xs = [10,20,30] : Ints 3
print (typeOf xs)                 # Ints 3, which is Vect 3 Int
xs 0 = 40                        # still Int, still length 3

copy n (values : Ints n) = values
copy 3 [10,20,30]
# copy 3 [10,20]                 # static error: expected 3, got 2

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

Later parameters' types can name earlier parameters. A list given where a length
is required (a list pattern `[a,b,c]`, `Vect 3`) has the length evaluating it
finds (see below): `g (tail [0,1,2])` checks for `g [a,b]`.

Checking a length reads the list's cells through the expected size plus one, so
it rejects an endless list at once, and evaluates no element. `isType (Vect n t)
value` checks length and membership; an index update keeps the vector's type and
converts the new element.

A type function can take values as well as types: after `Choice flag = flag ? Int
: String`, `(123 : Choice True)` and `("hello" : Choice False)`.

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
# (5 : SelectedType (isEven 3))        # static error: String is required
# ([1,2,3] : Vect (sizeFor 2) Int)     # static error: expected 4, got 3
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
- An expression a type needs that fails (`(xs : Vect (1/0) Int)`) is the error
  it is anywhere else.

```apn
# ("few" : SelectedType (n > 3))       # static error: n > 3 wants an Int
labelled n = ("few" : Dynamic) : SelectedType (n > 3)
labelled 2 ++ "!"                      # "few!"
# labelled 5                           # runtime error: Int expects a number
```

## Indexed families

A variant's constructor may say which type it makes, after `->`: its family's
arguments can then be values, computed from its fields (as Idris writes
`Nil : Vect Z a` and `(::) : a -> Vect k a -> Vect (S k) a`). `VNil` and
`VCons` below are new constructors, so `Vec` is a type of its own; a family
naming the list's own `Nil` and `Cons` is one of lists, as `Vect` is (below).

```apn
Vec n a = VNil -> Vec Z a | VCons a (Vec k a) -> Vec (S k) a
xs = VCons 1 (VCons 2 VNil)
typeOf xs                         # Vec 2 Int
typeOf VNil                        # Vec 0 a
(xs : Vec 2 Int)                  # checks; (xs : Vec 3 Int) is a static error

append VNil ys = ys
append (VCons x rest) ys = VCons x (append rest ys)
typeOf (append xs xs)             # Vec 4 Int

len (_ : Vec n _) = n             # binds the index: len xs is 2
first (VCons x _) = x              # first VNil is a static error
```

A family's parameters may also be written as a lambda, as `f = x -> e` is
`f x = e`: `Vec = n, a -> (VNil -> Vec Z a | VCons a (Vec k a) -> Vec (S k) a)`
(or `n -> a -> (...)`) declares the same `Vec`; the constructors stand in the
parentheses, on one line or each on its own line after a `|`.

A constructor without `->` makes the family with its arguments open, as for
any variant. A value's indices are the constructor's result type with the
names its fields give: `k` from the tail's own indices, `a` from the
element; they are computed when asked for (`typeOf`, a typed pattern, a
conversion). A name nothing gives is any type (`VNil`'s `a`). Ascribing a value
to the family checks the indices. A clause may state its result's indices:

```apn
app (VNil : Vec n a) (ys : Vec m a) = ys : Vec (n + m) a
app (VCons x r : Vec n a) (ys : Vec m a) = VCons x (app r ys) : Vec (n + m) a
```

The checker proves such claims by induction, as Idris does. Indices are sums
over naturals (`Z`, `S k`, literals, `+`, `*` by a literal). A constructor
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
values available in the body. The prelude declares `Vect` as the family of lists
counting their elements:

```apn
Vect n a = Nil -> Vect Z a | Cons a (Vect k a) -> Vect (S k) a
```

A family of lists, one whose alternatives are the list's own constructors
(`Nil` and `Cons`, or `[]` and `a :: Vect k a`, by what the names are bound
to), is sugar for a type function's clauses: each alternative is the clause
its result names, so this is

```apn
Vect Z a = Nil
Vect (S k) a = Cons a (Vect k a)
```

and an index is a pattern (`Z` or `0`, `S k` or `k + 1`, a name).

`Vect 3 Int` is the type of three `Int`s, and its values are ordinary lists:
`Vect` is the prelude's `List a = Nil | Cons a (List a)` (see
[type descriptions](semantics.md#type-descriptions)) with each alternative saying its index.
Nothing about `Vect` is built in: its length, `n`, is read off its clauses by
induction (the base clause gives `d` elements, each step `c` more, so the
length is `c * n + d`), and the runtime and the checker follow any type
function of lists by that length, even where it is unknown
(`Vect (n + m) a`). With `Pairs Z a = []` and
`Pairs (S k) a = a :: a :: Pairs k a` it is `2 * n`: `Pairs 2 Int` is four
`Int`s, `(xs : Pairs n a)` given `[1,2,3,4]` binds `n` to 2, an odd-length list
is a static error where it is known, and `(0 :: 0 :: xs : Pairs (n + 1) Int)`
checks. Functions of the same length are the same type (one counting `n` is
`Vect`). A function of lists of another shape (elements of other types, a
length no `c * n + d` gives) is run backwards in a pattern instead: each
clause's result is matched as a pattern, the elements' types binding its type
variables and its parameters (`Z`, `S k`) built back; a value that no clause
describes does not match, and the checker leaves its parameters to the run.
`(xs : Vect n Int)` constrains the element type, and `(xs : Vect 3 a)` the
length.

The checker refines `n` to zero in the empty branch. In the cons branch the
tail has length `n - 1`, and so does an `x::xs` alternative of `~` on the
vector (`xs ~ [[] -> 0, x::rest -> 1 + count rest]`): an alternative meets
the scrutinee as a clause meets its parameter. A parameter whose typed pattern
binds its length takes a list of any length, so a recursive call may pass a
shorter one. A claim around `~` (or a ternary) is checked in each alternative under
that alternative's own facts, as a clause's is: `[]` makes the length zero,
`x :: rest` gives `rest` one less, and a name takes the scrutinee as it is.
Every alternative meeting the claim gives the whole that length; one that
differs by a constant is a static error:

```apn
append (xs : Vect n a) (ys : Vect m a) = {
    xs ~ [
        [] -> ys
        x :: rest -> x :: append rest ys
    ]
} : Vect (n + m) a
```

Returning `(ys : Vect (n + m + 1) a)` in the empty branch is a static error.
Written with lambdas, `append = (xs : Vect n a) -> (ys : Vect m a) -> (... : Vect
(n + m) a)`, it is checked the same way.

Finding an unknown length `n` of a list reads all its cells, so for an endless
one it never finishes (it can be interrupted). `a` is every item's type (`Int |
String` for `[1, "a"]`). An empty list says nothing of it: a later argument
naming `a` decides it, and if every one is empty it stays `a`.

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
Comparing infinite lists may not terminate.

## What the check reports

The check runs the program's pure code first. A failure it reaches there, with
nothing it does not know involved, happens whenever the program runs, so it is
an error before it does, whatever the failure is: `1 / 0`, `[1,2] 5`, a match
nothing fits, a call of a clause that only fails (`head []`). The run keeps only
what is its own: a `fail` or `throw` elsewhere, what the host answers (a file that
is not there) and what never ends.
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
  for `(m : Option Int)`), and a condition goes each way. Each way of each
  choice is checked, however many a function has. Of their combinations, those
  that make values used together of types not yet seen together are looked for:
  with `x = p ? (1 : UInt8) : 1` and `y = q ? (2 : UInt16) : 2`, `x + y` is an
  error, for `p` and `q` both true. (That search is bounded, so a mistake that
  takes several conditions of a very large function may wait for the call);
- a value of a union is each of its members in turn, where what it meets takes
  only some: `f : (Int | Bool) -> Int` with `f x = x` is an error, for the
  `Bool`. What handles that member first leaves the others: a clause before
  (`f (b : Bool) = 0`), a match, `isType Bool x ? 0 : x`, `typeOf x == Bool`;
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

## Files, input and limits

The check follows literal `import` and `load` dependencies, each file checked in
a scope of its own. A file loading itself is typed as recursion is. A load whose
path is computed needs `Dynamic`.

Actions are never performed while checking, but what they yield has its type,
and a `Mutable` cell's contents are followed in the run's order: after `counter =
Mutable 0; set counter 4`, `counter + 0` is 4, and `{ c = Mutable 1; a = c + 0;
set c 5; a + 0 }` is 5, a lazy binding being read when used. A write of another
type than [the cell's](semantics.md#mutable-references) is an error.

When the interpreter checks a program right before running it (the CLI and the
REPL), `readFile`, `getArgs` (and so `readInput`) and `readStdin` see the
program's actual input, and the run reads the same text the checker saw
(`readStdin` gives what is left of it each time, in the order the run reads it).
Stdin is read ahead only when it is not a terminal (a pipe or a redirected file);
at a terminal it stays unknown. Lint and editor checks never read input. What
the check cannot read (input it does not see, the clock, entropy) is a value of
its type all the same, whose uses are checked: `t <- currentTime` makes `t` an
`Int`, so `t ++ "ms"` and `f t` for `f (s : String)` are static errors.

Successful checking does not prove termination, exhaustive matching, index
bounds, or freedom from all runtime errors. A value whose computing spends the
statement's budget (summing ten million elements) is one only the run knows: what
uses it must take it, so `s + 1` checks, `head` of a list past the budget needs a
test, and so does a divisor. The budget is per top-level statement, so a long
program is not limited by its length. An expression nested deeper than the
checker's stack holds (a chain of thousands of operators) is an error.

## Recursion and self-application

Self-application needs no `Dynamic` and no explicit wrapping:

```apn
self f = f f
self (ignored -> 123)              # 123
# self 123                        # static error: 123 is no function

factorial = (self -> n -> self self n) (self -> n -> n == 0 ? 1 : n * self self (n - 1))
factorial 5                       # 120
```

Recursion is unrestricted, including programs that never finish (`x = x`,
`(x -> x x) (x -> x x)`): the check accepts them without running them to the end,
and accepting a program does not say that it finishes.

This is **not a proof-safe implementation of Calculus of Constructions**. APN
permits nontermination and effects, and there are no universe levels, totality
proofs, arbitrary theorem solving, or general definitional equality. `typeOf`'s
descriptions of functions are read from their code, separately from the check.
