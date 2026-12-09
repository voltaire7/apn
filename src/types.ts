import type { Counting } from "./ast.ts";
import { fieldSource } from "./record-keys.ts";
import { functionSource } from "./function-source.ts";
import { type Numeric, type Real, arithmetic, asFloat, compareNumbers, integer, numberText } from "./numbers.ts";
import { APNError } from "./errors.ts";
import type { Expr, Pattern } from "./ast.ts";
import { charLiteral, itemsText, stringLiteral } from "./separators.ts";

// ---------------- Types & values ----------------

// results: an indexed family's constructors' result types (Cons ... -> Vec (Succ k) a).
export interface VariantFamily { base?: Value; name: string; parameters?: string[]; fields?: Map<string, Expr[]>; env?: Env; results?: Map<string, Expr>; }

export type Type = string; // lightweight: we represent types as printable strings

// One equation of a Haskell-style function definition:  f p1 p2 ... = body
// (env: where a clause of functions joined by | was written, its names'.)
export interface DefClause { params: Pattern[]; body: Expr; guard?: Expr; env?: Env; }

// Runtime values (dynamically typed, like JS)
export interface NativePointer {
    kind: "pointer";
    address: Deno.PointerValue;
    bits: bigint;
    owner?: { closed: boolean };
    buffer?: Uint8Array;
    offset: number;
    length?: number;
    elementType?: string;
    roots?: unknown[];
}

export type Value =
    | NativePointer
    | { kind: "functionType"; from: Value; to: Value }
    // variables: the type variables decided so far by a curried call.
    | { kind: "contract"; target: Value; from: Value; to: Value; variables?: Map<string, Value> }
    // schema: a cell holding a List T (Mutable ((List T) xs)) holds lists of any length.
    | { kind: "mutable"; v: Value; schema?: Value }
    // variable: a type variable (the a of a -> a), named by name.
    // counts: a type function of lists whose length its index makes (Vect's n, see Counting).
    | { kind: "type"; name: string; inspect?: boolean; description?: string; family?: VariantFamily; arguments?: Value[]; alias?: { parameters: string[]; run: Value }; choices?: Value[]; refine?: Value; made?: Value; variable?: boolean; counts?: Counting }
    | { kind: "hashmap"; entries: Map<string, [Value, Value]> }
    | Numeric
    | { kind: "rationalRange"; lo: Real; step: Real; hi: Real | null }
    | { kind: "bool"; v: boolean }
    | { kind: "string"; v: string }
    | { kind: "char"; v: string }
    | { kind: "list"; v: Value[]; schema?: Value }
    | { kind: "lazyList"; exprs: Expr[]; env: Env; value?: Value }
    // named: the name a list carries, a String's for one not stored as text
    // (cycle "ab", "ab" ++ rest), each cell carrying it.
    | { kind: "cons"; head: Value; tail: Value; named?: string }
    // describes: an unevaluated value it will be (a cons tail's thunk), for typeOf.
    // A deferred value or thunk drops what computes it once it has its value,
    // so a value never keeps the scope that made it alive.
    | { kind: "deferred"; compute?: () => Value; value?: Value; busy?: boolean; describes?: Value }
    // shared: a stateful object (a p5 object), which a definition allocates once, as a Mutable.
    // bound: fields bound to their value (x = Float), which holds no slot
    // even when it is a type; any other field holding a type is a slot
    // (x : Float), as a record of types is.
    | { kind: "record"; v: Array<[string, Value]>; shared?: boolean; bound?: Set<string> }
    | { kind: "variant"; tag: string; v: Value[]; family?: VariantFamily; arguments?: Value[] }
    // A partly applied closure keeps its whole parameter list and the arguments
    // applied so far, for showing it: (a b -> a + b) 1.
    | { kind: "closure"; params: string[]; body: Expr; env?: Env; mutableValue?: Value; whole?: string[]; applied?: Value[]; names?: string }
    | { kind: "native"; name: string; arity: number; applied: Value[]; tag?: string; family?: VariantFamily; invoke?: (args: Value[]) => Value }
    // fallback: an overloaded operator's previous meaning, applied when no clause matches.
    | { kind: "clauseFn"; name: string; clauses: DefClause[]; arity: number; env: Env; applied: Value[]; fallback?: Value }
    | { kind: "floatRange"; lo: number; step: number; hi: number | null; index?: number }
    | { kind: "range"; lo: bigint; step: bigint; hi: bigint | null }
    | { kind: "nomatch" }
    // An IO action: running it performs its effects and yields its result
    // (or an IOTail, the action to continue with, so loops run in constant stack).
    // result describes the type of what it yields, when known without running it.
    | { kind: "io"; run: () => Value | IOTail; result?: string | (() => string) }
    // A monadic value whose monad is not decided yet (return 42, or a do-block
    // or bind built from one): realized in a monad by an annotation, a >>=
    // with a concrete value, or as IO when run.
    | { kind: "pending"; step: PendingStep }
    | { kind: "thunk"; body: Expr; env?: Env; value?: Value; busy?: boolean; names?: string; read?: Value };

// Numbers are accepted only for bounded host counters such as array lengths.
export function mkInt(v: bigint | number): Value {
    if (typeof v === "number" && !Number.isSafeInteger(v)) {
        throw new RangeError("cannot convert an unsafe host number to an APN integer");
    }
    return { kind: "int", v: BigInt(v) };
}
export function mkBool(v: boolean): Value { return { kind: "bool", v }; }
export function mkStr(v: string): Value { return { kind: "string", v }; }
// A value computed when first needed (or given at once), made with every
// field it will hold, so all share one shape; describes is the value it reads.
export function mkDeferred(compute?: () => Value, describes?: Value, value?: Value): Extract<Value, { kind: "deferred" }> {
    return { kind: "deferred", compute, value, busy: false, describes };
}
// A list cell, made with every field it will hold, so all share one shape;
// named is "String" for a cell of a String not stored as text.
export function mkCons(head: Value, tail: Value, named?: string): Extract<Value, { kind: "cons" }> {
    return { kind: "cons", head, tail, named };
}
// A thunk, made with every field it will hold, so all thunks share one shape.
export function mkThunk(body: Expr, env: Env | undefined, names?: string): Extract<Value, { kind: "thunk" }> {
    return { kind: "thunk", body, env, value: undefined, busy: false, names, read: undefined };
}
export function mkList(v: Value[]): Value { return { kind: "list", v }; }

// printf-style rendering for `format`: strings appear WITHOUT quotes.
export function rawString(v: Value): string {
    return v.kind === "string" ? v.v : valueToString(v);
}

export type PendingStep =
    // return x, and throw e (the monad's failure: [] in a list, None in an Option).
    | { op: "return" | "throw"; value: Value }
    // A call of overloads that differ only in result type: the context chooses.
    | { op: "call"; fn: Extract<Value, { kind: "clauseFn" }>; args: Value[]; choices: DefClause[] }
    | { op: "bind"; m: Value; f: Value };

// What an IO action continues with: its last step, run by the caller's loop.
export class IOTail { constructor(public next: Value) {} }

// A record's field that is a slot, holding a type it was not bound to,
// prints as its declaration (x : Float); any other as its binding (x = Float).
// A record whose fields are all slots is a type too (typeOf [p = [q = 1.5]]
// is [p : [q : Float]]); reveal gives a field's value, as far as it is known.
export function slotField(record: Extract<Value, { kind: "record" }>, key: string, v: Value,
    reveal: (v: Value) => Value = known, depth = 0): boolean {
    if (record.bound?.has(key)) return false;
    if (v.kind === "type" || v.kind === "functionType") return true;
    return v.kind === "record" && v.v.length > 0 && depth < 8 && v.v.every(([k, x]) => slotField(v, k, reveal(x), reveal, depth + 1));
}
function known(v: Value): Value {
    while ((v.kind === "thunk" || v.kind === "deferred") && v.value) v = v.value;
    return v;
}

export function valueToString(v: Value): string {
    switch (v.kind) {
        // A number shows its value; typeOf shows its type (Int32 5 prints 5).
        case "int": case "float": case "rational": case "complex": return numberText(v);
        case "mutable": return valueToString(v.v);
        case "functionType": return `${v.from.kind === "functionType" ? "(" + typeToString(v.from) + ")" : typeToString(v.from)} -> ${typeToString(v.to)}`;
        case "contract": return `((${valueToString({ kind: "functionType", from: v.from, to: v.to })}) (${valueToString(v.target)}))`;
        case "pointer": return `Pointer 0x${v.bits.toString(16)}`;
        case "type": {
            // Any (_ given to a type) is written _.
            return (v.description ?? (v.name === "$any" && !v.family ? "_" : v.name)) + (v.arguments?.length ? " " + v.arguments.map(typeArgumentText).join(" ") : "");
        }
        case "hashmap": return `[${itemsText([...v.entries.values()].map(([k, x]) => `[${itemsText([valueToString(k), valueToString(x)])}]`))}]`;
        case "rationalRange": return rangeText(v.lo, arithmetic("+", v.lo, v.step), v.hi);
        case "bool": return v.v ? "True" : "False";
        case "string": return stringLiteral(v.v);
        case "char": return charLiteral(v.v);
        case "list": return `[${itemsText(v.v.map(valueToString))}]`;
        case "lazyList":
        case "cons": return "[...]";
        case "deferred": return "...";
        case "floatRange": return rangeText({ kind: "float", v: v.lo }, { kind: "float", v: v.lo + v.step }, v.hi === null ? null : { kind: "float", v: v.hi });
        case "range": {
            if (v.hi === null) return `[${v.lo}${v.step !== 1n ? `,${v.lo + v.step}` : ""}..]`;
            const out: Value[] = [];
            for (let i = v.lo; v.step > 0 ? i <= v.hi : i >= v.hi; i += v.step) out.push(mkInt(i));
            return `[${itemsText(out.map(valueToString))}]`;
        }
        case "record":
            return `[${v.v.map(([k, val]) => fieldSource(k, valueToString(val), slotField(v, k, known(val)))).join(", ")}]`;
        // A named subtype's value is its base's (5 : Count prints 5); a
        // constructor's shows it (UserId 5).
        case "variant": return v.family?.base && v.v.length === 1 ? valueToString(v.v[0]) : v.tag + v.v.map(argumentText).join("");
        case "closure": return functionSource(v);
        case "thunk": return "...";
        case "native": return functionSource(v);
        case "clauseFn": return functionSource(v);
        case "nomatch": return "nomatch";
        // An action is named by its type in messages; print, the REPL and
        // toString refuse to show one (Interpreter.render).
        case "io": return ioTypeText(v);
        // An undecided return shows its value; a >>= or do-block cannot be
        // shown without running it.
        // Undecided: shown fully by the interpreter, which knows the overloads.
        case "pending": return v.step.op === "return" || v.step.op === "throw" ? v.step.op + argumentText(v.step.value) : v.step.op === "call" ? v.step.fn.name + v.step.args.map(argumentText).join("") : "return";
    }
}

// A constructor argument as source writes it: Some (Some 1), Some -1.
export function compoundArgument(v: Value): boolean {
    switch (v.kind) {
        // A named subtype's value shows as its base's (Count 2 is 2).
        case "variant": return v.family?.base && v.v.length === 1 ? compoundArgument(v.v[0]) : v.v.length > 0;
        case "pending": return v.step.op === "return" || v.step.op === "throw";
        case "io": case "closure": case "clauseFn": case "contract": case "functionType": return true;
        case "native": return v.applied.length > 0;
        case "int": case "float": case "rational": case "complex": return /\s/.test(valueToString(v));
        case "type": return !!v.arguments?.length || /\s/.test(v.description ?? "") || !!v.choices && /\s/.test(v.name);
        default: return false;
    }
}
function argumentText(v: Value): string {
    const text = valueToString(v);
    return compoundArgument(v) ? ` (${text})` : ` ${text}`;
}

// An action's type: IO [] for print 1, IO a when its result is not known.
export function ioTypeText(v: Extract<Value, { kind: "io" }>): string {
    const result = typeof v.result === "function" ? v.result() : v.result ?? "a";
    return `IO ${/\s/.test(result) && !/^[[(]/.test(result) ? `(${result})` : result}`;
}

// A range in source form: [lo,next..hi], or [lo,next..] when endless.
function rangeText(lo: Numeric, next: Numeric, hi: Numeric | null): string {
    return `[${itemsText([numberText(lo), `${numberText(next)}..${hi === null ? "" : numberText(hi)}`])}]`;
}

// Environment: a chain of hash maps. Shared mutable object per scope. A
// version continues its parent's scope: a rebinding starts one, so what was
// written before it keeps the scope as it was (see Interpreter.bindNames).
// A tree of scopes' names: a name bound anywhere in it only ever to one
// value, at one of its roots among them, is that value wherever in the tree
// it is looked up, as a walk finds it, so found without one (values). Each
// name has the value every binding of it so far gave (seen), null once two
// differ (a version, a parameter, a local): looked up by walking from then on.
export type Known = { values: Map<string, Value>; seen: Map<string, Value | null> };

export class Env {
    parent: Env | null;
    map: Map<string, Value>;
    version: boolean;
    // A scope's newest version, for env views, which stay live.
    newest?: Env;
    // What the tree of scopes this one is in knows of its names (see Known),
    // shared by the whole tree.
    known?: Known;
    // Whether this scope is a root of its tree (see rootOfTree).
    treeRoot = false;
    // Whether this scope holds a function's parameters, given when it is
    // applied: code joined from outside the function does not rebind them.
    parameters = false;

    constructor(parent: Env | null = null, version = false) {
        this.parent = parent;
        this.map = new Map();
        this.version = version;
        this.known = parent?.known;
    }
    // This scope as a root of its tree: what it binds is visible in all of it
    // (see Known), from what it holds now on.
    rootOfTree(): void {
        this.known ??= { values: new Map(), seen: new Map() };
        this.treeRoot = true;
        for (const [name, v] of this.map) this.bound(name, v);
    }

    // The scope of parameters that binds a name visible here, if one does.
    parameterScope(name: string): Env | undefined {
        for (let e: Env | null = this; e; e = e.parent) if (e.map.has(name)) return e.parameters ? e : undefined;
        return undefined;
    }
    // Whether this scope is scope or inside it.
    within(scope: Env): boolean {
        for (let e: Env | null = this; e; e = e.parent) if (e === scope) return true;
        return false;
    }

    // The scope a version continues: where new names are defined.
    root(): Env {
        let e: Env = this;
        while (e.version && e.parent) e = e.parent;
        return e;
    }

    // The scope's own bindings, each as its latest version has it.
    bindings(): Map<string, Value> {
        const out = new Map<string, Value>();
        for (let e: Env | null = this; e; e = e.parent) {
            for (const [name, value] of e.map) if (!out.has(name)) out.set(name, value);
            if (!e.version) break;
        }
        return out;
    }

    get(name: string): Value | undefined {
        const own = this.map.get(name);
        if (own !== undefined) return own;
        const once = this.known?.values.get(name);
        if (once !== undefined) return once;
        let e: Env | null = this.parent;
        while (e) {
            const value = e.map.get(name);
            if (value !== undefined) return value;
            e = e.parent;
        }
        return undefined;
    }

    setLocal(name: string, v: Value) {
        this.map.set(name, v);
        this.bound(name, v);
    }
    private bound(name: string, v: Value) {
        const known = this.known;
        if (!known) return;
        const before = known.seen.get(name);
        if (before === null) return;
        if (before === undefined) known.seen.set(name, v);
        else if (before !== v) { known.seen.set(name, null); known.values.delete(name); return; }
        if (this.treeRoot) known.values.set(name, v);
    }
    // The scope holding these bindings instead (a session's names restored).
    restore(names: Map<string, Value>): void {
        for (const name of new Set([...this.map.keys(), ...names.keys()])) {
            if (this.map.get(name) !== names.get(name)) { this.known?.values.delete(name); this.known?.seen.set(name, null); }
        }
        this.map = new Map(names);
    }

    // Set in the scope where the variable already exists, else local scope.
    set(name: string, v: Value) {
        // For simplicity (JS-like), assignment operates on the current scope.
        let e: Env | null = this;
        while (e) {
            if (e.map.has(name)) { e.map.set(name, v); e.bound(name, v); return; }
            e = e.parent;
        }
        this.setLocal(name, v);
    }
}


// Render nested type descriptions without constructing data defaults.
// A type as another's argument: List (Option Int), List (a -> b).
function typeArgumentText(v: Value): string {
    const text = typeToString(v);
    return /\s/.test(text) && !/^[[(]/.test(text) ? `(${text})` : text;
}

// A type's text with its variables named in order of appearance, so types
// differing only in variable names read the same: b -> b is a -> a.
export function canonicalTypeText(text: string): string {
    const names = new Map<string, string>();
    return text.replace(/(?<![A-Za-z0-9_'"$.])([a-z][A-Za-z0-9_']*)(?![A-Za-z0-9_']*\s*:)/g, (name) => {
        if (!names.has(name)) { const n = names.size; names.set(name, String.fromCharCode(97 + n % 26) + (n >= 26 ? Math.floor(n / 26) : "")); }
        return names.get(name)!;
    });
}

export function typeToString(v: Value): string {
    if (v.kind === "type") return valueToString({ ...v, inspect: true });
    if (v.kind === "list") return `[${itemsText(v.v.map(typeToString))}]`;
    if (v.kind === "record") return `[${v.v.map(([k, x]) => fieldSource(k, typeToString(x), true)).join(", ")}]`;
    return valueToString(v);
}

// The range [lo, second..hi] of numbers: by second - lo (1, or -1 down to a
// lower hi, without second); Floats if any bound is one, else exact.
export function rangeValue(lo: Real, second: Real | null, hi: Real | null): Extract<Value, { kind: "range" | "floatRange" | "rationalRange" }> {
    const step = second === null ? integer(hi !== null && compareNumbers(hi, lo) < 0 ? -1n : 1n) : arithmetic("-", second, lo) as Real;
    if ([lo, second, hi].some(x => x?.kind === "float")) {
        const start = asFloat(lo), delta = asFloat(step), end = hi === null ? null : asFloat(hi);
        if (!Number.isFinite(start) || !Number.isFinite(delta) || (end !== null && !Number.isFinite(end))) throw new APNError("runtime", "float range bounds and step must be finite");
        return { kind: "floatRange", lo: start, step: delta, hi: end };
    }
    if (lo.kind === "int" && step.kind === "int" && (hi === null || hi.kind === "int")) return { kind: "range", lo: lo.v, step: step.v, hi: hi?.v ?? null };
    return { kind: "rationalRange", lo, step, hi };
}
