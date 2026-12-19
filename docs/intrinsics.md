# Intrinsics, defined in APN

**Intrinsics don't get special treatment.** A built-in type or function behaves
exactly as the APN definition below would: the same values, the same patterns,
the same laziness, the same errors. The interpreter only stores and computes it
faster (a bigint for a natural, IEEE 754 hardware for a float, a loop for a
fold). Where the two disagree, the definition is right and the interpreter is
wrong. `List` and `Vect` are defined this way in
the prelude already; for the others the definitions here are the model, written
as a program would write them. A built-in type's name is a name like any other:
a program that defines `Int` shadows the built-in one, as it can shadow `map`,
and from then on `Int` in its patterns, ascriptions and `typeOf` is its own.
Where the prelude writes a native's definition (`f $ x = f x`; `MODELED` in
`rust/src/engine.rs`), that definition is the native's code as well: `==` and
`Lambda` read it (`($) == (f, x -> f x)` is `True`).

Each definition uses only the language's own forms: a constructor is a
definition whose body is `_`, a union of types is `(A | B)`, a family of types
is a definition with parameters, and an operator is a prelude function. Where
the language cannot yet say something, this page says so: those gaps are what
the language still lacks, not exceptions the built-ins enjoy. The types come
first, then [the functions](#functions) (`NATIVES` in `rust/src/engine.rs` lists every native).
The few primitives these are written in are [the core](core.md).

## Bool

```apn
Bool = True | False
# A Bool given a record with a value per constructor is its own, as any
# constructed value is: True [True = a, False = b] is a. So c ? a : b is
# truthy c [True = a, False = b], and not swaps the two.
not x = truthy x [True = False, False = True]
```

`True` and `False` are spelled as keywords; they are these two constructors. A
condition's truth is `truthy x`, a function (`False`, zero, empty and null
values are `False`, anything else `True`), not a conversion: `5 : Bool` is an
error, as only a `Bool` is one.

## Natural numbers: `UInt`

```apn
UInt = Zero | Succ UInt              # Succ (Succ Zero) is 2
add Zero m = m
add (Succ n) m = Succ (add n m)
```

A `UInt` is stored as a bigint, and `Zero` and `Succ` are its constructors
(`Zero : UInt = 0` and `Succ = intrinsics.successor` in the prelude):
`f (Succ k) = k` takes `5` apart as `Succ 4`, `Succ (Succ Zero)` prints `2`, and a pattern
takes a number as `(n : UInt)` converts it. A natural is
a list of units, `List []`, its length the only thing it keeps: the two have
the same shape (`Zero` is `Nil`, `Succ n` is `Cons [] n`).

## Functions: `S`, `K` and `Lambda`

```
K x y = x
S f g x = f x (g x)
```

`S` and `K` are what every function is made of ([combinators](lambda.md)),
so they are not written in APN: a definition with parameters is a lambda,
itself made of them. They are built in, and behave exactly as these two
equations, `g x` computed when `f` uses it; every other combinator is a term
in them, in the prelude (`I = S K K`).

```apn
Function = Lambda (patterns : List _) (body : List _)   # one clause, as code
Union (members : List _) = _    # a | b is Union [a, b]: clauses, or types
Refine (t : Type) (p : Function) = _   # (n : Int) | n > 0 is Refine Int p
```

A function of several clauses is `Union` of its one-clause functions, and a
union of types (`Int | String`) `Union` of its types; the prelude's `Union`
is `intrinsics.union`, which `|` also calls, and `Refine`, a refinement of
type `t` by condition `p`, `intrinsics.refine`; the interpreter stores each as
the function or type it makes.

A function is its code, the way a number is a `UInt`: `Lambda ps b` matches a
function of one clause, `ps` its patterns (all its parameters) and `b` its
body, as [code](semantics.md#code) written in the function's scope, and
`Lambda ps [e]` builds the lambda of those patterns, written where `e` was
(`Lambda [x,y] [e]` is `x, y -> e`). The prelude's `Lambda` is
`intrinsics.lambda`, a constructor whose values the interpreter stores as
closures, as it stores a `UInt` as a bigint; only it can read a closure's code.

## Lists

```apn
Nil = []
Cons = intrinsics.cons
List a = Nil | Cons a (List a)                                  # the prelude's
Vect n a = Nil -> Vect Zero a | Cons a (Vect k a) -> Vect (Succ k) a  # the prelude's
```

`[]` and `::` only write `Nil` and `Cons` another way. `intrinsics.cons` is
a constructor, as `Cons a b = _` would be, its values `x :: xs`, and `[]` is
the value of the constructor of none: a list is that data, which the
interpreter stores as cells. `Vect n a` is a list
indexed by its length, the natural each list forgets its elements down to. It
reuses `List`'s constructors rather than declaring its own (Idris's `Vect` has
its own `Nil` and `::`): its values are the same lists, so `Vect 3 Int <=
List Int` and no conversion is needed.

## Integers and the other exact numbers

```apn
Int = Pos UInt | Neg UInt
Neg Zero = Pos Zero                  # one zero
Fraction (n : Int) (d : Int) = d == 0 ? fail "zero denominator" : lowest n d _
```

`lowest` divides by the greatest common divisor and makes the denominator
positive, so every fraction has one spelling; a `Fraction` whose denominator is
1 is never made (`6 / 3` is `2`, an `Int`). `ComplexExact` is
`ComplexExact [re : Fraction, im : Fraction]` with the same care.

The sized integers (`Int8` ... `Int128`, `UInt8` ... `UInt128`) are `Int`
restricted to a range, a [refinement type](semantics.md#refinement-types):

```apn
Int8 = (n : Int) | -128 <= n && n <= 127
UInt8 = (n : UInt) | n <= 255
```

A capitalized name defined as a type names a subtype of it
([named types](type-and-resource-rules.md#distinct-types)), so an `Int8` keeps its
name (`typeOf (1 : Int8)` is `Int8`, printed as its number) through arithmetic
with itself or a plain `Int` (`(1 : Int8) + 2` is an `Int8`), and the range is
checked where a value becomes one and on each result (`300 : UInt8` and
`(200 : UInt8) + (100 : UInt8)` are errors), never by wrapping around. Two
different names do not mix (`(1 : Int8) + (2 : Int16)` is an error).

## Inexact numbers

```apn
Float = | Binary64 [sign : Bool, exponent : Int, significand : UInt]
Complex = | Rectangular [re : Float, im : Float]
```

A `Float` is an IEEE 754 binary64 number: its arithmetic rounds each result to
the nearest representable value. The model above is correct and slow, which is
the whole reason the type is intrinsic. `Float32` is the binary32 one.

## The numeric unions

```apn
Integer = (Int | UInt | Int8 | UInt8 | Int16 | UInt16 | Int32 | UInt32 | Int64 | UInt64
    | Int128 | UInt128)
Exact = (Integer | Fraction | ComplexExact)
Inexact = (Float | Float32 | Complex)
Real = (Integer | Fraction | Float | Float32)
Number = (Real | Complex | ComplexExact)
```

These name sets of the types above and make nothing: `Int <= Real` is `True`
because every `Int` is in the union.

## Text

A `Char` is a sized integer, as `UInt8` is: a `UInt` that is a Unicode
scalar value, a code point that is no surrogate. A `String` is a list of them,
a name for `List Char` as `Int8` is for its range of `Int`.

```apn
Char = (n : UInt) | n <= 1114111 && (n < 55296 || n > 57343)
String = List Char
```

So a `Char` is its number, printed as the character (`'a'`): `'a' == 97`,
`(97 : Char)` is `'a'`, `to Int 'a'` is `97`, and `'a' + 1` is `'b'`, a `Char`
as `(1 : UInt8) + 2` is a `UInt8`. A result that is no scalar value is an error
(`(0 : Char) - 1`, `(55296 : Char)`), never a wrapped one.

So a `String` is its characters, printed as text (`"hi"`): what takes a list
takes it (`head "hi"` is `'h'`, `"hi" 1` is `'i'`, `c :: cs` and `[a,b]` take
it apart, `map`, `filter` and `length`), `"hi" == ['h','i']`, and `"" == []`.
`typeOf "hi"` is `String`, and the name stays through an item update (`s 0 =
'H'`) and any function whose result has its parameter's type, `++` and `::`
among them ([named subtypes](semantics.md#bindings-and-output)); `map`, and a
join whose items are not all Chars, give a list.
A list of Chars is a `String` where one is asked (`(['h','i'] : String)` and a
typed `(s : String)` take it), as `(x : Int8)` takes `5`. Its arithmetic is a
list's, item by item (`"ab" + 1` is `['b','c']`); `++` joins text. The run
stores a `String` as its text, or, for one made from a list not read yet (an
endless one), as that list carrying the name, and a `Char` as its character.

## Records, functions and types

- A **record** is code: a list of bindings (`[x = 1, y = x + 1]`), each field
  the value its binding gives. `Record` is the set of all of them.
  `intrinsics.record` makes one from its pairs (`intrinsics.record [["x", 1]]`
  is `[x = 1]`, a key given twice keeping its place and the later value), as
  `c ? a : b` makes its `[True = a, False = b]`.
- A **function** is what the rest of this page is made of: a definition's
  clauses, applied by substitution. Its model is the language itself, and
  `(a -> b)` is the set of functions taking an `a` to a `b`.
- A **type** is a set of values. `Type` is the set of types, and itself one of
  them (`Type : Type`): consistent for programming, though not as a logic.
- A **variant** is any constructor's application; `Variant` is the set of all.

## Effects and references

```apn
IO a = | IO (World -> [a,World])
Mutable (contents : a) = _      # declared alone, as Box x = _ is
Pointer (address : UInt) = _
HashMap k v = (entries : List [k,v]) | unique (map head entries) == map head entries
```

An action is a function from the state of the world to a result and the next
state, and `>>=` threads that state through, which is why no action runs when
it is applied, only when something runs it. `World` (the state
of everything outside the program) is the interpreter's: no program has a
constructor for it, since its values exist only while a program runs.
`Mutable` and `Pointer` are each declared alone,
so the name is the type and its constructor, as `Box` is for `Box x = _`:
`Mutable Int` is the type of cells of Ints and `Mutable 0` a new cell (the
store allocating it when first used), `Pointer` an address. A map is an association list whose keys appear
once, made by converting one to its type, `([["a",1]] : HashMap String Int)`,
which keeps each key once; the run stores it to find a key at once. APN has
no abstract types: every constructor is public. A `Mutable` cell is a reference into the world's store, and `set` an
action that changes the store.

`import` is `intrinsics.import` and `load` the prelude's `load file =
intrinsics.runFile (file ++ ".apn")`, actions as `readFileFrom` is: each runs a
file in a scope of its own, yielding its value (its last statement's), `import`
once per run, after finding the module, and for a folder every entry with it,
so reading a field (`std.option`) runs nothing; `load` again each time. Only
finding files and running one in a scope of its own are the interpreter's.

## Dynamic

`Dynamic` is the set of all values. What sets it apart is when its values are
checked: as they are used, at runtime, rather than before the program runs.

# Functions

A native is a function the interpreter implements. Those with an APN definition are
given one here, or are the prelude's (`head`, `tail`, `null`, `take`, `drop`,
`filter`, `iterate`, `foldl`, `foldr`, `zipWith`, `length`, `enumerate` and the map functions, which the checker types and evaluates from it, and
`typeOf` describes; `MODELED` in `rust/src/engine.rs` lists them);
the corpus (`intrinsics.jsonl`) runs the definitions against the natives on the same
inputs, and they differ at most in an error's wording. Each clause takes only what
it is written with, so a definition's patterns say what the native accepts.

## Lists

Each is as lazy as its definition: `take 0` never looks at its list, `map`,
`filter`, `zipWith`, `iterate` and `enumerate` make an endless list's cells as
they are read, `foldr` stops where `f` does not read its second argument
(`foldr (x, acc -> x) 0 [1..]` is `1`), and `head [1, fail "x"]` is `1`. `foldl` is strict in its accumulator (`seq`, below), as Haskell's
`foldl'`; the interpreter runs it and `length` as loops, in constant stack.
`map` over a list is its list instance (see [monads](#monads)).

## Maps

A `HashMap` is an association list whose keys appear once, in the order they
were first inserted; `pairs m` is that list. `keys`, `values`, `has`, `lookup`,
`remove` and `insert` are the prelude's, defined on it.

## Truth, operators and indexing

```apn
truthy True = True
truthy False = False
truthy (n : Complex) = truthy (realPart n) || truthy (imagPart n)
truthy (n : Number) = n == n && n != 0          # NaN is False
truthy (text : String) = text != ""
truthy [] = False
truthy (_ :: _) = True
truthy (r : Record) = not (null (pairs r))
truthy (m : HashMap _ _) = not (null (pairs m))
truthy _ = True
[] ++ ys = ys
(x :: xs) ++ ys = x :: (xs ++ ys)
negate x = 0 - x
Succ (n : UInt) = n + 1
```

A named subtype's value is as true as its base's (`Money 0` is `False`), and
an action is no condition: `truthy` of one is an error. `negate` flips a
float's sign, zero's too (`negate 0.0` is `-0.0`), and each part of a complex
number's. `$`, `\`, `&&` and `||` are the prelude's (`f $ x = f x`,
`f \ g = x -> f (g x)`, `a && b = truthy a ? truthy b : False`). `++` joins strings as
their characters. Applying a value that is not a function is `get`, one
function whose clauses (the prelude's) say what each kind of value does when
applied, ranked as any function's are, a program's clauses with them:

```apn
get (r : Record) k = ([native = get] -> native r k) intrinsics  # a field, fields
get v (handlers : Record) = intrinsics.get v handlers           # v taken apart
get v k = intrinsics.get v k                                    # an index, a key
```

The first reads the native by a pattern: `intrinsics.get` is a record's field,
which that clause gives, so written so it would be the clause again.

Applying a list to an index is the last, and an item update `with`; a
negative index counts from the end:

```apn
get (x :: _) 0 = x
get (_ :: xs) (n : Int) | n > 0 = get xs (n - 1)
get xs (n : Int) | n < 0 && length xs + n >= 0 = get xs (length xs + n)
get _ (n : Int) = fail "list index out of bounds"
with (_ :: xs) 0 y = y :: xs
with (x :: xs) (n : Int) y | n > 0 = x :: with xs (n - 1) y
with xs (n : Int) y | n < 0 && length xs + n >= 0 = with xs (length xs + n) y
with _ (n : Int) _ = fail ("index " ++ to String n ++ " out of range")
```

A range (`[a..c]`, `[a,b..c]`, `[a..]`, through the prelude's `enumFrom`
functions) counts by `b - a`, or by 1 towards its end (down when the end is
below the start), and ends past `c`, or never (for a `Char`, `a + step` is the
`Char` that many code points on):

```apn
intrinsics.range a b c = {
    step = b == [] ? (c != [] && c < a ? -1 : 1) : b - a
    c == [] ? counting a step : countingTo a step c
}
counting a step = a :: counting (a + step) step
countingTo a step c = (step > 0 ? a > c : a < c) ? [] : a :: countingTo (a + step) step c
```

`assert condition x` is `condition ? x : fail "assertion failed"`, in the
prelude; a failure is where the program called it
([errors](errors.md)).

## Monads

`map`, `>>=` (`intrinsics.bind`), `<*>` (`intrinsics.ap`), `return` and `throw`
have built-in instances for lists and actions. A list's:

```apn
map f [] = []
map f (x :: xs) = f x :: map f xs
xs >>= f = foldr (x, rest -> f x ++ rest) [] xs
fs <*> xs = fs >>= f -> map f xs
```

where `return x` is `[x]` and `throw e` is `[]`. An action's, on the model
`IO a = | IO (World -> [a,World])`:

```apn
run (IO step) world = step world
map f action = IO (world -> run action world ~ [[x,next] -> [f x,next]])
action >>= f = IO (world -> run action world ~ [[x,next] -> run (f x) next])
```

where `return x` is `IO (world -> [x,world])` and `throw e` an action failing
with `e`. What APN cannot say is how `return` and `throw` know their monad: by
the context, as a Haskell class method's result type is chosen, which the
checker decides before the run and the run decides where the value is used.
Until then the value is undecided (`return 1` shows as `return 1`).

## What only the interpreter can do

The other natives do what no APN definition can yet, each for one of these
reasons:

- **Effects** act on the `World`, whose operations are the interpreter's:
  `print`, `debug`, `emit`, `exit`, `repl`, `set`, `while`, `for`, `compile`,
  `intrinsics.import`, `intrinsics.readFileFrom`, and the standard library's
  `readFile`, `readStdin`, `readLine`, `getArgs`, `sendRequest` (behind `http`'s
  `fetch`, which reads its options in APN), `bracket`, `withFile`,
  `entropy`, `currentTime`, `zoneOffset` and the C interface's `withLibrary`,
  `poke` and calls declared `IO T` (`docs/c-interop.md`). Each is an action, a
  function of the world: `print x` is `IO (world -> [[], write (to String x ++
  "\n") world])` for the world's `write`.
- **Evaluation order**: `intrinsics.seq a b` (`std/function`'s `seq`) is `b`
  once `a` is evaluated, and `fail
  message` stops with an error; a definition can use them, not make them.
- **Reading values as data**: `typeOf`, `isType`, `==`, `<` and the other
  comparisons, `|` and `&` (`intrinsics.union`, `intrinsics.intersection`),
  `intrinsics.refine`, `intrinsics.tag` (a constructor's own value, its `_`), `pairs` of a record, `to` and `from`
  with their built-in instances (`String`, `JSON`, `List Char`), `format`, and
  `parse` of a literal. Each is a function by cases over every kind of value,
  which a definition could give only by matching the model of each type:
  correct, but a case per type and per program type.
- **Code as data**: `intrinsics.syntax`, `intrinsics.written`,
  `intrinsics.binding`, `intrinsics.yields`, `intrinsics.runs`,
  `intrinsics.bound`, `intrinsics.fixity`, `intrinsics.parse`, `step` (which descends into code) and `debug` (which
  prints code) read code as it was written, which needs the parser. `intrinsics.eval` is the
  [metacircular evaluator](metacircular-evaluator.md)'s `eval`, and `~`
  (`intrinsics.match`) is a function's clauses written in place:
  `x ~ [p -> a, q -> b]` is `f x` for `f p = a` and `f q = b`.
- **Numbers**: arithmetic is the models' (`add` on `UInt` above), and `sqrt`,
  `exp`, `sin` and the other functions of `Float` are their series rounded to
  IEEE 754, correct and slow. Unicode casing (`upper`, `lower`) is a table.
