# Zero is initialization

Types are not their zero values. `Int` prints `Int`, and `Int + 1` and
`Int == 0` are errors. A value is given a type by ascription, as everywhere:
a list or record of supplied fields ascribed a record template is initialized
(`x : T` alone, a [declaration](semantics.md#declarations-and-ascription), is
the same for one name):

```apn
Vector3 = [x : Float, y : Float, z : Float]
vec = [] : Vector3      # [x = 0.0, y = 0.0, z = 0.0]
vec.x = 1              # [x = 1.0, y = 0.0, z = 0.0]
([1,2,3] : Vector3)    # [x = 1.0, y = 2.0, z = 3.0]
# ([1,2] : Vector3)    # error: positional fields must be complete
([z = 3] : Vector3)    # [x = 0.0, y = 0.0, z = 3.0]
Vector3                # Vector3; (Vector3 : Type) is [x : Float, y : Float, z : Float]
typeOf vec             # Vector3
```

Applying a template to fields is field assignment, as for any record
([records](semantics.md#records)): `Vector3 [z = 3]` is the template with
that slot set, `[x : Float, y : Float, z = 3.0]`.

Supplied fields convert to their slots' types. Omitted type slots initialize to
the defaults below; omitted concrete values retain their defaults. Nested
record/list slots initialize recursively. Extra named fields are appended;
nonempty positional lists must supply exactly one value per field. Only `[]`
initializes every field from its default. Default fields remain lazy.

Assignments rebind a scoped copy and keep each slot's type, so `vec.x = 1`
converts to `1.0`. The template itself is unchanged.

Assigning a value to a type slot makes it that type's default
([slot assignment](templates-and-types.md#slot-assignment)). Untouched slots
remain type descriptors; the shared template is unchanged:

```apn
vec = Vector3
vec.x = 1              # [x = 1.0, y : Float, z : Float]
([] : vec)             # [x = 1.0, y = 0.0, z = 0.0]
```

A constructed Float field keeps its type: assigning `Int` to it fails with
`cannot use Type where Float is required`.

## Default values for omitted slots

| Type | Default |
| --- | --- |
| `Int` | `0` |
| `Float` | `0.0` |
| `UInt`, fixed-width integers | `0`, of that type |
| `Float32`, `Float64` | `0.0`, of that type |
| `Fraction`, `Complex`, `ComplexExact` | `0` |
| `Number`, `Real`, `Integer`, `Exact` | Exact integer `0` |
| `Inexact` | Inexact `0.0` |
| `Bool` | `False` |
| `String` | `""` |
| `Char` | `'\0'` (the NUL code point) |
| `List` | `[]` |
| `Record` | Empty record, `[]` |
| `HashMap` | Empty map, `[]` |
| `Pointer` | `Pointer 0x0` (null; dereferencing still errors) |

A list type has no defaults for missing items: `([1] : [Int])` is a list of one
`Int`, and `([1,2,3] : [Int])` and `([] : [Int])` are length errors.

## Constructors and type inspection

```apn
(123 : Int)            # 123, typed Int
typeOf (123 : Int)      # Int
typeOf Int              # Type
isType Int Int         # False
isType Type Int        # True
Int == Float           # False
(Vector3 : Type)       # [x : Float, y : Float, z : Float]
3 * (0 : Int)          # 0
```

Passing `Int` to an `(x : Int)` pattern fails: a type is not an integer.

## Variant defaults

Inside an omitted record slot, a family defaults to its first declared nullary
constructor if it has one. Otherwise it uses its first constructor, recursively
initializing the payload fields:

```apn
Option a = Some a | None
([] : [choice : Option Int])    # [choice = None]
User = | MkUser Int String
([] : [user : User])            # [user = MkUser 0 ""]
User                       # User, the type descriptor
```

Fields are lazy, so a recursive family whose first constructor holds itself
(`T = | Mk T`) has an endless default. Supplied fields bypass default
initialization.

A function's type stays the type until a value replaces it, and a `Mutable` slot
needs an explicit value: initialization neither invents functions nor allocates
cells.

## Lossless construction

Ascription applies the same checks to bare and annotated numbers:

```apn
(.2 : Int)                   # error: lossy conversion
((.2 : Float) : Int)         # error: lossy conversion
(floor .2 : Int)             # 0
(truncate -1.7 : Int)        # -1
(inexact 9007199254740993 : Float) # 9007199254740992.0
```

Overflow and imaginary-part loss are errors too. Numeric patterns are lossless,
so `(x : Int)` does not match `.2`.

Choose `floor`, `ceiling`, `round`, `truncate`, or `inexact` explicitly when the
value needs rounding first. Float32 arithmetic rounds its results to binary32.

Numeric assignment uses the same type as `typeOf`, including for literals:
`v = [x = 1]; v.x = 1.0` keeps Int 1, while `v.x = 1.5` fails.
