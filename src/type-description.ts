import { boolSelection, coreOf, type Expr, matchedClauses, operands, type Operands, type Pattern, rangeBounds } from "./ast.ts";
import { type Env, type Value, type VariantFamily, typeToString } from "./types.ts";
import { numericType, NUMERIC_TYPES } from "./type-system.ts";
import { builtinSignature } from "./type-checker.ts";
import { parse } from "./parser.ts";
import { itemsText } from "./separators.ts";

// A builtin's signature as the checker writes it, read as a written type.
const signatureExprs = new Map<string, Expr | undefined>();
function signatureExpr(name: string): Expr | undefined {
    if (!signatureExprs.has(name)) {
        const written = builtinSignature(name), program = written ? parse(written) : [];
        signatureExprs.set(name, program[0]?.t === "expr" ? program[0].value : undefined);
    }
    return signatureExprs.get(name);
}

// Bounded, non-evaluating inference for display, not an enforced static type system.
// Variable identity preserves relationships; links accumulate application/pattern constraints.
type Shape =
    | { tag: "var"; link?: Shape }
    | { tag: "name"; name: string; args: Shape[] }
    | { tag: "arrow"; from: Shape; to: Shape }
    // items: a list of exactly these, [Int,String] ([] none); endless: of
    // infinitely many elements, [Int..]; otherwise any
    // number of element.
    | { tag: "list"; element: Shape; items?: Shape[]; endless?: boolean }
    | { tag: "union"; choices: Shape[] }
    // A type constructor not known yet applied to a type: map's f a. Once
    // known, f is a name holding the type's other parameters (Result _ e).
    | { tag: "apply"; head: Shape; args: Shape[] };
const fresh = (): Shape => ({ tag: "var" });
const named = (name: string, args: Shape[] = []): Shape => ({ tag: "name", name, args });
const arrow = (from: Shape, to: Shape): Shape => ({ tag: "arrow", from, to });
const list = (element: Shape): Shape => ({ tag: "list", element });
// A list's element: one type every item has, where any number is taken.
const elementOf = (t: Extract<Shape, { tag: "list" }>): Shape => t.items ? t.items.reduce(unify, fresh()) : t.element;
// A known constructor applied to its first parameters: List x, Result x e.
const applied = (head: Extract<Shape, { tag: "name" }>, args: Shape[]): Shape =>
    head.name === "List" && !head.args.length && args.length === 1 ? list(args[0]) : named(head.name, [...args, ...head.args]);
function resolve(t: Shape): Shape {
    return t.tag === "var" && t.link ? resolve(t.link) : t;
}
function occurs(v: Shape, t: Shape): boolean {
    t = resolve(t);
    if (v === t) return true;
    switch (t.tag) {
        case "arrow": return occurs(v, t.from) || occurs(v, t.to);
        case "list": return t.items ? t.items.some(a => occurs(v, a)) : occurs(v, t.element);
        case "name": return t.args.some(a => occurs(v, a));
        case "union": return t.choices.some(a => occurs(v, a));
        case "apply": return occurs(v, t.head) || t.args.some(a => occurs(v, a));
        default: return false;
    }
}
function unify(a: Shape, b: Shape): Shape {
    a = resolve(a); b = resolve(b);
    if (a === b) return a;
    if (a.tag === "var") {
        // APN permits self-application. Do not create an infinite type graph.
        if (!occurs(a, b)) a.link = b;
        return a;
    }
    if (b.tag === "var") return unify(b, a);
    // f x against a known type maps its first parameter: List x, Option x,
    // Result x e (f is then Result _ e).
    if (a.tag !== "apply" && b.tag === "apply") return unify(b, a);
    if (a.tag === "apply") {
        const n = a.args.length;
        if (b.tag === "apply" && b.args.length === n) { unify(a.head, b.head); a.args.forEach((x, i) => unify(x, b.args[i])); return a; }
        if (b.tag === "list" && n === 1) { unify(a.head, named("List")); unify(a.args[0], elementOf(b)); return b; }
        if (b.tag === "name" && b.args.length >= n) { unify(a.head, named(b.name, b.args.slice(n))); a.args.forEach((x, i) => unify(x, b.args[i])); return b; }
        const head = resolve(a.head);
        if (head.tag === "name") return unify(applied(head, a.args), b);
        return { tag: "union", choices: [a, b] };
    }
    // A union takes each choice once: a choice of the same shape unifies with it.
    if (a.tag === "union" || b.tag === "union") {
        const choices = a.tag === "union" ? [...a.choices] : [a];
        for (const choice of b.tag === "union" ? b.choices : [b]) {
            const c = resolve(choice);
            const same = choices.findIndex(x => { const y = resolve(x); return y.tag === c.tag && (y.tag !== "name" || c.tag === "name" && y.name === c.name && y.args.length === c.args.length); });
            if (same >= 0) choices[same] = unify(choices[same], c); else choices.push(c);
        }
        return choices.length === 1 ? choices[0] : { tag: "union", choices };
    }
    if (a.tag === "arrow" && b.tag === "arrow") return arrow(unify(a.from, b.from), unify(a.to, b.to));
    if (a.tag === "list" && b.tag === "list") {
        if (a.items && b.items && a.items.length === b.items.length) return { tag: "list", element: fresh(), items: a.items.map((x, n) => unify(x, b.items![n])) };
        if (a.endless && b.endless) return { tag: "list", element: unify(a.element, b.element), endless: true };
        return list(unify(elementOf(a), elementOf(b)));
    }
    if (a.tag === "name" && b.tag === "name" && a.name === b.name && a.args.length === b.args.length) {
        return named(a.name, a.args.map((x, i) => unify(x, b.args[i])));
    }
    return { tag: "union", choices: [a, b] };
}

// A list's element type, as (List a) xs binds a: one every item has.
export function describeElementType(value: Value): string { return describeType(value, true); }
// The name of the type a binding holds, as far as known without running it:
// its value, or the type its definition names (t = Int is Int).
function heldType(v: Value | undefined): string | undefined {
    if (v?.kind === "thunk") return v.value ? heldType(v.value) : v.body.t === "var" && /^[A-Z]/.test(v.body.name) ? v.body.name : undefined;
    return v?.kind === "type" && !v.variable ? v.name : undefined;
}
export function describeType(value: Value, element = false): string {
    let budget = 1024;
    const active = new Map<Value, Shape>();
    const join = (ts: Shape[]) => ts.reduce(unify, fresh());
    const sequence = (ts: Shape[]): Shape => ({ tag: "list", element: fresh(), items: ts });
    const endless = (element: Shape): Shape => ({ tag: "list", element, endless: true });
    const ranged = (element: Shape, hi: unknown): Shape => hi === null ? endless(element) : list(element);
    // x :: xs onto a list of known items is one item longer; onto any other
    // list a different element makes a mixed list, as in a literal.
    const cons = (head: Shape, tail: Shape): Shape => {
        const t = resolve(tail);
        if (t.tag === "list" && t.endless) return endless(unify(head, t.element));
        return t.tag === "list" && t.items ? sequence([head, ...t.items]) : unify(list(head), tail);
    };
    // A written type: a lowercase name not given is a type variable, the
    // same wherever it appears; a lambda is the function type it spells out.
    function declared(e: Expr, parameters: Map<string, Shape>): Shape {
        if (e.t === "block" && e.stmts.length === 1) return declared(e.stmts[0], parameters);
        if (e.t === "var") {
            if (!parameters.has(e.name) && /^[a-z]/.test(e.name)) parameters.set(e.name, fresh());
            return parameters.get(e.name) ?? named(e.name);
        }
        // [] written as a type is the empty list's (IO [] yields it).
        if (e.t === "list" && !e.v.length) return named("[]");
        if (e.t === "list") return sequence(e.v.map(x => declared(x, parameters)));
        if (e.t === "lambda" || e.t === "patternLambda") {
            const written = (p: Pattern): Shape => p.p === "var" ? declared({ t: "var", name: p.name }, parameters)
                : p.p === "constr" ? named(p.tag, p.args.map(written))
                : p.p === "list" ? sequence(p.v.map(written))
                : p.p === "schema" ? schema(p)
                // (x : t): a parameter x of the type t.
                : p.p === "typeBind" ? declared({ t: "var", name: p.name }, parameters) : fresh();
            // ((f a) e), or (f a e): f a's type applied to e as well, as f e
            // is f's applied to e.
            const schema = (p: Extract<Pattern, { p: "schema" }>): Shape => {
                const type = declared(p.type, parameters);
                if (type.tag === "apply" && p.value.p === "var") return { tag: "apply", head: type.head, args: [...type.args, written(p.value)] };
                return p.type.t === "var" && /^[a-z]/.test(p.type.name) ? { tag: "apply", head: type, args: [written(p.value)] } : type;
            };
            const inputs = e.t === "lambda" ? e.params.map(name => declared({ t: "var", name }, parameters)) : e.params.map(written);
            return inputs.reduceRight((to: Shape, from) => arrow(from, to), declared(e.body, parameters));
        }
        if (e.t === "app") {
            const f = declared(e.f, parameters);
            if (f.tag === "var") return { tag: "apply", head: f, args: [declared(e.a, parameters)] };
            if (f.tag === "apply") return { ...f, args: [...f.args, declared(e.a, parameters)] };
            return f.tag === "name" ? named(f.name, [...f.args, declared(e.a, parameters)]) : fresh();
        }
        return fresh();
    }
    function constructor(family: VariantFamily, tag: string): { result: Shape; fields: Shape[] } {
        const args = (family.parameters ?? []).map(fresh);
        const parameters = new Map((family.parameters ?? []).map((p, i) => [p, args[i]]));
        return { result: named(family.name, args), fields: (family.fields?.get(tag) ?? []).map(e => declared(e, parameters)) };
    }
    function pattern(p: Pattern, env: Env, locals: Map<string, Shape>, expected = fresh()): Shape {
        let result: Shape;
        switch (p.p) {
            case "as":
                pattern(p.left, env, locals, expected);
                pattern(p.right, env, locals, expected);
                return expected;
            case "var":
                if (locals.has(p.name)) unify(expected, locals.get(p.name)!);
                locals.set(p.name, expected); return expected;
            case "wildcard": return expected;
            case "int": case "range": result = named("Int"); break;
            case "bool": result = named("Bool"); break;
            case "string": result = named("String"); break;
            case "char": result = named("Char"); break;
            case "float": result = named("Float"); break;
            case "schema": {
                // Headed by a free name (t1 1 t2), it takes a type apart: a Type.
                let head = p.type;
                while (head.t === "app") head = head.f;
                if (head.t === "var" && /^[a-z]/.test(head.name) && env.get(head.name) === undefined) {
                    locals.set(head.name, named("Type"));
                    for (let e = p.type; e.t === "app"; e = e.f) if (e.a.t === "var") pattern({ p: "var", name: e.a.name }, env, locals);
                    pattern(p.value, env, locals);
                    result = named("Type");
                    break;
                }
                result = declared(p.type, new Map()); pattern(p.value, env, locals, result); break;
            }
            case "constr": {
                const ctor = env.get(p.tag);
                const family = ctor && (ctor.kind === "native" || ctor.kind === "variant" || ctor.kind === "type") ? ctor.family : undefined;
                // (Vect n a) takes a type value apart.
                if (p.tag === "Vect" && p.args.length === 2) {
                    result = named("Type");
                    pattern(p.args[0], env, locals, named("Int"));
                    pattern(p.args[1], env, locals, named("Type"));
                } else if (p.tag === "Vect" && p.args.length === 3) {
                    const element = fresh();
                    result = list(element);
                    pattern(p.args[0], env, locals, named("Int"));
                    pattern(p.args[1], env, locals, named("Type"));
                    pattern(p.args[2], env, locals, result);
                } else if (family) {
                    const c = constructor(family, p.tag);
                    result = c.result;
                    p.args.forEach((a, i) => pattern(a, env, locals, c.fields[i] ?? fresh()));
                } else {
                    // A typed pattern binds a value of its type ((x : UInt8) a
                    // UInt8); a lowercase name holds a type as it is (t = Int).
                    result = named(heldType(env.get(p.tag)) ?? p.tag);
                    p.args.forEach(a => pattern(a, env, locals, result));
                }
                break;
            }
            case "typeBind": locals.set(p.name, named("Type")); return pattern(p.value, env, locals, expected);
            case "list": result = sequence(p.v.map(x => pattern(x, env, locals))); break;
            case "cons": {
                const element = fresh(); result = list(element);
                pattern(p.head, env, locals, element); pattern(p.tail, env, locals, result); break;
            }
            case "recPat": p.v.forEach(([, name]) => locals.set(name, fresh())); result = named("Record"); break;
            case "guarded": return pattern(p.value, env, locals, expected);
        }
        return unify(expected, result);
    }
    // A function's clauses: one whose body matches its parameters
    // (x -> y -> [x, y] ~ alternatives) is the alternatives as clauses.
    function clauses(written: { params: Pattern[]; body: Expr }[], env: Env, applied: Value[] = []): Shape {
        const match = env.get("~"), builtin = match?.kind === "native" && match.name === "intrinsics.match";
        return join(written.flatMap(c => {
            let { params, body } = c;
            for (; body.t === "lambda"; body = body.body) params = [...params, ...body.params.map(name => ({ p: "var", name }) as Pattern)];
            return matchedClauses(params, body, builtin) ?? [c];
        }).map(c => fn(c.params, c.body, env, applied)));
    }
    function fn(params: Pattern[], body: Expr, env: Env, applied: Value[] = [], outer = new Map<string, Shape>()): Shape {
        const locals = new Map(outer);
        // Parameters shadow captured names, while repeated names within patterns share a type.
        const bindings = new Map<string, Shape>();
        const inputs = params.map((p, i) => pattern(p, env, bindings, i < applied.length ? inspect(applied[i]) : fresh()));
        for (const [name, t] of bindings) locals.set(name, t);
        let result = expr(body, env, locals);
        for (let i = inputs.length - 1; i >= applied.length; i--) result = arrow(inputs[i], result);
        return params.length ? result : arrow(named("[]"), result);
    }
    function apply(f: Shape, argument: Shape): Shape {
        f = resolve(f);
        if (f.tag === "arrow") { unify(f.from, argument); return f.to; }
        const result = fresh();
        if (f.tag === "var") unify(f, arrow(argument, result));
        return result;
    }
    // An operator given its operands, a op b or (op) a b.
    function operator({ op, l: left, r: right }: Operands, env: Env, locals: Map<string, Shape>): Shape {
        if (["==", "!=", "<", ">", "<=", ">=", "&&", "||"].includes(op)) return named("Bool");
        const l = expr(left, env, locals), r = expr(right, env, locals);
        if (op === "::") return cons(l, r);
        if (op === "$") return apply(l, r);
        if (op === "\\") {
            const input = fresh(); return arrow(input, apply(l, apply(r, input)));
        }
        // The monad operators have one type, whatever instances they have.
        if ([">>=", ">>", "<*>", "<$>", "=<<"].includes(op) && env.get(op)) return apply(apply(inspect(env.get(op)!), l), r);
        const a = resolve(l), b = resolve(r);
        if (["+", "-", "*"].includes(op) && a.tag === "name" && b.tag === "name" && NUMERIC_TYPES.includes(a.name) && NUMERIC_TYPES.includes(b.name)) {
            if (a.name === b.name) return a;
            // An integer literal takes the other operand's type, as at runtime (k + 1).
            if (right.t === "int") return a;
            if (left.t === "int") return b;
        }
        // The remaining overloaded operators have no single sound static rule.
        return fresh();
    }
    function expr(e: Expr, env: Env, locals = new Map<string, Shape>()): Shape {
        if (--budget < 0) return fresh();
        const core = coreOf(e);
        if (core) return expr(core, env, locals);
        // A match on a Bool (c ? a : b): its value's type is typed too (p x in
        // p x ? a : b makes p a function), and its alternatives share one.
        const selection = boolSelection(e);
        if (selection) { expr(selection.value, env, locals); return selection.alternatives.map(a => expr(a.body, env, locals)).reduce(unify); }
        switch (e.t) {
            case "numeric": return named(numericType(e.v));
            case "int": case "float": case "bool": case "string": case "char":
                return named({ int: "Int", float: "Float", bool: "Bool", string: "String", char: "Char" }[e.t]);
            case "var": return locals.get(e.name) ?? (env.get(e.name) ? inspect(env.get(e.name)!) : fresh());
            case "list": return sequence(e.v.map(x => expr(x, env, locals)));
            case "record": return named("Record");
            case "lambda": return fn(e.params.map(name => ({ p: "var", name })), e.body, env, [], locals);
            case "patternLambda": return fn(e.params, e.body, env, [], locals);
            case "app": {
                const given = operands(e);
                if (given && !locals.has(given.op)) return operator(given, env, locals);
                // A range ([a..] is enumFrom a): endless without an upper bound,
                // [1..] being [Int..] and [Int..] [Type..].
                const bounds = rangeBounds(e);
                if (bounds) return ranged(expr(bounds.lo, env, locals), bounds.hi);
                if (e.f.t === "var" && !locals.has(e.f.name)) {
                    const v = env.get(e.f.name);
                    if (v?.kind === "type") return named(v.name);
                }
                return apply(expr(e.f, env, locals), expr(e.a, env, locals));
            }
            case "block": {
                const scope = new Map(locals);
                let result = named("[]");
                for (const s of e.stmts) {
                    if (s.t === "stmDef") {
                        scope.set(s.name, join(s.clauses.map(c => c.params.length ? fn(c.params, c.body, env, [], scope) : expr(c.body, env, scope))));
                        result = named("[]");
                    } else if (s.t === "patDef") {
                        const bindings = new Map<string, Shape>();
                        pattern(s.pattern, env, bindings, expr(s.value, env, scope));
                        for (const [name, t] of bindings) scope.set(name, t);
                        result = named("[]");
                    } else result = expr(s, env, scope);
                }
                return result;
            }
            default: return fresh();
        }
    }
    function inspect(v: Value): Shape {
        if (--budget < 0) return fresh();
        if (active.has(v)) return active.get(v)!;
        const pending = fresh(); active.set(v, pending);
        try {
            const result = inspectValue(v);
            unify(pending, result);
            return result;
        } finally { active.delete(v); }
    }
    function inspectValue(v: Value): Shape {
        switch (v.kind) {
            case "int": case "float": case "rational": case "complex": return named(numericType(v));
            case "type": case "functionType": return named("Type");
            case "thunk": return v.value ? inspect(v.value) : expr(v.body, v.env!);
            case "deferred": return v.value ? inspect(v.value) : v.describes ? inspect(v.describes) : fresh();
            case "lazyList": return v.value ? inspect(v.value) : sequence(v.exprs.map(e => expr(e, v.env)));
            case "list": return sequence(v.v.map(inspect));
            case "range": return ranged(named("Int"), v.hi);
            case "floatRange": return ranged(named("Float"), v.hi);
            case "rationalRange": return ranged(named("Fraction"), v.hi);
            case "cons": {
                // A list that is its own tail ([Int..], xs = 1 :: xs) is endless.
                const head = inspect(v.head), tail = inspect(v.tail);
                return tail === active.get(v) ? endless(head) : cons(head, tail);
            }
            case "contract": return arrow(named(typeToString(v.from)), named(typeToString(v.to)));
            case "closure": return v.env ? clauses([{ params: v.params.map(name => ({ p: "var", name })), body: v.body }], v.env) : inspect(v.mutableValue!);
            case "clauseFn": return clauses(v.clauses, v.env, v.applied);
            case "native": {
                const a = fresh(), b = fresh();
                let result: Shape;
                if (v.family && v.tag) {
                    const c = constructor(v.family, v.tag);
                    result = c.fields.reduceRight((result, input) => arrow(input, result), c.result);
                } else {
                    // The checker's signature; the few it types as intrinsics
                    // (map over any functor, length of anything) are written here.
                    const written = signatureExpr(v.name);
                    // f a: a type holding an a, the monad or functor (Option a, List a).
                    const f = fresh(), held = (x: Shape): Shape => ({ tag: "apply", head: f, args: [x] });
                    const intrinsics: Record<string, Shape> = {
                        map: arrow(arrow(a, b), arrow(held(a), held(b))),
                        "intrinsics.bind": arrow(held(a), arrow(arrow(a, held(b)), held(b))),
                        "intrinsics.ap": arrow(held(arrow(a, b)), arrow(held(a), held(b))),
                        "intrinsics.return": arrow(a, held(a)),
                        "intrinsics.throw": arrow(a, held(b)),
                        length: arrow(a, named("Int")),
                        fail: arrow(named("String"), a),
                    };
                    result = written ? declared(written, new Map()) : intrinsics[v.name] ?? Array.from({ length: v.arity }, fresh).reduceRight((result, input) => arrow(input, result), fresh());
                }
                for (const arg of v.applied) result = apply(result, inspect(arg));
                return v.arity ? result : arrow(named("[]"), result);
            }
            case "variant": return v.family ? constructor(v.family, v.tag).result : named("Variant");
            // An undecided value (return x, empty) is in whatever monad its context names.
            case "pending": return fresh();
            default: return named({ bool: "Bool", string: "String", char: "Char", record: "Record", mutable: "Mutable", pointer: "Pointer", hashmap: "HashMap", nomatch: "a", io: "IO" }[v.kind]);
        }
    }
    // A variable applied to types (map's f a) is named f, g, ...; the others
    // a, b, ... in order, skipping those names.
    const names = new Map<Shape, string>(), heads = new Set<Shape>(), seen = new Set<Shape>();
    const letter = (n: number) => String.fromCharCode(97 + n % 26) + (n >= 26 ? Math.floor(n / 26) : "");
    function findHeads(t: Shape): void {
        t = resolve(t);
        if (seen.has(t)) return;
        seen.add(t);
        if (t.tag === "apply") {
            const head = resolve(t.head);
            if (head.tag === "var" && !names.has(head)) { names.set(head, letter(5 + heads.size)); heads.add(head); }
            [t.head, ...t.args].forEach(findHeads);
        } else if (t.tag === "arrow") { findHeads(t.from); findHeads(t.to); }
        else if (t.tag === "list") (t.items ?? [t.element]).forEach(findHeads);
        else if (t.tag === "name") t.args.forEach(findHeads);
        else if (t.tag === "union") t.choices.forEach(findHeads);
    }
    let count = 0;
    function show(t: Shape, precedence = 0): string {
        t = resolve(t);
        switch (t.tag) {
            case "var": {
                if (!names.has(t)) {
                    const taken = new Set(names.values());
                    while (taken.has(letter(count))) count++;
                    names.set(t, letter(count++));
                }
                return names.get(t)!;
            }
            // [Int,Float] is a positional type; a list of any length is List Int.
            case "list": {
                if (t.items) return `[${itemsText(t.items.map(x => show(x)))}]`;
                if (t.endless) return `[${resolve(t.element).tag === "union" ? `(${show(t.element)})` : show(t.element)}..]`;
                const text = `List ${show(t.element, 2)}`;
                return precedence > 1 ? `(${text})` : text;
            }
            case "name": {
                const text = t.name + t.args.map(a => " " + show(a, 2)).join("");
                return t.args.length && precedence > 1 ? `(${text})` : text;
            }
            case "arrow": { const text = `${show(t.from, 1)} -> ${show(t.to)}`; return precedence > 0 ? `(${text})` : text; }
            case "apply": {
                const head = resolve(t.head);
                if (head.tag === "name") return show(applied(head, t.args), precedence);
                const text = `${show(head, 2)} ${t.args.map(x => show(x, 2)).join(" ")}`;
                return precedence > 1 ? `(${text})` : text;
            }
            case "union": {
                const text = [...new Set(t.choices.flatMap(c => resolve(c).tag === "union" ? (resolve(c) as Extract<Shape, { tag: "union" }>).choices.map(x => show(x)) : [show(c)]))].join(" | ");
                return precedence > 1 ? `(${text})` : text;
            }
        }
    }
    let shape = inspect(value);
    if (element) { const t = resolve(shape); shape = t.tag === "list" ? elementOf(t) : fresh(); }
    findHeads(shape);
    return show(shape);
}
