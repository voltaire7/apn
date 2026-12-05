// The translation of a function to its tree of S and K (docs/lambda.md, "The
// translation"), which the tree runner (apn --sk) applies in place of the
// closure. A body is translated through the core: applications, the names a
// lambda binds, lambdas, written lists, clauses and matches (by the pattern
// table), and any part that mentions none of those names, a leaf the host
// evaluates in the function's scope. A body with another form around a bound
// name (a block) has no tree here, and runs as a closure.

import { coreOf, listExpansion, mentions, type CoreMatch, type Expr, type Pattern } from "./ast.ts";

// Whether functions run as their trees (apn --sk) rather than as closures.
export let treeRunner = false;
export function setTreeRunner(on: boolean): void { treeRunner = on; }

export type Tree =
    | { t: "S" } | { t: "K" }
    | { t: "name"; name: string }
    | { t: "leaf"; expr: Expr }
    // What the checker decided of expr's value (its monad, its names), as the
    // host function the run applies to it: Haskell's elaboration.
    | { t: "elaborate"; expr: Expr }
    | { t: "app"; f: Tree; a: Tree };

export type Clause = { params: Pattern[]; body: Expr; guard?: Expr };

// What the tree takes from the run, the functions each a name in the leaves'
// scope (no program can write one).
export type Host = {
    // Whether the checker decided something of e's value (see elaborate).
    elaborates(e: Expr): boolean;
    // The run's test of one pattern, given the values of the names bound before
    // it that it mentions and then the value: whether the value fits it, the
    // names it binds there, and each one's value.
    test(p: Pattern, before: string[]): { fits: string; names: string[]; binds: (name: string) => string };
    // The match e writes in place (the prelude's ~ given written alternatives).
    match(e: Expr): CoreMatch | undefined;
    // The run's order of trying clauses, given the arguments and then the
    // clauses, each a function of the clauses after it: the first given the
    // rest, the last given the failure (no clause fits).
    tries(clauses: Clause[], failure: string): string;
    // Whether a name is bound where the function was written (a block's
    // definition of it is then a new version, not a recursion).
    visible(name: string): boolean;
    // The fixed point (fix f is f (fix f)), a cycle the host ties.
    fix(): string;
};

const DEFINITIONS = new Set(["stmDef", "typeDef", "patDef"]);
const S: Tree = { t: "S" }, K: Tree = { t: "K" };
const app = (f: Tree, a: Tree): Tree => ({ t: "app", f, a });

// A function's clauses as a tree (lambda.md, "Patterns").
export function clausesTree(clauses: Clause[], arity: number, failure: string, host: Host): Tree | undefined {
    return translate(clausesCode(clauses, arity, failure, host), new Set(), host, true);
}
// x, y -> body as a tree, read without the run (lambda.md's table).
const unhosted: Host = {
    elaborates: () => false, match: () => undefined,
    test: () => { throw new Error("a pattern's test is the run's"); }, tries: () => { throw new Error("a clause's order is the run's"); },
    visible: () => false, fix: () => "fix",
};
export function lambdaTree(params: string[], body: Expr): Tree | undefined {
    return clausesTree([{ params: params.map(name => ({ p: "var", name })), body }], params.length, "", unhosted);
}

// ⟦e⟧, the names in bound being the enclosing lambdas' parameters. (The
// outermost function is translated even though it mentions no bound name.)
function translate(e: Expr, bound: Set<string>, host: Host, outermost = false): Tree | undefined {
    for (;;) {
        // ((e) is e; a block of a definition is a record.)
        if (e.t === "block" && e.style === "(" && e.stmts.length === 1 && !DEFINITIONS.has(e.stmts[0].t)) { e = e.stmts[0]; continue; }
        const expanded = coreOf(e);
        if (!expanded) break;
        e = expanded;
    }
    if (!outermost && !mentions(e, bound)) return { t: "leaf", expr: e };
    const tree = core(e, bound, host);
    return tree && host.elaborates(e) ? app({ t: "elaborate", expr: e }, tree) : tree;
}
function core(e: Expr, bound: Set<string>, host: Host): Tree | undefined {
    switch (e.t) {
        case "var": return { t: "name", name: e.name };
        case "app": {
            // (A value given a type is ascribed, not applied: x : T.)
            if (e.types || e.ascribed) return undefined;
            const match = host.match(e);
            if (match) return translate({ t: "app", f: clausesCode(match.alternatives, 1, "non-exhaustive match: no alternative fits this value", host), a: match.value }, bound, host);
            const f = translate(e.f, bound, host), a = translate(e.a, bound, host);
            return f && a && app(f, a);
        }
        // [a, b] is a :: b :: [] (a list of bindings is a record, read as written).
        case "list": return e.v.length && !e.v.some(item => DEFINITIONS.has(item.t)) ? translate(listExpansion(e), bound, host) : undefined;
        case "lambda": {
            const body = translate(e.body, new Set([...bound, ...e.params]), host);
            return body && e.params.reduceRight((t, x) => abstract(x, t), body);
        }
        case "patternLambda": return translate(clausesCode([e], e.params.length, "no clause of '<lambda>' matches the given arguments", host), bound, host);
        case "block": {
            const code = blockCode(e, bound, host);
            return code && translate(code, bound, host);
        }
        default: return undefined;
    }
}

// Clauses as one lambda over a fresh name per parameter, whose body gives the
// arguments and the clauses (see attempt) to the run's order of trying them.
let fresh = 0;
const named = (name: string): Expr => ({ t: "var", name });
const lambda = (params: string[], body: Expr): Expr => ({ t: "lambda", params, body });
function clausesCode(clauses: Clause[], arity: number, failure: string, host: Host): Expr {
    // (One clause of names is the lambda itself: only a pattern is tested.)
    const [only] = clauses;
    if (clauses.length === 1 && !only.guard && only.params.every(p => p.p === "var")) return lambda(only.params.map(p => (p as { name: string }).name), only.body);
    const values = Array.from({ length: arity }, () => `$v${fresh++}`);
    const given: Expr[] = [...values.map(named), { t: "list", v: clauses.map(clause => attempt(clause, values, host)) }];
    const tries = given.reduce<Expr>((f, a) => ({ t: "app", f, a }), named(host.tries(clauses, failure)));
    return lambda(values, tries);
}
// A clause given next, the clauses after it: each pattern on its value in
// turn, then its guard, then its body. A name is bound, _ takes anything, and
// any other pattern is the run's test of it, binding its names from the value
// (and the names before it that it mentions).
function attempt(clause: Clause, values: string[], host: Host): Expr {
    const next = `$next${fresh++}`;
    const body: Expr = clause.guard ? { t: "ternary", cond: clause.guard, then: clause.body, els: named(next) } : clause.body;
    const bound: string[] = [];
    const steps = clause.params.map((p, i): (within: Expr) => Expr => {
        const value = named(values[i]);
        if (p.p === "var") { bound.push(p.name); return within => ({ t: "app", f: lambda([p.name], within), a: value }); }
        if (p.p === "wildcard") return within => within;
        const before = bound.filter(x => mentions(p, new Set([x])));
        const { fits, names, binds } = host.test(p, before);
        bound.push(...names);
        const given = (f: string): Expr => [...before, values[i]].reduce<Expr>((g, x) => ({ t: "app", f: g, a: named(x) }), named(f));
        return within => ({ t: "ternary", cond: given(fits), els: named(next),
            then: names.reduceRight<Expr>((inner, x) => ({ t: "app", f: lambda([x], inner), a: given(binds(x)) }), within) });
    });
    return lambda([next], steps.reduceRight((within, step) => step(within), body));
}

// A block of definitions and then its value as lambdas (lambda.md,
// "Bindings"): its names are bound for the whole block, so each definition and
// the value are lambdas over all of them, given the parts of one fixed point:
// { f = ef; g = eg; body } is
// (t -> (f, g -> body) (t 0) (t 1)) (fix (r -> [(f, g -> ef) (r 0) (r 1), ...])).
// A block with anything else (an action, a pattern binding, a type), or that
// defines again a name bound outside it (a new version of it), has none here.
function blockCode(e: Extract<Expr, { t: "block" }>, bound: Set<string>, host: Host): Expr | undefined {
    const body = e.stmts[e.stmts.length - 1], defs = e.stmts.slice(0, -1);
    if (!body || DEFINITIONS.has(body.t) || !defs.length || !defs.every(d => d.t === "stmDef")) return undefined;
    // (A function's clauses join, wherever in the block they are written.)
    const clauses = new Map<string, Clause[]>();
    for (const d of defs as Extract<Expr, { t: "stmDef" }>[]) clauses.set(d.name, [...clauses.get(d.name) ?? [], ...d.clauses]);
    const names = [...clauses.keys()];
    if (names.some(name => bound.has(name) || host.visible(name))) return undefined;
    const values = names.map((name): Expr | undefined => {
        const [first, ...rest] = clauses.get(name)!;
        if (first.params.length) return rest.every(c => c.params.length === first.params.length)
            ? clausesCode([first, ...rest], first.params.length, `no clause of '${name}' matches the given arguments`, host) : undefined;
        return rest.length ? undefined : first.body;
    });
    if (!values.every(Boolean)) return undefined;
    const t = `$t${fresh++}`, r = `$r${fresh++}`;
    const given = (f: Expr, record: string): Expr => names.reduce<Expr>((g, _, n) => ({ t: "app", f: g, a: { t: "app", f: named(record), a: { t: "int", v: BigInt(n) } } }), f);
    const parts: Expr = { t: "list", v: values.map(value => given(lambda(names, value!), r)) };
    const fixed: Expr = { t: "app", f: named(host.fix()), a: lambda([r], parts) };
    return { t: "app", f: lambda([t], given(lambda(names, body), t)), a: fixed };
}

// [x] t: x taken out of t by the three rules, tried in order.
function abstract(x: string, t: Tree): Tree {
    if (t.t === "name" && t.name === x) return app(app(S, K), K);
    if (!has(t, x)) return app(K, t);
    return t.t === "app" ? app(app(S, abstract(x, t.f)), abstract(x, t.a)) : t;
}

function has(t: Tree, x: string): boolean {
    return t.t === "name" ? t.name === x : t.t === "app" && (has(t.f, x) || has(t.a, x));
}
