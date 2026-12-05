// The translation of a function to its tree of S and K (docs/lambda.md, "The
// translation"), which the tree runner (apn --sk) applies in place of the
// closure. A body is translated through the core: applications, the names a
// lambda binds, lambdas, written lists, and any part that mentions none of
// those names, a leaf the host evaluates in the function's scope. A body with another form
// around a bound name has no tree here, and runs as a closure.

import { coreOf, listExpansion, mentions, type Expr } from "./ast.ts";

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

const DEFINITIONS = new Set(["stmDef", "typeDef", "patDef"]);
const S: Tree = { t: "S" }, K: Tree = { t: "K" };
const app = (f: Tree, a: Tree): Tree => ({ t: "app", f, a });

// x, y -> body as a tree: [x] ([y] ⟦body⟧), each part the checker decided
// something of (elaborates) given to that decision.
export function lambdaTree(params: string[], body: Expr, elaborates: (e: Expr) => boolean = () => false): Tree | undefined {
    const tree = translate(body, new Set(params), elaborates);
    return tree && params.reduceRight((t, x) => abstract(x, t), tree);
}

// ⟦e⟧, the names in bound being the enclosing lambdas' parameters.
function translate(e: Expr, bound: Set<string>, elaborates: (e: Expr) => boolean): Tree | undefined {
    for (;;) {
        // ((e) is e; a block of a definition is a record.)
        if (e.t === "block" && e.style === "(" && e.stmts.length === 1 && !DEFINITIONS.has(e.stmts[0].t)) { e = e.stmts[0]; continue; }
        const expanded = coreOf(e);
        if (!expanded) break;
        e = expanded;
    }
    if (!mentions(e, bound)) return { t: "leaf", expr: e };
    const tree = core(e, bound, elaborates);
    return tree && elaborates(e) ? app({ t: "elaborate", expr: e }, tree) : tree;
}
function core(e: Expr, bound: Set<string>, elaborates: (e: Expr) => boolean): Tree | undefined {
    switch (e.t) {
        case "var": return { t: "name", name: e.name };
        case "app": {
            // (A value given a type is ascribed, not applied: x : T.)
            if (e.types || e.ascribed) return undefined;
            const f = translate(e.f, bound, elaborates), a = translate(e.a, bound, elaborates);
            return f && a && app(f, a);
        }
        // [a, b] is a :: b :: [] (a list of bindings is a record, read as written).
        case "list": return e.v.length && !e.v.some(item => DEFINITIONS.has(item.t)) ? translate(listExpansion(e), bound, elaborates) : undefined;
        case "lambda": {
            const body = translate(e.body, new Set([...bound, ...e.params]), elaborates);
            return body && e.params.reduceRight((t, x) => abstract(x, t), body);
        }
        default: return undefined;
    }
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
