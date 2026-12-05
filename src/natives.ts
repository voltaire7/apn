// Every native and each fact about it, said once: its arity, the standard
// module that exports it, and how the interpreter and the checker treat it. A
// native is a name bound to JavaScript (docs/intrinsics.md gives each in APN).
import { NUMBER_NATIVES } from "./numbers.ts";
import { PRIMITIVE_OPERATORS } from "./parser.ts";

// The natives every program has, by arity (also REPL tab completion).
export const NATIVES: Array<[string, number]> = [
    ...NUMBER_NATIVES,
    ["assert", 2], ["intrinsics.match", 2], ["set", 2], ["while", 2], ["for", 2], ["typeOf", 1], ["isType", 2], ["insert", 2], ["lookup", 2], ["has", 2], ["remove", 2], ["keys", 1], ["values", 1],
    ["print", 1], ["debug", 1], ["repl", 0], ["compile", 2], ["head", 1], ["tail", 1], ["length", 1], ["null", 1],
    ["iterate", 2], ["enumerate", 1], ["map", 2], ["filter", 2], ["foldl", 3], ["foldr", 3],
    ["intToString", 1], ["pairs", 1], ["format", 2], ["zipWith", 3],
    ["take", 2], ["drop", 2], ["toString", 1], ["parse", 1], ["exit", 1], ["[..]", 1],
    ["emit", 1], ["step", 2], ["intrinsics.syntax", 1], ["intrinsics.written", 1], ["intrinsics.binding", 1], ["intrinsics.yields", 1], ["intrinsics.runs", 1], ["intrinsics.bound", 2], ["intrinsics.eval", 1], ["intrinsics.fixity", 1],
    ...[...PRIMITIVE_OPERATORS.keys()].map((name): [string, number] => [name, 2]),
    // Functor, Applicative and Monad, for actions, lists and Option-like variants.
    // seq a b: b, once a is evaluated (std/function's seq; foldl's strictness).
    ["intrinsics.seq", 2],
    // The two combinators every function is made of (docs/lambda.md): K x y
    // is x, S f g x is f x (g x).
    ["K", 2], ["S", 3],
    ["intrinsics.bind", 2], ["intrinsics.negate", 1], ["intrinsics.range", 3], ["intrinsics.record", 1], ["intrinsics.ap", 2], ["intrinsics.return", 1], ["intrinsics.throw", 1], ["intrinsics.source", 1],
    // Whether a value is a function; the function code writes (the prelude's
    // Lambda); the natural after one (the prelude's Succ).
    ["intrinsics.isFunction", 1], ["intrinsics.lambda", 2], ["intrinsics.successor", 1],
    // to T x writes x as a T; from T x reads it back (methods, like map).
    ["to", 2], ["from", 2],
    // The raw value a constructor's _ is (the parser writes it there).
    ["intrinsics.tag", 3],
    // get v k: what applying a value that is not a function gives (xs 2, r "x").
    ["intrinsics.get", 2],
    // with v k x: a copy of v with k set to x (xs 2 = x binds xs to with xs 2 x).
    ["intrinsics.with", 3],
    // The union and the intersection of sets: of types (Mixed = Int | String),
    // or of values read as sets (see setOf): a | b, a & b.
    ["intrinsics.union", 1],
    ["intrinsics.intersection", 1],
    // truthy x: x's truth, which conditions read.
    ["intrinsics.truthy", 1],
    // refine T p: the values of T for which p is True (Positive = (n : Int) | n > 0).
    ["intrinsics.refine", 2],
    // import path: an action reading a module, its record the result.
    ["intrinsics.import", 1],
    // runFile path: an action running a file beside the running one, its value the result.
    ["intrinsics.runFile", 1],
    // readFileFrom path: an action reading a file beside the running one;
    // parse source: the code it writes, its items in the scope parse runs in.
    ["intrinsics.readFileFrom", 1], ["intrinsics.parse", 1],
];
export const FFI_NATIVES: Array<[string, number]> = [
    ["withLibrary", 3], ["allocate", 2], ["peek", 2], ["poke", 3], ["offset", 2], ["nullPointer", 1],
];
// The natives the standard library has: representation, effects and Unicode
// casing, its native boundary. A program reaches them through its modules.
export const STANDARD_NATIVES: Array<[string, number]> = [
    ...FFI_NATIVES,
    ["bracket", 3], ["withFile", 2], ["readFile", 1], ["readStdin", 0], ["getArgs", 0],
    ["fail", 1], ["chars", 1], ["fromChars", 1], ["upper", 1], ["lower", 1],
    ["sendRequest", 5], ["toJson", 1], ["prettyJson", 1], ["fromJson", 1],
    ["entropy", 0], ["currentTime", 0], ["zoneOffset", 0], ["p5Object", 2], ["p5SketchType", 0],
];
// The natives that are constructors, by the tag their values carry (the
// interpreter's construction): a list is [] or x :: xs, a natural Zero or Succ k,
// a function of one clause Lambda ps b, a union (of several clauses, or of
// types) Union of its members, and a refinement Refine of its type and its
// condition (docs/intrinsics.md).
export const CONSTRUCTOR_NATIVES = new Map([
    ["intrinsics.cons", PRIMITIVE_OPERATORS.get("intrinsics.cons")!], ["intrinsics.successor", "Succ"], ["intrinsics.lambda", "Lambda"],
    ["intrinsics.union", "Union"], ["intrinsics.refine", "Refine"],
]);
const ARITIES = new Map([...NATIVES, ...STANDARD_NATIVES]);
export const STANDARD_NAMES = new Set(STANDARD_NATIVES.map(([name]) => name));
export const FFI_NAMES = new Set(FFI_NATIVES.map(([name]) => name));
export const nativeArity = (name: string): number | undefined => ARITIES.get(name);

// The natives with effects: applying one builds an IO action, which running
// performs. Each with what its action yields, for its type ("a" when that
// depends on its arguments).
export const ACTIONS = new Map(Object.entries({
    "intrinsics.import": "Module", "intrinsics.runFile": "a", "intrinsics.readFileFrom": "String", compile: "[]", print: "[]", debug: "[]",
    emit: "[]", repl: "[]", exit: "[]", set: "[]", while: "[]", for: "[]", readFile: "String",
    readStdin: "String", getArgs: "[String]", sendRequest: "Record", bracket: "a", withFile: "a",
    withLibrary: "a", entropy: "Int", currentTime: "Int", zoneOffset: "Int",
}));
// Natives the prelude defines in APN: the definition is what each one means, and
// what the checker types and evaluates; the interpreter runs the native in its
// place, a faster way to compute the same thing (tests/intrinsics-test.ts).
// Each name is the native's own, or an intrinsic's: f $ x = f x is intrinsics.apply.
export const MODELED = new Map<string, string>([
    ...["head", "tail", "null", "drop", "filter", "iterate", "take", "foldl", "foldr", "length", "enumerate", "keys", "values", "has", "lookup", "remove", "insert", "zipWith"].map(name => [name, name] as const),
    ["$", "intrinsics.apply"], ["\\", "intrinsics.compose"], ["&&", "intrinsics.and"], ["||", "intrinsics.or"],
]);
// Natives that show their argument as text, which an action has none of.
export const SHOWS = new Set(["print", "emit", "toString"]);
// Natives that take an undecided value as it is: they show it or pass it on.
export const TAKES_UNDECIDED = new Set([...SHOWS, "debug", "format", "typeOf", "isType", "intrinsics.seq", "Dynamic"]);
// Natives that read their argument as code (debug [print "hi"]); a function
// handing a parameter to one reads it too (toAST, Lambda: see readsCode).
export const READS_CODE = new Set(["debug", "intrinsics.written", "intrinsics.syntax", "intrinsics.lambda"]);
// Natives the checker evaluates on values it knows that demand their
// arguments first.
const EVALUATED_STRICT = [
    "head", "tail", "null", "length", "chars", "fromChars", "upper", "lower", "toString", "intToString",
    "parse", "print", "debug", "emit", "assert", "set", "intrinsics.seq", "intrinsics.negate", "readFile", "[..]",
];
// Natives that demand their arguments (each it takes): a call of one
// evaluates them (truthy's condition too, computed by a rule of its own).
export const STRICT_NATIVES = new Set([...EVALUATED_STRICT, "intrinsics.truthy"]);
// Natives the checker evaluates on values it knows.
export const EVALUATED_NATIVES = new Set([
    ...EVALUATED_STRICT, "filter", "map", "take", "drop", "zipWith", "foldl", "foldr", "iterate", "enumerate", "intrinsics.range",
    "K", "S",
]);
// Builtins whose calls the checker computes on what it knows: the evaluated
// natives, and those its evaluator has a rule of its own for.
export const COMPUTED_BUILTINS = new Set([...EVALUATED_NATIVES, "truthy", "Mutable", "to", "from"]);
// The standard natives each standard module exports, by module: a program
// reaches them only through that import (import "std/function" for seq).
export const NATIVE_EXPORTS: Record<string, string[]> = {
    ffi: FFI_NATIVES.map(([name]) => name),
    io: ["withFile", "readFile", "readStdin", "getArgs"],
    function: ["bracket", "do"],
    text: ["upper", "lower"],
    json: ["prettyJson"],
    random: ["entropy"],
    time: ["currentTime", "zoneOffset"],
    p5: ["p5Object", "p5SketchType"],
};
// Natives that to and from spell now (to String x for toString x): internal,
// not bound for programs; each with what to write instead.
export const RETIRED_NATIVES: Record<string, string> = {
    toString: "to String x", intToString: "to String x",
    // (A String is its characters, and a list of Chars is a String where one is asked.)
    chars: "x", fromChars: "(x : String)", toJson: "to JSON x", fromJson: "from JSON x",
};
// The module exporting a standard native, for "add import" hints.
export function nativeModule(name: string): string | undefined {
    return Object.keys(NATIVE_EXPORTS).find(module => NATIVE_EXPORTS[module].includes(name));
}
