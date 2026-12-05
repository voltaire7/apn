import { Interpreter } from "../src/interp.ts";
import { parse } from "../src/parser.ts";

// Each form is its translation into lambdas (docs/lambda.md): both give the
// same value, run and checked alike.
function result(source: string, checked: boolean): string {
    const i = new Interpreter();
    if (checked) i.enableChecking();
    try { return i.renderString(i.run(parse(source))); }
    catch (error) { return `error: ${(error as Error).message.split("\n")[0]}`; }
}
const option = '[..] <- import "std/option"\n';
for (const [form, lambdas, expected] of [
    // Functions: clauses are the union of their lambdas, a match that union applied.
    ["f x y = x - y\nf 5 2", "f = x -> y -> x - y\nf 5 2", "3"],
    // Lambda's patterns are parameters, as between , and ->.
    ["(x, y -> x - y) 5 2", "Lambda [x,y] [x - y] 5 2", "3"],
    ["[x,y] -> x", "Lambda [[x,y]] [x]", "[x,y] -> x"],
    ["Lambda [x,y] [x] == x -> y -> x", "Lambda [x,y] [x] == x, y -> x", "True"],
    // Taken apart, a function gives all its parameters, through the lambdas
    // written in its body: a list pattern counts them.
    ["(x -> y -> x) ~ [Lambda [_,_] _ -> 2, _ -> 0]", "(x, y -> x) ~ [Lambda [_,_] _ -> 2, _ -> 0]", "2"],
    ["g n = n\n(x -> g x) ~ [Lambda [_,_] _ -> 2, Lambda [_] _ -> 1, _ -> 0]", "(x -> x) ~ [Lambda [_,_] _ -> 2, Lambda [_] _ -> 1, _ -> 0]", "1"],
    ["nested = Lambda [x] [Lambda [y] [x]]\nnested 1 2", "(x -> y -> x) 1 2", "1"],
    // -> is Lambda's sugar: code written either way compares and takes apart alike.
    ["nested = Lambda [x] [Lambda [y] [x]]\nflat = x -> y -> x\nnested == flat", "two = Lambda [x,y] [x]\nflat = x -> y -> x\ntwo == flat", "True"],
    ["mixed = x -> Lambda [y] [x]\nmixed ~ [Lambda [_,_] _ -> 2, _ -> 0]", "(x -> y -> x) ~ [Lambda [_,_] _ -> 2, _ -> 0]", "2"],
    ["g x = x\n(x -> g x) == g", "(x -> y -> y) == x -> y -> x", "False"],
    ['f 0 = "zero"\nf n = "many"\n[f 0, f 3]', 'f = (0 -> "zero") | (n -> "many")\n[f 0, f 3]', '["zero","many"]'],
    ['f 0 = "zero"\nf n = "many"\nf == ((0 -> "zero") | (n -> "many"))', "True", "True"],
    ['3 ~ [0 -> "zero", n -> "many"]', '((0 -> "zero") | (n -> "many")) 3', '"many"'],
    ["len [] = 0\nlen (x::rest) = 1 + len rest\nlen [1,2,3]",
        "len = ([] -> 0) | (x::rest -> 1 + len rest)\nlen [1,2,3]", "3"],
    ["f 1 = 1\nf _ = 0\nf 1", "f = (_ -> 0) | (1 -> 1)\nf 1", "1"],
    // Bindings: a binding applies a lambda; recursion is fix.
    ["{ x = 2; x * x }", "(x -> x * x) 2", "4"],
    ["{ x = 1 }", '(x -> ["x",x]) 1', '["x", 1]'],
    ["fact n = n == 0 ? 1 : n * fact (n - 1)\nfact 5",
        '[fix] <- import "std/combinator"\nfact = fix (fact -> n -> n == 0 ? 1 : n * fact (n - 1))\nfact 5', "120"],
    ["fact n = n == 0 ? 1 : n * fact (n - 1)\nfact 5",
        '[yCombinator] <- import "std/combinator"\nfact = yCombinator (f -> n -> n == 0 ? 1 : n * f (n - 1))\nfact 5', "120"],
    ["even n = n == 0 ? True : odd (n - 1)\nodd n = n == 0 ? False : even (n - 1)\n[even 4, odd 4]",
        '[fix] <- import "std/combinator"\n[even,odd] = fix (r -> [\n' +
        "    even = n -> n == 0 ? True : r.odd (n - 1)\n    odd = n -> n == 0 ? False : r.even (n - 1)\n])\n[even 4, odd 4]",
        "[True,False]"],
    // Data: a constructed value applied to a record of functions by
    // constructor, its code naming its own (Box x = _ is h -> h.Box x).
    ["Box x = _\nunbox (Box x) = x\nunbox (Box 5)", "box = x -> h -> h.Box x\nunbox b = b [Box = x -> x]\nunbox (box 5)", "5"],
    ["Box x = _\nBox 5 [Box = x -> x + 1]", "box = x -> h -> h.Box x\nbox 5 [Box = x -> x + 1]", "6"],
    [option + "o = Some 2\no ~ [Some y -> y + 1, None -> 0]", option + "o = Some 2\no [Some = y -> y + 1, None = 0]", "3"],
    [option + "o : Option Int = None\no ~ [Some y -> y + 1, None -> 0]", option + "o : Option Int = None\no [Some = y -> y + 1, None = 0]", "0"],
    [option + "h = [Some = y -> y + 1, None = 0]\n[Some 2 h, None h]",
        "some = x -> h -> h.Some x\nnone = h -> h.None\nh = [Some = y -> y + 1, None = 0]\n[some 2 h, none h]", "[3,0]"],
    ["Pair a b = _\nPair 1 2 [Pair = a -> b -> a + b]", "pair = a -> b -> h -> h.Pair a b\npair 1 2 [Pair = a -> b -> a + b]", "3"],
    [option + "Ok 20 [Ok = x -> x, Err = e -> 0]", "ok = x -> h -> h.Ok x\nok 20 [Ok = x -> x, Err = e -> 0]", "20"],
    ["h = [True = 1, False = 2]\n[True h, False h]", 'h = [True = 1, False = 2]\n[h "True", h "False"]', "[1,2]"],
    ["1 < 2 ? 1 : 2", "truthy (1 < 2) [True = 1, False = 2]", "1"],
    // A number is taken apart by Zero and Succ, a list by Cons and Nil, as data is.
    ["pred Zero = 0\npred (Succ k) = k\npred 5", "pred n = n [Zero = 0, Succ = k -> k]\npred 5", "4"],
    ["pred Zero = 0\npred (Succ k) = k\npred 0", "0 [Zero = 0, Succ = k -> k]", "0"],
    ["first [] = 0\nfirst (x :: _) = x\nfirst [7,8]", "first xs = xs [Cons = x -> rest -> x, Nil = 0]\nfirst [7,8]", "7"],
    ["first [] = 0\nfirst (x :: _) = x\nfirst []", "[] [Cons = x -> rest -> x, Nil = 0]", "0"],
    // A list is data: a name bound to a constructor, or to a value of one of
    // none, is that constructor in a pattern, as NewBox = Box is.
    ["Empty = []\nf Empty = 0\nf _ = 1\n[f [], f [1]]", "f [] = 0\nf _ = 1\n[f [], f [1]]", "[0,1]"],
    ["Yes = True\nh Yes = 1\nh _ = 0\n[h True, h False]", "h True = 1\nh _ = 0\n[h True, h False]", "[1,0]"],
    ["Link = Cons\nfirst (Link x _) = x\nfirst [7]", "first (x :: _) = x\nfirst [7]", "7"],
    // A handler record's field may name True (h.True), as its key does.
    ["t = h -> h.True\nt [True = 1, False = 2]", "True [True = 1, False = 2]", "1"],
    // S and Lambda are constructors: they destructure, as Some x = Some 1 does.
    ["Succ k = 5\nk", "pred (Succ k) = k\npred 5", "4"],
    ["Lambda ps b = x, y -> x\nlength ps", "2", "2"],
    // Forcing is a match on the views that take every value.
    ['intrinsics.seq 5 "ok"', 'seq a b = a ~ [Lambda _ _ -> b, _ -> b]\nseq 5 "ok"', '"ok"'],
    // x -> x is S K K.
    ["(x -> x) 5", '[starling,kestrel] <- import "std/combinator"\nstarling kestrel kestrel 5', "5"],
] as const) {
    Deno.test(`lambdas: ${form.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const [a, b] = [result(form, checked), result(lambdas, checked)];
            if (a !== b || a !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${a} vs ${b}, wanted ${expected}`);
        }
    });
}

// The rule is the prelude's clause get v (handlers : Record), which a
// program's clauses rank with, most specific first: one whose patterns it
// takes all of comes first, one more general on either argument does not.
for (const [source, expected] of [
    ['get x k = "http"\n[True [True = 1, False = 2], 1 < 2 ? "y" : "n", [1,2] 0]', '[1, "y", "http"]'],
    [option + 'get x k = "http"\nSome 1 [Some = y -> y, None = 0]', "1"],
    ['get (b : Bool) k = "mine"\nTrue [True = 1, False = 2]', "1"],
    ['get True h = "own"\nh = [True = 1, False = 2]\n[True h, False h]', "[1,2]"],
    ['get True (h : Record) = "own"\nh = [True = 1, False = 2]\n[True h, False h]', '["own", 2]'],
    // Every function's clauses rank so: a prelude definition's too.
    ['not (x : Int) = "mine"\n[not 3, not True]', '["mine", False]'],
    // A get of other arity extends nothing: application keeps its meaning.
    ['get url = "fetched"\n[get "a", [1,2] 1, [x = 3].x]', '["fetched", 2, 3]'],
] as const) {
    Deno.test(`a program's get: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// Building what Lambda took apart gives the function back.
for (const value of ["(x : Int) -> x + 1", "x -> x", "x, y -> x", "(+)", "5"]) {
    const source = `f = ${value}\nrebuild g = g ~ [Lambda p b -> Lambda p b, v -> v]\nrebuild f == f`;
    Deno.test(`Lambda round trip: ${value}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== "True") throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// Code with no value (a parameter in a function's body) compares as written; a builtin is its APN definition where the prelude gives one; a
// function handing a parameter to a call reading code reads it as code too.
for (const [source, expected] of [
    ['(a -> a) ~ [Lambda [x] [x] -> "same", _ -> "other"]', '"same"'],
    ['b = 5\n(a -> b) ~ [Lambda [x] [x] -> "same", _ -> "other"]', '"other"'],
    ["[Lambda [x] [x] == x -> x]", "[True]"],
    ["($) ~ [Lambda [f,x] _ -> 2, _ -> 0]", "2"],
    ["[($) == (f, x -> f x), ($) == (\\)]", "[True,False]"],
    ["mine code = toAST code\nmine [q + 1]", '["[]", ["+", "q", 1]]'],
    ["f n = [n | (n > 0)]\nlength (f 1)", "1"],
] as const) {
    Deno.test(`code as code: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// A guard is a pattern's: (p | g) anywhere a pattern is, its clause's guard;
// Lambda gives it on the last pattern and builds it back.
for (const [source, expected] of [
    ['f (n | n > 0) = "pos"\nf n = "other"\n[f 5, f 0]', '["pos","other"]'],
    ['[..] <- import "std/option"\ng (Some (x | x > 2)) = x\ng _ = 0\n[g (Some 5), g (Some 1), g None]', "[5,0,0]"],
    ['5 ~ [(n | n > 3) -> "big", _ -> "small"]', '"big"'],
    ['k x (y | y > x) = "up"\nk x y = "down"\n[k 1 2, k 2 1]', '["up","down"]'],
    ["q = Lambda [n | (n > 0)] [n * 2]\nq 4", "8"],
    ["p n | n > 0 = 1\nrebuild f = f ~ [Lambda ps b -> Lambda ps b, v -> v]\nrebuild p == p", "True"],
    ["p n | n > 0 = 1\np ~ [Lambda [_] _ -> 1, _ -> 0]", "1"],
] as const) {
    Deno.test(`guarded patterns: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// A union is Union of its members: a function's clauses, or types.
for (const [source, expected] of [
    ['f 0 = "zero"\nf n = "many"\nf ~ [Union fs -> length fs, _ -> 0]', "2"],
    ['f 0 = "zero"\nf n = "many"\nrebuild g = g ~ [Union fs -> Union fs, v -> v]\nrebuild f == f', "True"],
    ['f 0 = "zero"\nf n = "many"\nf ~ [Union [Lambda [a] [b], _] -> b, _ -> 0]', '"zero"'],
    ["g = Union [x -> 1, y -> 2]\ng 5", "1"],
    ["t = Int | String\nt ~ [Union ts -> ts, _ -> []]", "[Int,String]"],
    ["t = Int | String\nUnion [Int,String] == t", "True"],
    ['(x -> x) ~ [Union _ -> "union", Lambda _ _ -> "lambda"]', '"lambda"'],
    // A refinement is Refine of its type and condition, a name for one its base.
    ["Positive = (n : Int) | n > 0\nPositive ~ [Refine t p -> [p 5, p 0], _ -> []]", "[True,False]"],
    ["Positive = (n : Int) | n > 0\nPositive ~ [Refine t p -> t, _ -> Bool]", "Int"],
    ["R = Refine Int (n -> n > 0)\n[(5 : R), typeOf (5 : R)]", "[5,R]"],
    ['Int ~ [Refine _ _ -> "refined", _ -> "plain"]', '"plain"'],
] as const) {
    Deno.test(`unions: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// == compares two values of one type: unrelated types are a static error; the
// number tower is one type, and a record is the list of its pairs.
for (const [source, expected] of [
    ["1 == \"a\"", "error: cannot compare Int and String: '==' takes two values of one type"],
    ["Box x = _\nBox 1 == 1", "error: cannot compare Box Int and Int: '==' takes two values of one type"],
    ["Box x = _\n(h -> h.Box 1) == Box 1", "error: cannot compare [Box : (Int -> a)] -> a and Box Int: '==' takes two values of one type"],
    ["[1 == 1.0, (5 : Int32) == 5, [x = 1] == [[\"x\", 1]], \"hi\" == ['h','i'], [1] == [1.0]]", "[True,True,True,True,True]"],
] as const) {
    Deno.test(`typed ==: ${source.replaceAll("\n", "; ")}`, () => {
        const got = result(source, true);
        if (got !== expected) throw new Error(got);
    });
}

// A handler of the wrong type is an error, as the match it translates is.
for (const source of [option + 'Some 1 [Some = y -> y ++ "a", None = 0]', "Grid (cells : List Int) = _\nGrid [1] 0", "True 1",
    "[10,20] [a = 0]", "5 [Cons = x -> xs -> x]"]) {
    Deno.test(`lambdas reject: ${source.replaceAll("\n", "; ")}`, () => {
        const got = result(source, true);
        if (!got.startsWith("error: ")) throw new Error(got);
    });
}

// A function's set is its clauses, in no order: |, &, <= and == read them.
for (const [source, expected] of [
    ['f = (0 -> "zero") | (n -> "many")\nz = 0 -> "zero"\n[z <= f, f <= z, (f & z) 0]', '[True, False, "zero"]'],
    ["[(+) <= (+), (+) <= (-)]", "[True,False]"],
    ['f = (0 -> "zero") | (n -> "many")\nf == ((n -> "many") | (0 -> "zero"))', "True"],
    ["[(+ 1) <= x -> x + 1, (0 -> 0) <= x -> x]", "[True,False]"],
    [option + "(Some 1 -> 1) <= ((Some x -> x) | (None -> 0))", "False"],
] as const) {
    Deno.test(`function sets: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (got !== expected) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}

// Only functions written as clauses join, taking as many arguments, and & needs a clause in common.
for (const [source, message] of [
    ["f = x -> x\ng = y -> 1\nf & g", "share no clause"],
    ["((x -> x) | (x, y -> x)) 1", "as many arguments"],
] as const) {
    Deno.test(`lambdas reject: ${source.replaceAll("\n", "; ")}`, () => {
        for (const checked of [true, false]) {
            const got = result(source, checked);
            if (!got.includes(message)) throw new Error(`${checked ? "checked" : "unchecked"}: ${got}`);
        }
    });
}
