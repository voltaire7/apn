import { Interpreter, setInterruptFlag, resetInterrupt } from "../src/interp.ts";
import { parse } from "../main.ts";
import { runSource } from "../src/repl.ts";

// Exercise APN source and observable output, without dependencies or runtime
// mocks: each source is a file, a block run once.
function execute(source: string): string[] {
    const output: string[] = [];
    const log = console.log;
    console.log = (...args: unknown[]) => output.push(args.map(String).join(" "));
    try {
        new Interpreter().run(parse(source), false, true);
    } finally {
        console.log = log;
    }
    return output;
}

function example(name: string, source: string, expected: string[]) {
    Deno.test(name, () => {
        const actual = execute(source);
        if (JSON.stringify(actual) !== JSON.stringify(expected)) {
            throw new Error(`Expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
        }
    });
}

function failure(name: string, source: string, message: string) {
    Deno.test(name, () => {
        try {
            execute(source);
        } catch (error) {
            if (error instanceof Error && error.message.includes(message)) return;
            throw error;
        }
        throw new Error(`Expected error containing: ${message}`);
    });
}

// A condition in a type is a requirement: a call failing it is an error,
// where a failing guard would try the next clause.
failure("a refinement in a function type rejects a call", "func : (n : Float) | n > 0 -> Float\nfunc = sqrt\nfunc -4.0", "is not in the refinement");
failure("a definition's guards end with lines starting with |", "k n\n    | n > 0 = 1\n    print 2", "each line of a definition's guards starts with |");
example("a definition's guards, one per line", `
func x : IO []
    | x >= 0 = print "positive"
    | else = print "negative"
func 123
func -123
`, ["positive", "negative"]);

example("definitions defer their bodies", `
unused = missing + 1
action = print "unexpected"
print 42
`, ["42"]);

example("an application's value is kept, as any value is", `
c = Mutable 1
xs = map (x -> x + c) [0]
print xs
set c 5
print xs
`, ["[1]", "[1]"]);
example("an application's plain value is kept, as any value is", `
c = Mutable 1
y = abs c
z = c + 0
print [y,z]
set c $ 5
print [y,z]
`, ["[1,1]", "[1,1]"]);
example("an action runs only where a statement or <- runs it", `
value = { print 2; return 2 }
print "defined"
v <- value
print (v + 1)
`, ["defined", "2", "3"]);

example("actions repeat each time they run", `
action = { print "run"; return 3 }
x <- action
y <- action
print (x + y)
`, ["run", "run", "6"]);

example("application and pipe bodies are repeatable actions", `
action = print 3
piped = print $ 4
action
action
piped
piped
`, ["3", "3", "4", "4"]);

example("a block of bindings stays a value", `
twice x = { y = x * 2; y }
print (twice 3 + 1)
`, ["7"]);

example("a rebinding is a new version: unforced values keep the one they saw", `
n = 1
value = n + 1
n = 10
print value
count = 1
count = count + 1
print count
`, ["2", "2"]);

example("block bindings shadow their parent scope", `
n = 1
action = { n = 10; n + 1 }
print action
print n
`, ["11", "1"]);

example("unused variable arguments remain unevaluated", `
first x y = x
other = x, y -> x
print (first 7 missing)
print (other 8 missing)
`, ["7", "8"]);

example("an action is a value: functions pass it along unrun", `
choose 0 = 0
choose x = x
greet = choose (print 2)
greet
greet
`, ["2", "2"]);

example("ternary evaluates only the selected branch", `
print (True ? 7 : missing)
print (False ? missing : 8)
`, ["7", "8"]);

example("a natural is Zero or Succ k, a number taken apart as data", `
fact Zero = 1
fact (Succ k) = (k + 1) * fact k
print [fact 5, Succ 4, Zero]
print (3 ~ [Succ k -> k, _ -> -1])
print (0 ~ [Succ k -> k, _ -> -1])
print (2.0 ~ [Succ k -> k, _ -> -1])
`, ["[120,5,0]", "2", "-1", "1"]);

failure("a constructor's pattern takes as many fields as it does", `
f (Succ a b) = a
print (f 3)
`, "Succ takes 1 field, not 2");

example("Lambda takes a function apart into its code, and builds one from it", `
arity (Lambda ps _) = length ps
arity _ = 0
add x y = x + y
print [arity add, arity (add 1), arity 7]
rebuild g = g ~ [Lambda p b -> Lambda p b, v -> v]
print [rebuild add == add, rebuild 5]
inc = Lambda [x] [x + 1]
print [inc 2, inc == x -> x + 1]
`, ["[2,1,0]", "[True, 5]", "[3, True]"]);

example("a program's own Lambda is its own constructor", `
Box = Lambda Int | Empty
f (Lambda n) = n
f Empty = 0
print [f (Lambda 3), f Empty]
`, ["[3,0]"]);

example("debug shows code as written, unevaluated", `
debug [missing + 1]
`, ["[missing + 1]"]);

example("debug shows a list's or record's literal as written, its layout and comments kept", `
f = {
    code = [
        x = 1  # one
        x + 1
    ]
    debug code
}
f
debug (map (* 2) [1,2])  # built, so shown from its items
config = [
    name = "apn"  # a record too
    size = 3
]
debug config
debug (config [size = 4])  # a changed copy, shown from its fields
`, ["[\n    x = 1  # one\n    x + 1\n]", "[2,4]", "[\n    name = \"apn\"  # a record too\n    size = 3\n]",
    "[name = \"apn\", size = 4]"]);

example("debug shows quoted code without running it", `
action = print "unexpected"
debug [action]
`, ["[action]"]);

example("finite and infinite ranges support head", `
print (head [3..5])
print (head [3..])
`, ["3", "3"]);

example("head leaves unused list elements deferred",
    "print (head [1,missing])", ["1"]);
example("head leaves unused nested lists deferred",
    "print (head [1, [missing]])", ["1"]);
example("a pattern clause does not demand unrelated variable arguments",
    "first 0 y = 7\nprint (first 0 missing)", ["7"]);
example("mixed arithmetic becomes inexact",
    "print (1 + 2.0)", ["3.0"]);

example("memoized values retain their result after later rebinding", `
n = 1
value = n + 1
print value
n = 10
print value
`, ["2", "2"]);

example("recursive ones produce a finite prefix", `
x = 1::x
print (take 5 x)
print (x 10000)
`, ["[1,1,1,1,1]", "1"]);

example("the recursive Fibonacci definition is productive", `
fibs = 0 :: 1 :: zipWith (+) fibs (tail fibs)
print (take 12 fibs)
print (fibs 20)
`, ["[0,1,1,2,3,5,8,13,21,34,55,89]", "6765"]);

example("mutually recursive lists share productive cells", `
a = 1::b
b = 2::a
print (take 6 a)
`, ["[1,2,1,2,1,2]"]);

example("cons does not evaluate unused heads or tails", `
print (head (1::missing))
print (head (tail (missing::2::missing)))
print (take 1 (3::missing))
`, ["1", "2", "[3]"]);

example("take zero and an empty map do not demand unused arguments", `
print (take 0 missing)
print (map missing [])
print (zipWith missing [] missing)
`, ["[]", "[]", "[]"]);

example("map filter zipWith and drop consume infinite ranges incrementally", `
print (take 4 (map (+ 1) [0..]))
print (take 4 (filter (x -> x % 2 == 0) [0..]))
print (take 4 (zipWith (+) [0..] [10..]))
print (take 3 (drop 10000 [0..]))
print (take 3 (tail [5..]))
`, ["[1,2,3,4]", "[0,2,4,6]", "[10,12,14,16]", "[10000,10001,10002]", "[6,7,8]"]);

example("map delays mapped heads until a consumer needs them", `
print (length (map (x -> missing) [1,2,3]))
print (head (map (x -> x) [7,missing]))
`, ["3", "7"]);

example("lists hold actions; running one runs only it", `
xs = [print 2, missing]
head xs
head xs
double x = x + x
v <- { print 3; return 3 }
print (double v)
`, ["2", "2", "3", "6"]);

example("cons and exact-list patterns inspect only needed structure", `
first (x::xs) = x
print (first (8::missing))
print ([1,missing] ~ [[x,y] -> x])
print (1::missing ~ [[] -> 0, x::xs -> x])
print ([1..] ~ [[x] -> 0, x::xs -> x])
`, ["8", "1", "1", "1"]);

example("variant fields are lazy", `
Pair a b = | Pair a b
getFirst (Pair a b) = a
print (getFirst (Pair 7 missing))
`, ["7"]);

example("foldr can return without traversing an infinite tail", `
first x rest = x
print (foldr first missing [9..])
print (foldr (+) 0 [1,2,3])
print (foldl (+) 0 [1,2,3])
`, ["9", "6", "6"]);

example("append is lazy in its right argument", `
print (take 4 ([1..] ++ missing))
print (take 5 ([1,2] ++ [3..]))
print ([] ++ [1,2])
print ("a" ++ "b")
`, ["[1,2,3,4]", "[1,2,3,4,5]", "[1,2]", "ab"]);

example("positive indexing and length do not evaluate unrelated heads", `
print ([missing,7,missing] 1)
print (length [missing,missing])
print (null (missing::missing))
print ([1,2,3] -1)
print (map [1..] [0,2,4])
`, ["7", "2", "False", "3", "[1,3,5]"]);

example("equality compares list representations and stops at a mismatch", `
print (1::2::[] == [1,2])
print ([1..3] == [1,2,3])
print (1::missing == 2::missing)
`, ["True", "True", "False"]);

example("partial applications do not mutate other uses of a function", `
add a b = a + b
plusOne = add 1
plusTwo = add 2
print (plusOne 10)
print (plusTwo 10)
print (zipWith add [1,2] [10,20])
`, ["11", "12", "[11,22]"]);

example("finite formatting still resolves nested list data", `
print (enumerate [10,20])
proto = [x = 0, y = 0]
print (proto [x = 1, y = 2])
print (to String [[1 + 1], [3]])
print (format "% %" [1 + 2, [4 + 5]])
`, ["[[0,10],[1,20]]", "[x = 1, y = 2]", "[[2],[3]]", "3 [9]"]);

// A String joined with a parameter given a String is a String, as with the
// String itself: the parameter names a value already made, so reading it runs
// nothing (a computed argument, not read yet, gives no name).
example("a String joined with a String parameter is a String", `
greet who = {
    print ("hi " ++ who)
    return (length who)
}
letters <- greet "Ada"
print letters
shout who = print (who ++ "!")
shout "Bo"
`, ["hi Ada", "3", "Bo!"]);

failure("a demanded invalid tail reports a list error",
    "print (take 2 (1::2))", "expected a list");
example("cons patterns bind at statement level", `
x::xs = [1,2,3,4]
print [x,xs]
a::b::rest = [5,6,7]
print [a,b,rest]
h::t <- return [8,9]
print t
`, ["[1, [2,3,4]]", "[5, 6, [7]]", "[9]"]);
failure("take rejects negative counts", "print (take -1 [])", "non-negative int");
failure("drop rejects non-integer counts", "print (drop 1.0 [])", "non-negative int");
example("[] matches the empty record, and no other", `
w [] = "empty"
w _ = "other"
print [w [a = 1], w []]
`, ['["other","empty"]']);
failure("head still rejects empty lists", "print (head [])", "head of empty list");
failure("finite indexing still checks bounds", "print ([1,2] 2)", "out of range");

Deno.test("evaluation errors leave the interpreter usable", () => {
    const interp = new Interpreter();
    interp.run(parse("x = missing + 1"));
    for (let i = 0; i < 250; i++) {
        try { interp.run(parse("x")); }
        catch (error) {
            if (!(error instanceof Error) || !error.message.includes("unbound variable")) throw error;
        }
    }
    const value = interp.run(parse("1 + 2"));
    if (value.kind !== "int" || value.v !== 3n || interp.stack !== 0) {
        throw new Error("evaluation did not recover after failed thunk evaluation");
    }
});

for (const [name, source, prefix] of [
    ["ones", "x = 1::x\nx", "[1,1,1,1"],
    ["Fibonacci", "fibs = 0 :: 1 :: zipWith (+) fibs (tail fibs)\nfibs", "[0,1,1,2,3,5,8"],
    ["infinite range", "[0..]", "[0,1,2,3"],
]) {
    Deno.test(`${name} rendering streams and recovers after interruption`, () => {
        const interp = new Interpreter();
        const flag = new Int32Array(new SharedArrayBuffer(8));
        setInterruptFlag(flag);
        let output = "";
        let interrupted = false;
        try {
            const value = interp.run(parse(source));
            try {
                interp.render(value, (part) => {
                    output += part;
                    if (output.length > 120) Atomics.store(flag, 0, 1);
                });
            } catch (error) {
                if (!(error instanceof Error) || error.message !== "interrupted") throw error;
                interrupted = true;
            }
            if (!interrupted || !output.startsWith(prefix)) throw new Error(`Unexpected streaming output: ${output}`);
            resetInterrupt();
            const prefixAgain = interp.renderString(interp.takeList(4n, value));
            if (!output.startsWith(prefixAgain.slice(0, -1))) throw new Error("Interrupted stream cannot be read again");
        } finally {
            setInterruptFlag(null);
        }
    });
}

example("a wildcard match does not evaluate its scrutinee",
    "print (missing ~ [_ -> 7])", ["7"]);

example("cached partial applications can be interleaved and reused", `
add a b = a + b
partials = [add 1, add 2]
print (partials 0 10)
print (partials 1 10)
print (partials 0 20)
`, ["11", "12", "21"]);

example("a recursive function can construct an infinite list", `
numbers n = n :: numbers (n + 1)
print (take 5 (numbers 10))
`, ["[10,11,12,13,14]"]);


failure("a recursive head cannot hide a literal non-list tail",
    "x = x::1\nx", "cons tail expected a list, got int");
failure("computed non-list tails are rejected when consumed",
    "x = 1::1 + 1\ntail x", "cons tail expected a list, got int");
failure("nested recursive heads report a rendering error",
    "x = x::1 + 1\nprint x", "cannot display a cyclic nested value");
failure("self-containing list literals report a rendering error",
    "x = [x]\nprint x", "cannot display a cyclic nested value");
example("sharing a finite list between siblings is not a rendering cycle",
    "x = [1,2]\nprint [x,x]", ["[[1,2],[1,2]]"]);

example("type declarations construct and match variants", `
Switch = Enabled | Disabled
Wrapped a = | Wrapped a
unwrap (Wrapped x) = x
choose Enabled = 1
choose Disabled = 0
print (unwrap (Wrapped 42))
print (choose Disabled)
print (choose Enabled)
`, ["42", "0", "1"]);
example("data is now an ordinary identifier", 'data = 42; print data', ["42"]);
Deno.test("data no longer introduces a type declaration", () => {
    const program = parse("data Legacy = LegacyValue");
    if (program.some(statement => statement.t === "type")) throw new Error("data remained a declaration keyword");
});

example("type and data are ordinary identifiers", 'type = 20; data = 22; print (type + data)', ["42"]);
example("single constructor declaration preserves destructuring", `
Parcel a = | Parcel a
Parcel contents = Parcel 42
print contents
`, ["42"]);
failure("constructor alternatives require a name", 'InvalidAlternatives = OneAlternative |', "expected a constructor: a capitalized name, [] or x :: rest");

example("multiline constructor declarations allow leading bars", `
MultiChoice a =
    | MultiSome a
    | MultiNone
readMulti (MultiSome x) = x
readMulti MultiNone = 0
print (readMulti (MultiSome 42))
print (readMulti MultiNone)
SingleBar a = | SingleBar a
print (SingleBar 7)
`, ["42", "0", "SingleBar 7"]);


failure("a name is written without backticks", "1 `add` 2", "write it without backticks");
failure("an unterminated backticked name is rejected", "1 `add", "ends on its line");
example("ordinary named calls replace backtick infix", "add a b = a + b\nprint (add 1 2)", ["3"]);
example("operator precedence and associativity", `
print (2 + 3 * 4)
print ((2 + 3) * 4)
print (10 - 3 - 2)
print (24 / 4 * 2)
print (1 :: 2 :: [])
print (1 < 2 == True)
print (False ? 1 : (True ? 2 : 3))
print ((* 2) $ (+ 1) $ 3)
print (-head [2,3])
`, ["14", "20", "5", "12", "[1,2]", "True", "2", "8", "-2"]);
// v n = [key,value] writes entry n as v n reads it.
example("a record's entry is written by position as a pair", `
v = [x = 1, y = 2, z = 3]
v 0 = ["x1", 22]
print v
v -1 = ["z", 30]
print [v 0, v -1]`, ["[x1 = 22, y = 2, z = 3]", '[["x1", 22], ["z", 30]]']);
failure("a record's entry is a pair", "v = [x = 1]\nv 0 = [x1 = 22]", "an entry is a [key,value] pair");
failure("a record's entry keeps keys distinct", 'v = [x = 1, y = 2]\nv 0 = ["y", 22]', "the record already has a field 'y'");
// Two functions are equal when they take their arguments alike: the same
// code, parameters renamed alike, and what it uses from outside equal; a
// lambda is read as a type only against one.
example("functions compare by their code, a lambda against a type as one", `
f = x -> x + 1
g n = n
n = 1
m = 2
fact 0 = 1
fact n = n * fact (n - 1)
fact2 0 = 1
fact2 k = k * fact2 (k - 1)
h x = x + 1
print [(+ 1) == x -> x + 1, f == f, f == h, (a -> a) == typeOf g, (+ 1) == (+ 2)]
print [(x -> x + n) == x -> x + m, fact == fact2, not == not, map == filter]
print [(x -> y -> x) == a -> b -> a, (x -> y -> x) == a -> b -> b]
print [(x, y -> x + y) 1 == (a, b -> a + b) 1, (x, y -> x + y) 1 == (a, b -> a + b) 2]`,
    ["[True,True,True,True,False]", "[False,True,True,False]", "[True,False]", "[True,False]"]);
// A binding item is its field, [key, value], as a record's is, beside other
// items too.
example("a field is its pair wherever it stands", `
[x = 1, y = 2, z = 3] * debug
[x = 1, y = 2, z = 3, 123] * debug
print ([x = 1, 123] == [["x", 1], 123])
print [length [x = 1, 123], length [x = 1, y = 2]]`, ['["x", 1]', '["y", 2]', '["z", 3]', '["x", 1]', '["y", 2]', '["z", 3]',
    "123", "True", "[2,2]"]);
// A record is the code it keeps: do runs it, its value the last item's.
example("do runs a record's bindings", `
print (do [x = 1])
r = [a = 2, b = a * 3]
print (do r)
print (do [x = 1, y = x + 1, y * 10])`, ['["x", 1]', '["b", 6]', "20"]);
example("a list item may be a binding, in scope for the items after it", `
print [x = 1, x + 1]
print (do [x = 1, x + 1])
print [f n = n * 2, f 3]
print [[a,b] = [1,2], a + b]
x = 7
print [x + 1, x = 1, x]
print x
debug [x = 1, x + 1]`, ['[["x", 1], 2]', "2", '[["f", n -> n * 2], 6]', '[["a", 1], ["b", 2], 3]',
    '[8, ["x", 1], 1]', "7", "[x = 1, x + 1]"]);
// x <- m is a list item as a block's statement: do runs m and binds x for the
// items after it, in any monad; it yields nothing, and x is bound only then.
example("an x <- m item binds when do runs the code", `
print (do [x <- [1,2], y <- [10,20], return (x + y)])
code = [n <- return 5, z = n * 2, print z]
do code
debug code
vw <- do [v <- return 1, w <- return (v + 1), return [v,w]]
print vw
print [x <- [1,2,3], return x]
print (reduce [x <- [1,2], y <- [10], return (x + y)])
print (length [x <- [1,2], return x])
print [x <- return 1, return x]`, ["[11,21,12,22]", "10", "[n <- return 5, z = n * 2, print z]", "[1,2]",
    "[[1,2,3]]", "[[11,12]]", "2", "[1]"]);
failure("an x <- m item's name is bound only when the code runs", "[x <- return 1, x] 1", "'x' is bound when the code runs");
example("minus sections: (10 -), (- 2) and (-) are sections, (-2) a negation", `
print ((10 -) 3)
print ((-) 10 3)
print (foldl (-) 100 [1,2,3])
print (map (100 -) [1,2])
print ((- 2) 10)
print -2
print (10 - 2)`, ["7", "7", "94", "[99,98]", "8", "-2", "8"]);
example("types come from constructor patterns, not annotations", `
f (x : Int) = x + 1
h (k : Int -> Int) = k 2
lam = (x : Int) -> x + 1
v = 5 : Int
print [f 1, h (+ 1), lam 5, v]`, ["[2,3,6,5]"]);
// A declaration or ascription spaces its ':', and a definition's type is
// declared on a line of its own.
for (const source of ["x: Int = 5", "f x: Int = x", "f (x: Int) = x", "g = (x: Int) -> x", "print { x: Int = 20; x }"]) {
    failure(`an unspaced ':' is no declaration: ${source}`, source, "spaces its ':'");
}
// f x y : T = e types f x y, the call's result; typed without a body it is an error.
failure("a call typed without a definition", "f x y : Int\nprint 1", "f with parameters is typed in its definition");
example("a definition's : T is the type of its left side", "f x y : Int = x + y\nprint (f 2 3)", ["5"]);
failure("a clause takes no more parameters than declared", "f : Int -> Int\nf a b = a\nprint 1", "declared with 1 parameter");
// A named parameter, (k : T), types the clause's parameter with T and binds k
// for the result and the pieces after it.
example("a declared parameter's name is bound", "f : (k : Int) -> List Int\nf n = [n,k]\nprint (f 2)\n" +
    "g : (n : Int) -> Vect n Int\ng 2 = [1,2]\nprint (g 2)", ["[2,2]", "[1,2]"]);
// f : T = x -> e is f : T then f x = e: T's type variables are bound in e.
example("a declared lambda is the declared clause", "func : t -> IO [] = x -> print [x,t]\nfunc 5\n" +
    "add : Int -> Int -> Int = x, y -> x + y\nprint (add 2 3)", ["[5,Int]", "5"]);
failure("a declared lambda's parameters are typed", "inc : Int -> Int = x -> x + 1\nprint (inc \"a\")", "no clause of 'inc' matches");
failure("a named declared parameter keeps its type", "f : (n : Int) -> List Int\nf n = [n]\nprint (f \"a\")", "no clause of 'f' matches");
failure("a named declared parameter types the result", "g : (n : Int) -> Vect n Int\ng 2 = [1]\nprint (g 2)", "length mismatch");
failure("an ascribed ternary is parenthesized", "x = True ? 1 : 2 : Int\nprint x", "parenthesize a ternary");
failure("a declared result is proved per clause", "app : Vect n a -> Vect m a -> Vect (n + m + 1) a\n" +
    "app [] ys = ys\napp (x :: xs) ys = x :: app xs ys\nprint (app [1] [2])", "length mismatch");
failure("':' is not cons", "print (1 : [2])", "cons is '::'");
// A type is given a value only ascribed (e : T), and a typed pattern writes
// its type after the value ((x : Int)); the old spellings are errors.
for (const source of ["print (Int 5)", "print (Dynamic 1)", "print (Int $ 1.0)", "print (List [1])",
        "f t = t 1\nprint (f Int)", "std <- import \"std\"; [..] = std.option\nprint (Option Int None)"]) {
    failure(`a type is not a function: ${source}`, source, "is a type, not a function");
}
for (const source of ["f (Int x) = x\nprint (f 1)", "f ((Int) x) = x\nprint 1",
        "g = (Int x) -> x\nprint (g 1)", "f (Vect n a xs) = n\nprint (f [1])",
        "Numbers = [Int]\nf (Numbers xs) = xs\nprint (f [1])"]) {
    failure(`a typed pattern writes its type after the value: ${source}`, source, "writes its type after the value");
}
// A name bound to nothing, applied in a pattern, takes a type apart, at any
// number of arguments and in any place; another value does not match.
example("a name bound to nothing takes a type apart", `
f (t x) = [t,x]
f _ = []
g = t x y -> [t,x,y]
print [f (List Int), f 5, g (Vect 2 Int)]`, ["[[List,Int],[],[Vect,2,Int]]"]);
// Joined code binds the names its items read, but not a function's parameter,
// given when the function was applied; a binding written in the function does.
example("joined code does not rebind a parameter", `
y = 5
f n = [n + 1]
g n = [n = 7, n + 1]
code = [x = 1] ++ [x + 1]
code 0 = (x = 10)
print [do ([y = 1] ++ [y + 1]), do ([n = 7] ++ f 2), do (g 2), do code]`, ["[2,3,8,11]"]);
// Code is passed on as any value is: a name it leaves open is an error only
// where its value is needed.
example("open code needs a value only where one is used", `
print [length [x + 1], length (toAST [_])]`, ["[1,1]"]);
// [] is Cons and Nil: an item made with :: is code as a literal's is.
example("an item made with :: is code, as a literal's", `
code = x + 1 :: []
print [do ([x = 2] ++ code), do ([x = 2] ++ [x + 1])]
print ([x = 2] ++ code)`, ["[3,3]", '[["x", 2], 3]']);
// debug computes a value's outer layer, as any use does first, and shows each
// part inside it as the term that makes it: data built with :: or a
// constructor as a written list is, a tail that is a term as one.
example("debug shows the outer layer, each part as its term", `
Box x = _
xs = [1,2]
ys = 1 :: ys
debug (1 + 1)
debug [1 + 1]
debug (1 + 1 :: [])
debug (Box (1 + 1))
debug (0 :: xs)
debug ys`, ["2", "[1 + 1]", "[1 + 1]", "Box (1 + 1)", "0 :: xs", "1 :: ys"]);
example("types that construct, and typed patterns of any parameters", `
m : HashMap _ _ = [["a", 1]]
c = Mutable 0
f (xs : List _) = length xs
g { x : Int } = x + 1
print [m "a", f [1,2], g 2, (2.0 : Int), to Int 3.0]`, ["[1,2,3,2,3]"]);
example("cons parameters parse", `
f (x::rest) = rest
g (x :: rest) = rest
one (x::[]) = x
lam = x::rest -> rest
print [f [1,2], g [3,4], one [5], lam [6,7]]`, ["[[2], [4], 5, [7]]"]);
example("boolean literal patterns", `
h x = x ~ [False -> "f", True -> "t"]
f True = 1
f b = 2
print [h False, h True, f True, f False]`, ['["f", "t", 1, 2]']);
example("character and float literal patterns", `
f 'a' = "letter a"
f 1.5 = "one and a half"
f 2.0 = "two"
f x = "other"
print [f 'a', f 'b', f 1.5, f 2, f 2.0, f 7]
print ('z' ~ ['a' -> 1, 'z' -> 2, _ -> 3])`, ['["letter a","other","one and a half","two","two","other"]', "2"]);

// A literal on the left of '=' is a pattern, as inside one; a failed match
// is an error (before the run, when checking knows the value).
example("literal pattern bindings", `
1 = 1
"x" = "x"
[a,1] = [5,1]
print a`, ["5"]);
for (const source of ["1 = 2", "[a,1] = [5,2]", 'std <- import "std"; [..] = std.option\nSome 2 = Some 1']) {
    failure(`a binding that does not match: ${source}`, source, "binding pattern did not match its value");
}

example("a record its type made keeps its fields; a copy takes new ones", `
Quote = [quote : String, year : Int]
q = [] : Quote
q.year = 3
q "quote" = "x"
print q
r = [[..] = q, more = 1]
r.again = 2
print r
Line = [from : [x : Int, y : Int], to : [x : Int, y : Int]]
l = [] : Line
l.from.x = 4
print l`, ['[quote = "x", year = 3]', '[quote = "x", year = 3, more = 1, again = 2]', "[from = [x = 4, y = 0], to = [x = 0, y = 0]]"]);
for (const source of [
    "q = [] : Quote\nq.yaer = 1", 'q = ["a", 1] : Quote\nq "yaer" = 1', "q = [] : Quote\nq._ = [yaer = 1]",
    "f (q : Quote) = { q.yaer = 1; q }\nprint (f [quote = \"a\", year = 1])",
    "Line = [from : Quote, to : Quote]\nl = [] : Line\nl.from.yaer = 1",
]) failure(`a new field on a record its type made: ${source}`, `Quote = [quote : String, year : Int]\n${source}`, "has no field 'yaer'");

example("an empty vector's open element type is bound by an inner lambda's pattern", `
f = (xs : Vect n a) -> (ys : Vect m a) -> [n,m,a]
print (f [] [3])
print (f [] [])`, ["[0,1,Int]", "[0,0,a]"]);

example("iterating a string passes its characters", `
"hé" * print
print (print * "")`, ["'h'", "'é'", "[]"]);

// More clauses are a new version: label keeps the clauses of describe it saw.
for (const source of [
    'describe 0 = "zero"\nlabel x = describe x\ndescribe 1 = "one"\nprint (label 1)',
    'h = {\n    describe 0 = "zero"\n    label x = describe x\n    describe 1 = "one"\n    label 1\n}\nprint h',
]) failure(`a function keeps the clauses it saw: ${source}`, source, "no clause of 'describe' matches");
example("a definition's parameters read as arguments", `
std <- import "std"; [..] = std.option
f Int x = x
g x Float = x
to Option (Ok x) = Some x
print [f Int 3, g 2 Float]
print (to Option (Ok 1))`, ["[3,2]", "Some 1"]);
example("a list is code: ++ joins it and an update replaces an item", `
code = [x = 1] ++ [x + 1]
debug code
print code
edited = [x = 1, x + 1] ++ [5]
edited 0 = (x = 10)
print edited
debug edited
edited 1 = x * 3
print edited
y = 100
print ([y = 1] ++ [y + 1])
debug ((take 1 edited : Dynamic) ++ [x * 5])
print ((take 1 edited : Dynamic) ++ [x * 5])
cycle xs = xs ++ cycle xs
print (take 5 (cycle [1,2]))
debug (reduce [1 + 1])
print (length edited)`, ["[x = 1, x + 1]", '[["x", 1], 2]', '[["x", 10], 11, 5]', "[x = 10, x + 1, 5]",
    '[["x", 10], 30, 5]', '[["y", 1], 2]', "[x = 10, x * 5]", '[["x", 10], 50]', "[1,2,1,2,1]", "[2]", "3"]);
failure("an open list's values need its names", "print [x + 1]", "unbound variable 'x'");
// A list of definition heads = a list of bodies defines each by its own.
example("[f x, g y] = [x, y] defines f and g", `
[f x, g y] = [x, y]
print [f 1, g 2]
[a, h n] = [10, n * a]
print (h 3)
k = {
    [p x, q y] = [x + 1, y * 2]
    p 1 + q 2
}
print k`, ["[1,2]", "30", "6"]);
failure("a list of definitions takes a list of bodies", "pair = [1,2]\n[f x, g y] = pair", "write a list of 2 bodies");
// Code's bindings are its fields: code.x reads the last binding of x, and
// code.x = v replaces it, the items after it seeing the new x.
example("code.x reads a binding and code.x = v replaces it", `
code = [x = 1, x + 1]
print code.x
code.x = 10
debug code
print code
joined = [x = 1] ++ [y = x * 2, y + 1]
print [joined.x,joined.y]
r = [c = [n = 3, n * n]]
r.c.n = 4
print r.c
twice = [x = 1, x = x + 1, x]
print twice.x
print ([1] : [Int])`, ["1", "[x = 10, x + 1]", '[["x", 10], 11]', "[1,2]", '[["n", 4], 16]', "2", "[1]"]);
failure("an x <- m item binds when the code runs", "w = [x <- [1,2], return (x * 10)]\nprint w.x",
    "only when it runs");
failure("a binding by a pattern is replaced as an item", "pc = [[a,b] = [3,4], a + b]\npc.a = 9",
    "replace the item");
example("List a = [] | a :: List a: each element an a, endless lists too", `
print [isType (List Int) [], isType (List Int) [1,2], isType (List Int) [1, "a"]]
ones = 1 :: ones
print [isType (List Int) [1..], isType (List Int) ones, isType (List String) ones]
print [isType (List Int) (0 :: [1..]), List Int == [Int], isType (List Int) 5]
Seq a = [] | a :: Seq a
print [Seq Int == List Int, isType (Seq Int) [1,2]]`, ["[True,True,False]", "[True,True,False]",
    "[True,False,False]", "[True,True]"]);
example("types compare as the sets of their values", `
U = (Int | String)
V = (String | Int)
print [U == V, Int <= Number, Number <= Int, Int < Number, Integer <= Real]
print [typeOf [1,2,3] <= List Int, typeOf [1, "a"] <= List Int, List Int <= typeOf [1,2]]
print [[Int..] <= List Int, List Int == typeOf [1,2,3], List Int == [Int]]
Seq a = [] | a :: Seq a
E = [] | Int :: List Int
print [Seq Int == List Int, E == List Int, List Int <= List Number, List Number <= List Int]
Pairs a = [] | a :: a :: Pairs a
print [Pairs Int <= List Int, List Int <= Pairs Int, Pairs Int < List Int]
Two = [Int] | [Int,Int]
print [[Int,Int] <= Two, [Int,Int,Int] <= Two, Two <= List Int]`, ["[True,True,False,True,True]",
    "[True,False,False]", "[True,False,False]", "[True,True,True,False]", "[True,False,True]",
    "[True,False,True]"]);
example("a type pattern matches each type within the one it names", `
print (typeOf [1,2,3] ~ [List Int -> "ints", _ -> "other"])
print (typeOf [1, "a"] ~ [List Int -> "ints", _ -> "other"])
describe Int = "int"
describe Number = "number"
print [describe Int, describe Float, describe Number]
print (typeOf [1] ~ [List -> "list", _ -> "other"])
Pairs a = [] | a :: a :: Pairs a
print (typeOf [1,2] ~ [Pairs Int -> "pairs", _ -> "other"])
IS = (Int | String)
print [typeOf "s" ~ [IS -> "either", _ -> "other"], typeOf 1.5 ~ [IS -> "either", _ -> "other"]]`,
    ["ints", "other", '["int","number","number"]', "list", "pairs", '["either","other"]']);
example("a union in parentheses matches a value of one of its types", `
f (x : Int | String) = x
f _ = "no"
print [f 1, f "a", f 1.5]
kind x = x ~ [(Int | String) -> "either", _ -> "other"]
print [kind 1, kind "a", kind 1.5, typeOf "a" ~ [(Int | String) -> "either", _ -> "other"]]
g (Int | String) = "either"
g _ = "other"
print [g 1, g 1.5]
print g`, ['[1, "a", "no"]', '["either","either","other","other"]', '["either","other"]',
    '(Int | String) -> "either"\n_ -> "other"']);
example("| is the union of types, written anywhere", `
print (Int | String)
print [isType (Int | String) "a", (Int | String) == (String | Int)]
Short = [Int] | [Int,Int] | [Int,Int,Int]
E = [] | Int :: List Int
print (typeOf [1,2,3] <= Short)
print (E == List Int)
f = x | x > 0 -> x
print (f 5)`, ["Int | String", "[True,True]", "True", "True", "5"]);
failure("operators of one level and two associativities need parentheses", "print ([Int] | [Int,Int] == typeOf [1])", "share a level but not an associativity");
example("a union of list types unfolds as a value is read", `
Pairs a = [] | a :: a :: Pairs a
print [isType (Pairs Int) [1,2], isType (Pairs Int) [1,2,3], isType (Pairs Int) [1, "a"]]
ones = 1 :: ones
print [isType (Pairs Int) ones, isType (Pairs Int) [1..], isType (Pairs String) [1..]]
print [Pairs Int == Pairs Int, Pairs Int == Pairs String]
f (xs : Pairs Int) = length xs
print (f [1,2,3,4])
Ints = [] | Int :: Ints
print [isType Ints [1,2], isType Ints ["a"]]
Tree = [] | Tree :: Tree
print [isType Tree [[],[[]]], isType Tree [1]]`, ["[True,False,False]", "[True,True,False]",
    "[True,False]", "4", "[True,False]", "[True,False]"]);
example("a list's bindings name its items", `
code = [x = 1, y = 2, x + y]
before = code
code 0 = (x = 10)
print [before,code]
print (do code)
code [1,2] = [5,0]
print code
f k = { c = [a = 1, a * 2]; c 0 = (a = k); c 1 }
print (f 4)`, ['[[["x", 1], ["y", 2], 3], [["x", 10], ["y", 2], 12]]', "12", '[["x", 10], 5, 0]', "8"]);
example("a typed pattern headed by a free name takes a type apart", `
(t1 1 t2 -> print [t1,t2]) (Vect 1 Int)
(t1 n t2 -> print [t1,n,t2]) (Vect 3 Float)
print (Vect 1 Int ~ [t1 2 t2 -> "two", t1 1 t2 -> "one"])
shape (t1 1 t2) = [t1,t2]
parts (Vect n a) = [n,a]
print [shape (Vect 1 Int), parts (Vect 3 Float)]
print [typeOf shape, typeOf parts]`, ["[Vect,Int]", "[Vect,3,Float]", "one", "[[Vect,Int],[3,Float]]", "[Type -> [Type,a], Type -> [Int,Type]]"]);

// A file is a block, run once: the same statement rules, and a block holds
// everything a file does, its types declared for it alone.
// A block is do of its statements: a binding last is its value, its field.
example("a block ending in a binding yields its field, as do does",
    "print [{ y = 1 }, do [y = 1], { a = 2; b = a * 3 }]\nprint [{ [a,b] = [1,2] }, do [[a,b] = [1,2]], { _ = 5 }, [_ = 5, 3]]",
    ['[["y", 1], ["y", 1], ["b", 6]]', '[[["a", 1], ["b", 2]], [["a", 1], ["b", 2]], [], [3]]']);
// As Haskell's do: a block ends in what it gives, so { x <- m } is written m,
// and an action's block ends in an action (return [] yields the unit).
failure("a block may not end in a <- binding", "x <- { y <- return 5 }", "write m, not x <- m");
failure("an IO block ends in an action, not the unit", "a = { print 1; [] }\nx <- a", "must be an action");
failure("an IO block ending in a binding ends in no action",
    "a = {\n    print 1\n    y = 5\n}\nx <- a", "must be an action");
example("a file may end in a binding after its actions",
    "print 1\nx = 5", ["1"]);
failure("a file's statement that binds nothing is an action, as a block's",
    "1 + 1\nprint 2", "its value would be dropped");
failure("a file that ran an action ends in one, as a do-block does",
    "print 1\n5", "its value would be dropped");
example("a block declares types as a file does",
    "f n = {\n    Color = Red | Green\n    n > 0 ? Red : Green\n}\nBox a = _\nb = {\n    Pair a b = _\n    Pair 1 2\n}\nprint [f 1, f 0]\nprint b", ["[Red,Green]", "Pair 1 2"]);
failure("a block's types are its own",
    "f = {\n    Color = Red | Green\n    Red\n}\nprint Red", "unbound variable 'Red'");

// The tour and the former feature showcase (a regression program) check and
// run as whole programs.
for (const path of ["../examples/features.apn", "fixtures/showcase.apn"]) Deno.test(`program runs: ${path}`, () => {
    const url = new URL(path, import.meta.url), i = new Interpreter();
    i.enableChecking();
    i.sourceDir = new URL(".", url).pathname;
    i.sourceFile = url.pathname;
    const [log, write] = [console.log, Deno.stdout.writeSync];
    console.log = () => {};
    Deno.stdout.writeSync = (data: Uint8Array) => data.length;
    try { runSource(Deno.readTextFileSync(url), i, true, true); }
    finally { [console.log, Deno.stdout.writeSync] = [log, write]; }
});

// A record field holding a zero-argument function whose call runs statements
// shows as one, so showing it runs nothing; any other shows its value.
example("a record field holding a name's value shows the value",
    'm0 : HashMap _ _ = [[0,0]]\ninc n = n + 1\nx = inc 3\nprint [d = m0, e = x]',
    ["[d = [[0,0]], e = 4]"]);
// A block bound to a name is its value, here an action, which shows nothing
// until it runs.
failure("a record field holding an action has nothing to show",
    'bye = { print "bye" }\nprint [d = bye]', "an action has no value to show until it runs");

// A record is the list of its [key, value] pairs, in order.
for (const [source, expected] of [
    ['[x = 1, y = 2] == [["x", 1], ["y", 2]]', "True"],
    ["[x = 1, y = 2] == [y = 2, x = 1]", "False"],
    ["length [x = 1, y = 2]", "2"],
    ["map ([k,v] -> v) [x = 1, y = 2]", "[1,2]"],
    ["filter ([k,v] -> v > 1) [x = 1, y = 2]", '[["y", 2]]'],
    ["foldl (acc, [k,v] -> acc + v) 0 [x = 1, y = 2]", "3"],
    ["f (xs : List [String,Int]) = length xs\nf [a = 1, b = 2]", "2"],
    ["head [x = 1]", '["x", 1]'],
] as const) Deno.test(`a record is its pairs: ${source}`, () => {
    const i = new Interpreter();
    i.enableChecking();
    const actual = i.renderString(i.run(parse(source)));
    if (actual !== expected) throw new Error(actual);
});

// A typed pattern takes a list by its type, an empty one too: what a
// list's rest or a call's result holds is its type's element, however the
// value is passed on.
for (const source of [
    'pick (tail ["a"])', 'ys = tail ["a"]\npick ys', 'pick (take 0 ["a"])', 'pick (reverse (tail ["a"]))',
    'h xs = pick xs\nh (tail ["a"])', 'g (xs : List a) = pick xs\ng (tail ["a"])', 'pick (filter (s -> s == "z") ["a"])',
] as const) Deno.test(`an empty list takes the clause of its type: ${source}`, () => {
    const i = new Interpreter();
    i.enableChecking();
    const program = 'std <- import "std"\n[..] = std.sequence\npick (xs : List Int) = "ints"\npick (xs : List String) = "strs"\n' + source;
    const actual = i.renderString(i.run(parse(program)));
    if (actual !== '"strs"') throw new Error(actual);
});

// A prelude name is found without a walk only while no scope binds it to
// anything else: a version, a parameter, a local and a module each shadow it,
// and code written before a version keeps the prelude's.
for (const [source, expected] of [
    ["f y = not y\nnot (x : Int) = 7\n[f True, not 3]", "[False, 7]"],
    ["g not = not 1\ng (x -> x + 1)", "2"],
    ["h x = { head = 5; head + x }\n[h 1, head [3]]", "[6,3]"],
    ["k = (null -> null) 4\n[k, null []]", "[4, True]"],
] as const) Deno.test(`a prelude name shadowed: ${source}`, () => {
    for (const checked of [false, true]) {
        const i = new Interpreter();
        if (checked) i.enableChecking();
        const actual = i.renderString(i.run(parse(source)));
        if (actual !== expected) throw new Error(`${actual} (checked=${checked})`);
    }
});

// A record names a type it gives, as a block does: G = String is a named
// subtype there too, its clauses for + travelling with its values.
for (const [source, expected] of [
    ['r = [G = String, f (x : G) = "g", f (s : String) = "s"]\n[r.f ("x" : r.G), r.f "y"]', '["g","s"]'],
    // A module may import its own folder (std/glsl's std <- import "std").
    ['[..] <- import "std/glsl"\nglsl (min (Glsl "x") 2)', '"min(x, 2.0)"'],
    // A pattern of a named subtype takes a plain value it converts, failing
    // at an endless list's first item that is no Char.
    ['G = String\nf (s : G) = "s"\nf _ = "o"\nf [0..]', '"o"'],
    // A computed import is an action the run decides.
    ['ms <- mapM import ["std/text","std/option"]\nlength ms', "2"],
] as const) Deno.test(`modules and named types: ${source}`, () => {
    const i = new Interpreter();
    i.enableChecking();
    const actual = i.renderString(i.run(parse(source)));
    if (actual !== expected) throw new Error(actual);
});
