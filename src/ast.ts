import type { Numeric, Real } from "./numbers.ts";
import type { DefClause } from "./types.ts";
import { APNError, missingTypeParameters } from "./errors.ts";
import { OPERATOR_CHARS } from "./lexer.ts";

// ---------------- AST ----------------

// A binary operator's name: a built-in one (+, ==, :, ...) or one a program
// defines; its meaning and fixity come from the prelude or a definition.
export type BinOp = string;

export type UnOp = "neg" | "not";


export type Expr =
    // lo null: [..], the list type of anything.
    | { t: "range"; lo: Expr; second: Expr | null; hi: Expr | null }
    | { t: "numeric"; v: Numeric }
    | { t: "int"; v: bigint }
    | { t: "float"; v: number }
    | { t: "bool"; v: boolean }
    | { t: "string"; v: string }
    | { t: "char"; v: string }
    | { t: "placeholder" }
    | { t: "var"; name: string }
    // reassociate: a chain holding an operator of a fixity its file cannot
    // see, regrouped where it runs (see parser.ts reassociate).
    | { t: "binop"; op: BinOp; l: Expr; r: Expr; reassociate?: true }
    | { t: "unop"; op: UnOp; e: Expr }
    // ascribed: e : T as the parser expands it, the one application of a type to a value.
    // types: a | or & written where a type is expected (see typeOperators).
    // field: v.x as fieldExpansion makes it, v given its key.
    | { t: "app"; f: Expr; a: Expr; ascribed?: true; types?: true; field?: true }
    | { t: "patternLambda"; params: Pattern[]; body: Expr; guard?: Expr }
    | { t: "lambda"; params: string[]; body: Expr }
    | { t: "ternary"; cond: Expr; then: Expr; els: Expr }
    | { t: "list"; v: Expr[]; types?: true }
    // items: a record written as a list literal keeps its items as code;
    // declared: its fields written with their type (x : T, x : T = v).
    | { t: "record"; v: Array<[string, Expr]>; items?: Expr[]; declared?: string[] }
    | { t: "recordAccess"; rec: Expr; field: string; argument?: Expr; scoped?: boolean }
    | { t: "pluck"; rec: Expr; entries: Array<string | [string, string]>; values?: Expr; quoted?: boolean }
    | { t: "setItem"; rec: Expr; index: Expr; value: Expr }
    | { t: "setFields"; rec: Expr; entries: string[]; value: Expr; path?: string[]; aliases?: string[] }
    | { t: "pipe"; x: Expr; f: Expr }
    | { t: "block"; stmts: Expr[]; style?: "(" | "{" }
    | { t: "stmDef"; name: string; clauses: { params: Pattern[]; body: Expr }[] }
    // A type declared in a block, as at the top level (Color = Red | Green).
    | { t: "typeDef"; def: DataDef }
    | { t: "patDef"; pattern: Pattern; value: Expr; eager?: boolean; update?: { name: string; value: Expr; error?: string } };

export type Pattern =
    | { p: "as"; left: Pattern; right: Pattern; written?: Pattern }
    | { p: "schema"; type: Expr; value: Pattern; written?: Pattern }
    | { p: "wildcard" }
    | { p: "var"; name: string }
    | { p: "int"; v: bigint }
    | { p: "bool"; v: boolean }
    | { p: "string"; v: string }
    | { p: "char"; v: string }
    | { p: "float"; v: number }
    | { p: "list"; v: Pattern[] }
    // An infix constructor pattern: head :: tail, or head op tail for an operator
    // starting with ':' (op, when not ::), matching the constructor op names.
    | { p: "cons"; head: Pattern; tail: Pattern; op?: string }
    | { p: "typeBind"; name: string; value: Pattern }
    // typed: a type's pattern the parser made from (p : T), the one way to write it.
    | { p: "constr"; tag: string; args: Pattern[]; typed?: true; head?: true }
    | { p: "recPat"; v: Array<[string, string]> }
    // (p | g): p, where g holds of what p binds; the parser lifts it into its
    // clause's guard (see liftGuards), so nothing past the parser sees one.
    | { p: "guarded"; value: Pattern; guard: Expr }
    | { p: "range"; lo: bigint; hi: bigint };

// A variant's result is the type it makes when not the family's own (an
// indexed family: Cons a (Vec k a) -> Vec (Succ k) a). Its logic, if any, is the
// clauses applying it runs: its rules written before it (Add x Zero = x), then
// the clause declaring it (Percent (Float x) = x > 100 ? Percent 100.0 : _),
// whose _ is already the raw value, intrinsics.tag owner Percent [x].
export interface ConstructorLogic { clauses: DefClause[]; owner: { t: "var"; name: string } }
// extends: constructors declared into a type by name (Square (x : Float) :
// Shape = _), added to it where it is already declared (see extendedDeclaration).
export interface DataDef { name: string; parameters?: string[]; variants: DataVariant[]; extends?: boolean; }
export type DataVariant = { tag: string; arity: number; fields?: Expr[]; result?: Expr; logic?: ConstructorLogic };

// A range of a type repeats it ([Int..]); a type has no step or bound.
export const TYPE_RANGE = "a range of a type repeats it, without a step or bound: [Int..]";
// Whether an expression holds _ as a value (a constructor's logic does), not
// as the any a type is given (List _).
// (A type's _, in an ascription (x : Int -> _), is any type, not the value.)
// Every object below node, arrays walked through, in order: before(n) as it
// is reached (false skips what is below it), after(n) once all below it is
// done. A walk of its own stack: a chain of thousands of operators is a tree
// that deep, more than the host's stack holds.
export function walkObjects(node: unknown, before?: (n: Record<string, unknown>) => boolean | void, after?: (n: Record<string, unknown>) => void): void {
    const stack: Array<[unknown, boolean]> = [[node, false]];
    while (stack.length) {
        const [x, done] = stack.pop()!;
        if (!x || typeof x !== "object") continue;
        const n = x as Record<string, unknown>;
        if (done) { after!(n); continue; }
        const children = Array.isArray(x) ? x : before?.(n) === false ? undefined : Object.values(n);
        if (!children) continue;
        if (!Array.isArray(x) && after) stack.push([n, true]);
        for (let i = children.length - 1; i >= 0; i--) if (children[i] && typeof children[i] === "object") stack.push([children[i], false]);
    }
}
export function holdsPlaceholder(e: unknown): boolean {
    const pending = [e];
    while (pending.length) {
        const x = pending.pop();
        if (!x || typeof x !== "object") continue;
        const node = x as { t?: string; f?: Expr; a?: Expr; name?: string; ascribed?: boolean };
        if (node.t === "placeholder") return true;
        if (node.t === "app" && node.ascribed) { pending.push(node.a); continue; }
        if (node.t === "app") {
            let head = x as Expr;
            while (head.t === "app") head = head.f;
            if (head.t === "var" && /^[A-Z]/.test(head.name)) continue;
        }
        for (const value of Object.values(x)) pending.push(value);
    }
    return false;
}
// The expression with each _ replaced by the given one, in place (so its
// nodes keep their source locations).
export function fillPlaceholders(e: Expr, by: Expr): Expr {
    if (e.t === "placeholder") return by;
    const go = (x: Record<string, unknown>): void => {
        for (const [key, child] of Object.entries(x)) {
            if (!child || typeof child !== "object" || child === by || x.t === "app" && x.ascribed && key === "f") continue;
            if ((child as { t?: string }).t === "placeholder") x[key] = by;
            else go(child as Record<string, unknown>);
        }
    };
    go(e as unknown as Record<string, unknown>);
    return e;
}

// What X params = A | B is, by what its alternatives' names are bound to
// where it runs: all new, it declares them as constructors; all existing
// types, it is the union of them (unionClause). Anything else is an error,
// worded once here for the runtime and the checker.
// declared: a constructor declared alone (Circle (r : Float) = _), its own type.
export type Alternative = "new" | "type" | "constructor" | "declared";
export function unionKind(def: DataDef, kind: (name: string) => Alternative): "declaration" | "union" | string {
    if (def.extends) return "declaration";
    // A list's own alternatives are list types (Pairs a = [] | a :: a :: Pairs a);
    // in a family of lists, where each says its index, they are its clauses.
    // A constructor that is its own type (Box a = | Box a, Type = _) is new
    // where it is declared, shadowing any type of that name, built-in too.
    const kinds = def.variants.map(v => v.tag === "[]" || v.tag === "::" ? v.result ? "new" : "type" : v.tag === def.name ? "new" : kind(v.tag));
    if (kinds.every(k => k === "new")) return "declaration";
    // A union declares its constructors; one declared alone is its own
    // type's, and is declared into another by naming it there.
    const declared = def.variants.find((_, n) => kinds[n] === "declared");
    if (declared) return `${def.name} = ... declares ${declared.tag}, and ${declared.tag} is declared already; declare it into ${def.name} where it is: ${declared.tag} ... : ${[def.name, ...def.parameters ?? []].join(" ")} = _`;
    // One type is no union: a leading | declares a constructor (Box a = | Box a).
    // Types joined without parentheses declare nothing: their union is an
    // expression, X = (A | B); only a union of list types is written bare.
    if (kinds.every(k => k === "type")) {
        if (kinds.length === 1) return `${def.name} = | ${def.variants[0].tag} declares a constructor, and ${def.variants[0].tag} is a type already (a built-in type cannot be replaced)`;
        if (def.variants.every(v => v.tag === "[]" || v.tag === "::")) return "union";
        return `${def.name} = ${def.variants.map(v => v.tag).join(" | ")} declares constructors, and ${def.variants.find(v => v.tag !== "[]" && v.tag !== "::")!.tag} is a type already; their union is written in parentheses: ${def.name}${def.parameters?.length ? " " + def.parameters.join(" ") : ""} = (${def.variants.map(v => v.tag).join(" | ")})`;
    }
    const owned = def.variants.find((_, n) => kinds[n] === "constructor");
    if (owned) return `${def.name}'s alternative ${owned.tag} is a constructor of another type; a union lists types`;
    const [type, fresh] = [def.variants.find((_, n) => kinds[n] === "type")!, def.variants.find((_, n) => kinds[n] === "new")!];
    return `${def.name} mixes a type (${type.tag}) and a new constructor (${fresh.tag}): its alternatives are all types (a union) or all new (a declaration)`;
}
// An alternative naming a constructor of as many fields by another name is
// that constructor (Nil and Cons, as the prelude names the list's, are [] and
// ::, so List a = Nil | Cons a (List a) lists the list's own alternatives).
export function listAlternatives(def: DataDef, bound: (tag: string) => Binding): DataDef {
    if (def.extends) return def;
    let changed = false;
    const variants = def.variants.map(v => {
        const b = bound(v.tag);
        if (b.kind !== "data" || b.made && b.fields || b.fields !== (v.arity ?? 0) || b.tag === v.tag) return v;
        changed = true;
        return { ...v, tag: b.tag };
    });
    return changed ? { ...def, variants } : def;
}
// What a declaration makes, decided once for the run and the checker: the
// type List (a union of list shapes), its clauses (a family of lists), a
// union of existing types (unionClause), or new constructors (declare: after
// any it extends, and the to clauses its enumeration's positions give); or an
// error. owner: the type a constructor bound in this scope belongs to.
export type Declaration = { list: true } | { clauses: DefClause[] } | { union: DefClause; def: DataDef } | { declare: DataDef; positions?: DefClause[] } | { error: string };
export function declaration(written: DataDef, look: { bound: (tag: string) => Binding; declared: (name: string) => DataDef | undefined; alternative: (name: string, owner: string) => Alternative; owner: (name: string) => string | undefined }): Declaration {
    written = listAlternatives(written, look.bound);
    if (listUnion(written)) return { list: true };
    if (written.variants.some(v => v.result && (v.tag === "[]" || v.tag === "::"))) return { clauses: listClauses(written.variants) };
    const into = written.extends ? look.declared(written.name) : undefined;
    const def = into ? extendedDeclaration(into, written) : written;
    const kind = unionKind(def, name => look.alternative(name, def.name));
    if (kind === "union") return { union: unionClause(def), def };
    if (kind !== "declaration") return { error: kind };
    // A constructor belongs to one type in its scope.
    for (const name of [def.name, ...def.variants.map(v => v.tag)]) {
        const owner = look.owner(name);
        if (owner !== undefined && owner !== def.name) return { error: `cannot redeclare value constructor ${name}; it belongs to ${owner}` };
    }
    const positions = enumerationPositions(def);
    return { declare: def, ...positions ? { positions } : {} };
}
// A family of lists (after listAlternatives) is a type function's clauses: each
// alternative, [] -> Vect Zero a or a :: Vect k a -> Vect (Succ k) a, is the
// clause its result names, Vect Zero a = [] or Vect (Succ k) a = a :: Vect k a.
export function listClauses(variants: DataVariant[]): DefClause[] {
    const pattern = (e: Expr): Pattern => {
        while (e.t === "block" && e.stmts.length === 1) e = e.stmts[0];
        if (e.t === "int") return { p: "int", v: e.v };
        // k + 1 is the natural after k, as Succ k is.
        if (e.t === "binop" && e.op === "+" && e.l.t === "var" && e.r.t === "int" && e.r.v === 1n) return { p: "constr", tag: "Succ", args: [pattern(e.l)] };
        if (e.t === "var") return e.name === "_" ? { p: "wildcard" } : /^[A-Z]/.test(e.name) ? { p: "constr", tag: e.name, args: [] } : { p: "var", name: e.name };
        const args: Expr[] = [];
        let head: Expr = e;
        while (head.t === "app") { args.unshift(head.a); head = head.f; }
        if (head.t === "var" && /^[A-Z]/.test(head.name)) return { p: "constr", tag: head.name, args: args.map(pattern) };
        throw new APNError("parse", "a family's index is a pattern: a name, a number, Zero, Succ k or k + 1");
    };
    return variants.map(v => {
        const args: Expr[] = [];
        let head: Expr = v.result!;
        while (head.t === "app") { args.unshift(head.a); head = head.f; }
        const body: Expr = v.tag === "[]" ? { t: "list", v: [] } : { t: "binop", op: "::", l: v.fields![0], r: v.fields![1] };
        return { params: args.map(pattern), body };
    });
}

// A union of a list's own alternatives is a union of list types, unfolded as
// a value is read (see Interpreter.belongsToType). One of this shape,
// X a = [] | a :: X a, is the type of lists of a, endless ones among them (its
// unfoldings never end): the runtime and the checker read it as their list
// type, as countingOf reads a family's lengths. The prelude declares List so;
// any of this shape is the same type.
export function listUnion(def: DataDef): boolean {
    const [element] = def.parameters ?? [], unwrap = (e?: Expr): Expr | undefined => e?.t === "block" && e.stmts.length === 1 ? unwrap(e.stmts[0]) : e;
    const is = (e: Expr | undefined, name: string) => unwrap(e)?.t === "var" && (unwrap(e) as { name: string }).name === name;
    const empty = def.variants.find(v => v.tag === "[]"), cons = def.variants.find(v => v.tag === "::");
    const rest = unwrap(cons?.fields?.[1]);
    return def.parameters?.length === 1 && def.variants.length === 2 && !!empty && !!cons && def.variants.every(v => !v.result) &&
        is(cons.fields?.[0], element) && rest?.t === "app" && is(rest.f, def.name) && is(rest.a, element);
}
// An enumeration (constructors without fields) gives each value its position
// as an Int: Direction = North | East declares to Int North = 0 and
// to Int East = 1 with it, so a value indexes and counts as that Int.
export function enumerationPositions(def: DataDef): DefClause[] | undefined {
    if (!def.variants.length || def.parameters?.length || def.variants.some(v => v.arity || v.result || v.logic)) return undefined;
    return def.variants.map((v, n) => ({
        params: [{ p: "constr", tag: "Int", args: [] }, { p: "constr", tag: v.tag, args: [] }],
        body: { t: "int", v: BigInt(n) },
    }));
}
// A type with constructors declared into it (Circle (x : Float) : Shape = _
// after Shape's other constructors): its variants and the new ones, which
// replace any of the same name; the new ones' type parameters are renamed to
// the type's (Some x : Option x = _ after None : Option a = _).
export function extendedDeclaration(existing: DataDef, added: DataDef): DataDef {
    const ours = existing.parameters ?? [], theirs = added.parameters ?? [];
    if (ours.length !== theirs.length) throw new APNError("parse", `${added.name} takes ${ours.length} type parameter${ours.length === 1 ? "" : "s"}, as declared`, { hint: `${added.variants[0].tag} ... : ${[added.name, ...ours].join(" ")} = _` });
    const names = new Map(theirs.map((name, n) => [name, ours[n]]));
    const rename = <T>(e: T): T => {
        if (!e || typeof e !== "object") return e;
        if (Array.isArray(e)) return e.map(rename) as T;
        const node = e as Record<string, unknown>;
        if (node.t === "var" && typeof node.name === "string" && names.has(node.name)) return { ...node, name: names.get(node.name) } as T;
        return Object.fromEntries(Object.entries(node).map(([key, value]) => [key, key === "logic" ? value : rename(value)])) as T;
    };
    const variants = added.variants.map(rename);
    const tags = new Set(variants.map(v => v.tag));
    return { ...existing, variants: [...existing.variants.filter(v => !tags.has(v.tag)), ...variants], extends: true };
}
// Whether a definition's body is a union of types (see unionClause): a union
// of list types declared with parameters (Pairs a = [] | a :: a :: Pairs a)
// is read from a value, not computed from known arguments.
export function isUnionBody(e: Expr): boolean {
    return e.t === "app" && e.f.t === "recordAccess" && e.f.field === "union" && e.f.rec.t === "var" && e.f.rec.name === "intrinsics";
}
// A union of existing types, as the definition X params = intrinsics.union [A, B];
// a list's own alternatives are the list types they write ([], a :: X a).
export function unionClause(def: DataDef): DefClause {
    const alternatives = def.variants.map((v): Expr => v.tag === "[]" ? { t: "list", v: [] }
        : v.tag === "::" ? { t: "binop", op: "::", l: v.fields![0], r: v.fields![1] }
        : (v.fields ?? []).reduce<Expr>((f, a) => ({ t: "app", f, a }), { t: "var", name: v.tag }));
    const union: Expr = { t: "recordAccess", rec: { t: "var", name: "intrinsics" }, field: "union" };
    return { params: (def.parameters ?? []).map(name => ({ p: "var", name })), body: { t: "app", f: union, a: { t: "list", v: alternatives, types: true }, types: true } };
}
// A | B and A & B where a type is expected (after :, in a typed pattern):
// the union and intersection of types, lists and records read as types
// ([Int] | [Int,Int]); elsewhere they are values' ([1] | [1,2] is [1,2]).
// The type as written: its marked operators back as A | B and A & B.
export function writtenOperators(e: Expr): Expr {
    if (e.t === "app" && e.types && e.f.t === "recordAccess" && e.a.t === "list" && e.a.v.length === 2) {
        return { t: "binop", op: e.f.field === "union" ? "|" : "&", l: writtenOperators(e.a.v[0]), r: writtenOperators(e.a.v[1]) };
    }
    if (e.t === "block" && e.stmts.length === 1) return { ...e, stmts: [writtenOperators(e.stmts[0])] };
    if (e.t === "app") return { ...e, f: writtenOperators(e.f), a: writtenOperators(e.a) };
    return e;
}
export function typeOperators(e: Expr): Expr {
    if (e.t === "binop" && (e.op === "|" || e.op === "&")) {
        const field = e.op === "|" ? "union" : "intersection";
        return { t: "app", f: { t: "recordAccess", rec: { t: "var", name: "intrinsics" }, field }, a: { t: "list", v: [typeOperators(e.l), typeOperators(e.r)], types: true }, types: true };
    }
    if (e.t === "block" && e.stmts.length === 1) return { ...e, stmts: [typeOperators(e.stmts[0])] };
    if (e.t === "app") return { ...e, f: typeOperators(e.f), a: typeOperators(e.a) };
    return e;
}

// How a type function of lists makes its length from its index n, read off
// its clauses by induction: F Zero a = d elements and F (Succ k) a = c elements
// :: F k a (each of type a) give the length c * n + d. Vect's (Vect Zero a = []
// and Vect (Succ k) a = a :: Vect k a) is n; Pairs's, two elements a step, 2n.
// The runtime and the checker know such a function's lengths everywhere, as
// a list's (see Counting); any other is run as its clauses are.
export type Counting = { scale: bigint; offset: bigint };
export function countingOf(name: string, clauses: { params: Pattern[]; body: Expr }[]): Counting | undefined {
    if (clauses.length !== 2 || clauses.some(c => c.params.length !== 2)) return undefined;
    const unwrap = (e: Expr): Expr => e.t === "block" && e.stmts.length === 1 ? unwrap(e.stmts[0]) : e;
    const zero = (p: Pattern) => p.p === "constr" && p.tag === "Zero" && !p.args.length || p.p === "int" && p.v === 0n;
    const base = clauses.find(c => zero(c.params[0])), step = clauses.find(c => c !== base);
    if (!base || !step || base.params[1].p !== "var" || step.params[1].p !== "var") return undefined;
    const [next] = step.params, element = step.params[1].name, is = (e: Expr | undefined, v: string) => e?.t === "var" && e.name === v;
    if (next.p !== "constr" || next.tag !== "Succ" || next.args.length !== 1 || next.args[0].p !== "var") return undefined;
    // The base's elements, a list of the element type.
    const empty = unwrap(base.body);
    if (empty.t !== "list" || !empty.v.every(x => is(unwrap(x), base.params[1].p === "var" ? base.params[1].name : ""))) return undefined;
    // The step's: elements :: F k a.
    let scale = 0n, rest = unwrap(step.body);
    while (rest.t === "binop" && rest.op === "::" && is(unwrap(rest.l), element)) { scale++; rest = unwrap(rest.r); }
    const args: Expr[] = [];
    while (rest.t === "app") { args.unshift(unwrap(rest.a)); rest = unwrap(rest.f); }
    if (!scale || !is(rest, name) || args.length !== 2 || !is(args[0], next.args[0].name) || !is(args[1], element)) return undefined;
    return { scale, offset: BigInt(empty.v.length) };
}

// The types a clause is written for, as the names it writes them with: each
// constructor or type its parameters' patterns name (a list's [] and :: name
// List), and, for a clause overloaded on its result (return x = Parser (...),
// throw = Err), the constructor its body makes. A definition for a type its
// own scope declares joins the function it is named after wherever the
// type's values go.
export function clauseTypeNames(clause: { params: Pattern[]; body: Expr }): { params: string[]; result?: string } {
    const params: string[] = [];
    const head = (e: Expr): string | undefined => {
        while (e.t === "app") e = e.f;
        return e.t === "var" && /^[A-Z]/.test(e.name) ? e.name : undefined;
    };
    const walk = (p: Pattern): void => {
        if (p.p === "constr") { params.push(p.tag); p.args.forEach(walk); }
        else if (p.p === "list") { params.push("List"); p.v.forEach(walk); }
        else if (p.p === "cons") { params.push(p.op && p.op !== "::" ? p.op : "List"); walk(p.head); walk(p.tail); }
        else if (p.p === "as") { walk(p.left); walk(p.right); }
        else if (p.p === "typeBind") walk(p.value);
        else if (p.p === "schema") { const name = head(p.type); if (name) params.push(name); walk(p.value); }
    };
    clause.params.forEach(walk);
    return { params, result: head(clause.body) };
}
// Whether a definition is for one of these types (declared, by name): a
// parameter names one, or, for a function overloaded on its result (a
// method: return x = Parser ...), its body makes one.
export function isForTypes(clauses: { params: Pattern[]; body: Expr }[], declared: (name: string) => boolean, byResult = false): boolean {
    return clauses.some(clause => {
        const { params, result } = clauseTypeNames(clause);
        return params.some(declared) || byResult && !!result && declared(result);
    });
}
// The intrinsics that are methods, by the name each is bound to: a type's
// instances of one are found by the type (its value's, or the one a context
// expects for return and throw).
export const METHOD_INTRINSICS = new Map([["map", "map"], ["intrinsics.return", "return"], ["intrinsics.throw", "throw"],
    ["intrinsics.bind", ">>="], ["intrinsics.ap", "<*>"], ["to", "to"], ["from", "from"]]);
export type TopLevel = { t: "def"; name: string; clauses: DefClause[] } | { t: "expr"; value: Expr }
    | { t: "type"; def: DataDef }
    | { t: "patDef"; pattern: Pattern; value: Expr; eager?: boolean; update?: { name: string; value: Expr; error?: string } };

// ---------------- Lexer ----------------


// A type applied to its parameters and one more pattern is a typed pattern:
// (Vec n a xs) is ((Vec n a) xs), as (Vect n a xs) is. (Option t), with just
// the parameters, still matches a type value. parameters gives a type name's
// parameter count, or undefined for a name that is not a type.
// Each pattern is read once per parameter count, so the checker and the run
// share one typed pattern (and its type expression) for it.
const flatTyped = new WeakMap<Pattern, Map<number, Pattern | undefined>>();
export function flatTypedPattern(p: Pattern, parameters: (name: string) => number | undefined): Pattern | undefined {
    if (p.p !== "constr") return undefined;
    const count = parameters(p.tag);
    if (!count || p.args.length !== count + 1) return undefined;
    let read = flatTyped.get(p);
    if (!read) flatTyped.set(p, read = new Map());
    if (!read.has(count)) read.set(count, readFlatTyped(p));
    return read.get(count);
}
function readFlatTyped(p: Extract<Pattern, { p: "constr" }>): Pattern | undefined {
    const typeArg = (q: Pattern): Expr | undefined => {
        if (q.p === "var") return { t: "var", name: q.name };
        if (q.p === "wildcard") return { t: "placeholder" };
        if (q.p === "int") return { t: "int", v: q.v };
        // A list of types is a type ([] the empty list's, as in IO []).
        if (q.p === "list") { const items = q.v.map(typeArg); return items.every(a => a) ? { t: "list", v: items as Expr[] } : undefined; }
        if (q.p !== "constr") return undefined;
        const args = q.args.map(typeArg);
        return args.every(a => a) ? args.reduce<Expr>((f, a) => ({ t: "app", f, a: a! }), { t: "var", name: q.tag }) : undefined;
    };
    const args = p.args.slice(0, -1).map(typeArg);
    if (args.some(a => !a)) return undefined;
    return { p: "schema", type: args.reduce<Expr>((f, a) => ({ t: "app", f, a: a! }), { t: "var", name: p.tag }), value: p.args[p.args.length - 1] };
}
// Does an expression read any of these names? Any mention counts, so code
// joined after a list's bindings runs again only where it may read them.
export function mentions(e: unknown, names: Set<string>): boolean {
    if (!e || typeof e !== "object" || !names.size) return false;
    if (Array.isArray(e)) return e.some(x => mentions(x, names));
    const node = e as Record<string, unknown>;
    if ((node.t === "var" && names.has(node.name as string)) || (node.t === "binop" && names.has(node.op as string))) return true;
    return Object.values(node).some(x => x && typeof x === "object" && mentions(x, names));
}
// Rewrite every infix pattern whose operator names a constructor ((::) = Cons)
// to that constructor's pattern (x :: xs is Cons x xs), in place.
export function rewriteInfixConstructors(node: unknown, tagOf: (op: string) => string | undefined): void {
    walkObjects(node, undefined, n => rewriteInfixConstructor(n, tagOf));
}
function rewriteInfixConstructor(n: Record<string, unknown>, tagOf: (op: string) => string | undefined): void {
    // [a, b] is a :: b :: [] in a pattern too.
    if (n.p === "list" && (n.v as Pattern[]).length && tagOf("::")) {
        const expanded = listPatternExpansion(n as Extract<Pattern, { p: "list" }>);
        for (const key of Object.keys(n)) delete n[key];
        Object.assign(n, expanded);
        rewriteInfixConstructors(n, tagOf);
        return;
    }
    if (n.p !== "cons") return;
    const tag = tagOf((n.op as string | undefined) ?? "::");
    if (!tag) return;
    const args = [n.head, n.tail];
    for (const key of Object.keys(n)) delete n[key];
    Object.assign(n, { p: "constr", tag, args });
}
// Whether a block declares names: its statements' patterns are read in its
// scope, as it runs (see withinScope).
export function declaresNames(e: unknown): boolean {
    const b = e as { t?: string; stmts?: Expr[] };
    if (b.t !== "block") return false;
    let known = declaring.get(b);
    if (known === undefined) declaring.set(b, known = !!b.stmts?.some(s => s.t === "stmDef" || s.t === "typeDef" || s.t === "patDef"));
    return known;
}
const declaring = new WeakMap<object, boolean>();
// Runs passes over a statement's patterns, but not into the blocks within it
// that declare names: each reads its own when it runs, in its scope.
export function withinScope(node: unknown, passes: () => void): void {
    const hidden: Array<[{ stmts: Expr[] }, Expr[]]> = [];
    const seen = new Set<object>();
    walkObjects(node, x => {
        if (seen.has(x)) return false;
        seen.add(x);
        if (!declaresNames(x)) return;
        const b = x as { stmts: Expr[] };
        hidden.push([b, b.stmts]);
        b.stmts = [];
        return false;
    });
    try { passes(); } finally { for (const [block, stmts] of hidden) block.stmts = stmts; }
}
// A head no value matches: a pattern calling a function.
export function headError(name: string): APNError {
    return new APNError("runtime", `${name} is a function, not data: a pattern cannot call it`, { hint: `declare data with _: ${name} x = _` });
}
// A lowercase name applied in a pattern, (sin x), is a head: it means what it
// is bound to where it runs (resolveHeads), as a capitalized one does.
// data: the constructor's own tag (NewBox = Box matches Box terms); type: a
// type value (a list or record of types too), which (x : t) then takes.
export type HeadKind = { data: string } | "free" | "type" | "other";
// Data (sin x = _) matches its terms; a name bound to nothing is the typed run
// it was written as ((t1 1 t2): a type taken apart; (t x) the old spelling of
// (x : t), an error); bound to anything else it stays a head, which no value
// matches (an index where the definition assigns an item: xs (pos 0) = 9).
export function resolveHeads(node: unknown, kind: (name: string) => HeadKind): void {
    walkObjects(node, undefined, n => resolveHead(n, kind));
}
function resolveHead(n: Record<string, unknown>, kind: (name: string) => HeadKind): void {
    // (x : t) binds t to x's type, unless t names a type: then it is (x : T)
    // for the type it names.
    if (n.p === "typeBind" && n.name !== "_" && kind(n.name as string) === "type") {
        const tag = n.name, value = n.value;
        for (const key of Object.keys(n)) delete n[key];
        Object.assign(n, { p: "constr", tag, args: [value], typed: true });
        return;
    }
    if (n.p !== "constr" || n.typed) return;
    const tag = n.tag as string, args = n.args as Pattern[], k = kind(tag);
    // A name bound to a constructor matches its terms (NewBox = Box: Box
    // ones), spelled as the constructor is (Cons x xs is x :: xs).
    if (typeof k === "object") {
        const spelled = constructorPattern(k.data, args, tag);
        for (const key of Object.keys(n)) delete n[key];
        Object.assign(n, spelled);
        return;
    }
    if (!n.head) return;
    if (k !== "free") return;
    const piece = (q: Pattern): Expr | undefined => q.p === "var" ? { t: "var", name: q.name } : q.p === "int" ? { t: "int", v: q.v }
        : q.p === "float" ? { t: "float", v: q.v } : q.p === "string" ? { t: "string", v: q.v } : q.p === "char" ? { t: "char", v: q.v } : undefined;
    const value = args[args.length - 1], pieces = args.slice(0, -1).map(piece);
    if (args.length === 1 && value.p === "var") throw new APNError("parse", "a typed pattern writes its type after the value", { hint: `write (${value.name} : ${tag})` });
    if (value?.p !== "var" || !pieces.every(Boolean)) throw new APNError("parse", `${tag} in a pattern is not data`, { hint: `declare it: ${tag} x = _` });
    const type = (pieces as Expr[]).reduce<Expr>((f, a) => ({ t: "app", f, a }), { t: "var", name: tag });
    for (const key of Object.keys(n)) delete n[key];
    Object.assign(n, { p: "schema", type, value });
}
// What the name a typed pattern (p : T args) is written with is where it
// runs: a type taking so many parameters, a constructor with so many fields,
// or another value read as a type (a function type: Handler = a -> Int).
export type PatternHead = { kind: "type"; arity: number } | { kind: "constructor"; fields: number } | { kind: "schema" };
// (p : T args), written as the typed pattern {T args p, typed}, by what T is
// where it runs (head). A type is given every argument it takes ((xs : List
// _), not (xs : List): unapplied, it is a function). A constructor is a function that
// does not evaluate: given a type for each field it is the values it makes,
// (b : Box Int) the pattern b.(Box (_ : Int)) and (x : None) x.None; given
// fewer, the function type of the rest, (x : Some) is (x : a -> Some a).
// Another value is the schema (p : T args).
// Clauses (a match's alternatives too) are tried most specific first: one
// whose patterns match only values another's match goes before it, wherever
// either was written; patterns neither of which contains the other keep the
// order they were written in. covers(q, p): q matches every value p matches
// (a name its clause repeats tests, so takes less). A pattern naming a type
// takes what the type holds, which where it runs decides (Contains: a type
// within it, Int within Number; a literal of it): types are sets of values,
// and a more specific one is a subset.
export type Contains = (q: Pattern, p: Pattern) => boolean | undefined;
function covers(q: Pattern, p: Pattern, qTests: Set<string>, pTests: Set<string>, contains?: Contains): boolean {
    if (p.p === "as") return covers(q, p.left, qTests, pTests, contains) || covers(q, p.right, qTests, pTests, contains);
    const typed = contains?.(q, p);
    if (typed !== undefined) {
        const inner = (x: Pattern) => x.p === "constr" && x.args.length ? x.args[x.args.length - 1] : x;
        return typed && (q.p !== "constr" || !q.args.length || covers(inner(q), inner(p), qTests, pTests, contains));
    }
    switch (q.p) {
        case "wildcard": return true;
        case "var": return !qTests.has(q.name);
        case "as": return covers(q.left, p, qTests, pTests, contains) && covers(q.right, p, qTests, pTests, contains);
        case "typeBind": return !qTests.has(q.name) && covers(q.value, p.p === "typeBind" ? p.value : p, qTests, pTests, contains);
        case "int": case "float": case "bool": case "string": case "char":
            return p.p === q.p && String(p.v) === String(q.v);
        case "range": return p.p === "int" ? p.v >= q.lo && p.v <= q.hi : p.p === "range" && p.lo >= q.lo && p.hi <= q.hi;
        case "list": return p.p === "list" && p.v.length === q.v.length && q.v.every((x, n) => covers(x, p.v[n], qTests, pTests, contains));
        case "cons":
            if (p.p === "cons") return (p.op ?? "::") === (q.op ?? "::") && covers(q.head, p.head, qTests, pTests, contains) && covers(q.tail, p.tail, qTests, pTests, contains);
            return !q.op && p.p === "list" && p.v.length > 0 && covers(q.head, p.v[0], qTests, pTests, contains) && covers(q.tail, { p: "list", v: p.v.slice(1) }, qTests, pTests, contains);
        case "constr": return p.p === "constr" && p.tag === q.tag && !!p.typed === !!q.typed && p.args.length === q.args.length
            && q.args.every((x, n) => covers(x, p.args[n], qTests, pTests, contains));
        case "recPat": return p.p === "recPat" && q.v.every(([key]) => p.v.some(([other]) => other === key));
        default: return false;
    }
}
// Whether clause b's patterns take every argument clause a's do.
export function takesAll(b: { params: Pattern[] }, a: { params: Pattern[] }, contains?: Contains): boolean {
    if (a.params.length !== b.params.length) return false;
    const tests = (c: { params: Pattern[] }) => { const all = c.params.flatMap(patternNames); return new Set(all.filter((x, n) => all.indexOf(x) !== n)); };
    const at = tests(a), bt = tests(b);
    return b.params.every((q, n) => covers(q, a.params[n], bt, at, contains));
}
// Clause a goes before clause b: b's patterns take every argument a's do,
// and not the other way round (or the same, and only a has a guard).
function moreSpecific(a: { params: Pattern[]; guard?: Expr }, b: { params: Pattern[]; guard?: Expr }, contains?: Contains): boolean {
    return takesAll(b, a, contains) && (!takesAll(a, b, contains) || !!a.guard && !b.guard);
}
// Each clause's place in the order they are tried in (see covers), for each
// side's reading of types (contains).
const placesBy = new WeakMap<object, WeakMap<object, number[]>>(), untyped = {};
export function clausePlaces(clauses: readonly { params: Pattern[]; guard?: Expr }[], contains?: Contains): number[] {
    const key = contains ?? untyped;
    let placesOf = placesBy.get(key);
    if (!placesOf) placesBy.set(key, placesOf = new WeakMap<object, number[]>());
    const known = placesOf.get(clauses);
    if (known && known.length === clauses.length) return known;
    const places = new Array<number>(clauses.length), left = new Set(clauses.keys());
    for (let place = 0; left.size; place++) {
        const next = [...left].find(i => ![...left].some(j => j !== i && moreSpecific(clauses[j], clauses[i], contains)))
            ?? Math.min(...left);
        places[next] = place;
        left.delete(next);
    }
    placesOf.set(clauses, places);
    return places;
}
// What a name is bound to, as the run and the checker each see it, in the
// terms the rules reading patterns use: those rules are written once, here
// (readPatterns), and each side only says what its names are bound to.
// data: a constructor of so many fields (a view too: Succ, Lambda), or a value one made (made: Some 1,
// [] the empty list's constructor's, [1] the list's cons's); type: a type
// taking so many parameters (computed: one a definition with parameters
// computes, SizedInts n = Vect n Int); written: read as the type it spells
// (a function, or a list or record of types); value: anything else.
export type Binding =
    | { kind: "free" } | { kind: "written" } | { kind: "value" }
    | { kind: "data"; tag: string; fields: number; made: boolean }
    | { kind: "type"; arity: number; computed: boolean };
// A record key's pattern, the name read as a clause reads it (bound): the
// constructor it names given a field for each it takes (Some x, Cons x xs,
// Succ k, None), and the fields' names in order. A value given a record of
// functions is taken apart by the key whose pattern matches it.
export function keyPattern(key: string, bound: Binding): { pattern: Pattern; fields: string[] } | undefined {
    if (!/^[A-Z]/.test(key)) return undefined;
    const fields = Array.from({ length: bound.kind === "data" ? bound.fields : 0 }, (_, i) => `field ${i}`);
    const args = fields.map((name): Pattern => ({ p: "var", name }));
    return { pattern: bound.kind === "data" ? constructorPattern(bound.tag, args, key) : { p: "constr", tag: key, args }, fields };
}
// A statement's patterns read by what their names are bound to where it runs.
export function readPatterns(s: unknown, bound: (name: string) => Binding): void {
    withinScope(s, () => {
        knownTypeArguments(s, tag => { const b = bound(tag); return b.kind === "type" && b.computed; });
        resolveHeads(s, name => headKind(bound(name)));
        rewriteTypedPatterns(s, tag => patternHead(bound(tag)));
    });
}
function headKind(b: Binding): HeadKind {
    switch (b.kind) {
        case "free": return "free";
        case "data": return { data: b.tag };
        case "type": case "written": return "type";
        default: return "other";
    }
}
function patternHead(b: Binding): PatternHead | undefined {
    switch (b.kind) {
        case "data": return b.made && b.fields ? { kind: "schema" } : { kind: "constructor", fields: b.fields };
        case "type": return { kind: "type", arity: b.arity };
        case "written": return { kind: "schema" };
        default: return undefined;
    }
}
export function rewriteTypedPatterns(node: unknown, head: (tag: string) => PatternHead | undefined): void {
    walkObjects(node, undefined, n => rewriteTypedPattern(n, head));
}
function rewriteTypedPattern(n: Record<string, unknown>, head: (tag: string) => PatternHead | undefined): void {
    if (n.p !== "constr" || !n.typed) return;
    const tag = n.tag as string, args = n.args as Pattern[], kind = head(tag);
    if (!kind || !args.length) return;
    const given = args.slice(0, -1), value = args[args.length - 1], written = { ...n } as Pattern;
    const replace = (pattern: Pattern) => { for (const key of Object.keys(n)) delete n[key]; Object.assign(n, pattern, { written }); };
    if (kind.kind === "type") {
        if (given.length < kind.arity) {
            const written = (q: Pattern): string => q.p === "var" ? q.name : q.p === "int" ? String(q.v) : q.p === "constr" && !q.args.length ? q.tag : "_";
            const { message, hint } = missingTypeParameters(tag, given.map(written), kind.arity - given.length);
            throw new APNError("type", message, { hint });
        }
        return;
    }
    if (kind.kind === "schema") {
        const type = typeOfArguments(tag, given);
        if (type) replace({ p: "schema", type, value });
        return;
    }
    // Given types for its fields, the schema (b : Box Int), which converts a
    // value as ascription does; with _ among them (b : Box _), or none to give
    // (x : None), the pattern of what it makes: b.(Box _), x.None.
    // A type variable among them (b : Box t) binds the field's type instead.
    const type = given.length === kind.fields && given.length ? typeOfArguments(tag, given) : undefined;
    if (type && !typeVariables(type).length) { replace({ p: "schema", type, value }); return; }
    if (given.length === kind.fields) {
        // Each field's type is a typed pattern around _: Int is (_ : Int).
        const field = (q: Pattern): Pattern => {
            if (q.p === "var") return { p: "typeBind", name: q.name, value: { p: "wildcard" } };
            if (q.p !== "constr") return q;
            const typed: Pattern = { ...q, args: [...q.args, { p: "wildcard" }], typed: true };
            rewriteTypedPatterns(typed, head);
            return typed;
        };
        replace({ p: "as", left: value, right: { p: "constr", tag, args: given.map(field) } });
        return;
    }
    if (given.length > kind.fields) return;
    // The function type of the fields not given: a -> Some a.
    const rest = Array.from({ length: kind.fields - given.length }, (_, i) => String.fromCharCode(97 + i));
    const applied = typeOfArguments(tag, [...given, ...rest.map((name): Pattern => ({ p: "var", name }))]);
    if (applied) replace({ p: "schema", type: rest.reduceRight<Expr>((body, name) => ({ t: "lambda", params: [name], body }), applied), value });
}
// A type argument written as a pattern, as the expression it is.
function patternAsType(q: Pattern): Expr | undefined {
    if (q.p === "var") return { t: "var", name: q.name };
    if (q.p === "int") return { t: "int", v: q.v };
    if (q.p !== "constr") return undefined;
    return typeOfArguments(q.tag, q.args);
}
// T args, written as patterns, as the type expression they write.
function typeOfArguments(tag: string, args: Pattern[]): Expr | undefined {
    const types = args.map(patternAsType);
    return types.every(Boolean) ? (types as Expr[]).reduce<Expr>((f, a) => ({ t: "app", f, a }), { t: "var", name: tag }) : undefined;
}
// (xs : Sized n), Sized a type a definition with parameters computes
// (computed, where it runs), with every argument known (bound by an earlier
// parameter, or written as a literal: copy n (xs : Sized n)), is the schema of
// the type they compute; one with an argument to bind reads it back from the
// value ((xs : Pairs n a)). Each parameter list, left to right, in place.
export function knownTypeArguments(node: unknown, computed: (tag: string) => boolean): void {
    walkObjects(node, record => {
        if (!Array.isArray(record.params) || !record.params.every(p => p && typeof p === "object" && "p" in p)) return;
        const bound = new Set<string>();
        for (const p of record.params as Pattern[]) {
            knownArguments(p, bound, computed);
            for (const name of patternNames(p)) bound.add(name);
        }
    });
}
function knownArguments(p: Pattern, bound: Set<string>, computed: (tag: string) => boolean): void {
    const n = p as Record<string, unknown>;
    for (const value of Object.values(n)) {
        if (Array.isArray(value)) value.forEach(x => x && typeof x === "object" && "p" in x && knownArguments(x as Pattern, bound, computed));
        else if (value && typeof value === "object" && "p" in value) knownArguments(value as Pattern, bound, computed);
    }
    if (p.p !== "constr" || !p.typed || p.args.length < 2 || !computed(p.tag)) return;
    const type = typeOfArguments(p.tag, p.args.slice(0, -1));
    if (!type || !typeVariables(type).every(name => bound.has(name))) return;
    const value = p.args[p.args.length - 1];
    for (const key of Object.keys(n)) delete n[key];
    Object.assign(n, { p: "schema", type, value });
}
// The lowercase names a type expression written as patterns holds (Pairs n a).
function typeVariables(e: Expr): string[] {
    if (e.t === "var") return /^[a-z]/.test(e.name) ? [e.name] : [];
    return e.t === "app" ? [...typeVariables(e.f), ...typeVariables(e.a)] : [];
}
// A constructor's pattern given its fields, spelled as the constructor is: an
// operator's infix (x :: xs, keeping the name it was written with, Cons x xs,
// in op), the empty list's [], any other's its name applied (Some x).
export function constructorPattern(tag: string, args: Pattern[], written = tag): Pattern {
    if (/^[^A-Za-z_[]/.test(tag) && args.length === 2) return { p: "cons", head: args[0], tail: args[1], ...written !== "::" ? { op: written } : {} };
    if (tag === "[]" && !args.length) return { p: "list", v: [] };
    return { p: "constr", tag, args };
}
// A pattern with every flat typed pattern in it read as its typed form,
// copied where that changes it: the pattern as written stays as it is.
export function typedForm(p: Pattern, parameters: (name: string) => number | undefined): Pattern {
    const read = flatTypedPattern(p, parameters) ?? p;
    const isPattern = (x: unknown): x is Pattern => !!x && typeof x === "object" && "p" in x;
    let changed = read !== p;
    const copy: Record<string, unknown> = { ...read };
    for (const [key, value] of Object.entries(read)) {
        const parts = Array.isArray(value) ? value.map(x => isPattern(x) ? typedForm(x, parameters) : x) : isPattern(value) ? typedForm(value, parameters) : value;
        if (Array.isArray(value) ? (parts as unknown[]).some((x, n) => x !== value[n]) : parts !== value) { copy[key] = parts; changed = true; }
    }
    return changed ? copy as Pattern : p;
}

// Source metadata is kept out of AST serialization and source round-trips.
export interface SourceLocation { source: string; file: string; start: number; end: number; }
export const sourceLocations = new WeakMap<Expr, SourceLocation>();
// A list or record literal by its items, for the text it was written as (debug).
export const literals = new WeakMap<Expr[], Expr>();

// Sugar is the core code it expands into, as if written in its place: the
// runtime and the checker run and type a sugar node as its expansion, with
// whatever its names (match, Bool) mean there; the written node stays for
// printing and tools, and each part keeps its place in the source.
const sugar = new WeakMap<Expr, Expr>();
const placed = <E extends Expr>(x: E, source: Expr): E => { const place = sourceLocations.get(source); if (place) sourceLocations.set(x, place); return x; };
// c ? a : b is truthy c [True = a, False = b]: truthy gives the condition's
// truth, and a Bool given a function (here a value) per constructor is its own.
// (The record is made from its pairs, so b does not see a field True: c ? a : True.)
export function ternaryExpansion(e: Extract<Expr, { t: "ternary" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    const truth = placed({ t: "app", f: { t: "var", name: "truthy" }, a: e.cond }, e.cond);
    core = placed({ t: "app", f: truth, a: recordOfPairs([["True", e.then], ["False", e.els]], e) }, e);
    sugar.set(e, core);
    return core;
}
// intrinsics.record [["x", a], ...]: the record of these fields, none in scope for another.
function recordOfPairs(fields: Array<[string, Expr]>, source: Expr): Expr {
    const pair = ([key, value]: [string, Expr]): Expr => placed({ t: "list", v: [{ t: "string", v: key }, value] }, source);
    const record = placed({ t: "recordAccess", rec: { t: "var", name: "intrinsics" }, field: "record" }, source);
    return placed({ t: "app", f: record, a: placed({ t: "list", v: fields.map(pair) }, source) }, source);
}
// The fields a record written in place gives, as written: a record's, or
// intrinsics.record's written pairs.
function writtenFields(e: Expr): Array<[string, Expr]> | undefined {
    if (e.t === "record") return e.v;
    if (e.t !== "app" || e.f.t !== "recordAccess" || e.f.rec.t !== "var" || e.f.rec.name !== "intrinsics" || e.f.field !== "record" || e.a.t !== "list") return undefined;
    const fields = e.a.v.map(pair => pair.t === "list" && pair.v.length === 2 && pair.v[0].t === "string" ? [pair.v[0].v, pair.v[1]] as [string, Expr] : undefined);
    return fields.every(field => field) ? fields as Array<[string, Expr]> : undefined;
}
// [x = 1, y = x + 1] is intrinsics.record given its pairs, each field in scope
// for those after it: (x -> (y -> intrinsics.record [["x",x],["y",y]]) (x + 1)) 1.
// (A record of definitions, slots or a spread is read as written.)
export function recordExpansion(e: Extract<Expr, { t: "record" }>): Expr | undefined {
    if (e.items || e.declared || e.v.some(([key]) => key === "_")) return undefined;
    let core = sugar.get(e);
    if (core) return core;
    core = e.v.reduceRight<Expr>((body, [key, value]) => placed({ t: "app", f: placed({ t: "lambda", params: [key], body }, e), a: value }, e),
        recordOfPairs(e.v.map(([key]) => [key, { t: "var", name: key }]), e));
    sugar.set(e, core);
    return core;
}
// v.x is v "x": v applied to its key, as data or a function of keys.
export function fieldExpansion(e: Extract<Expr, { t: "recordAccess" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    // (The key has no place of its own: types recorded by place are the access's.)
    core = placed({ t: "app", f: e.rec, a: { t: "string", v: e.field }, field: true }, e);
    sugar.set(e, core);
    return core;
}
// v.(e) is { [..] = v; e }: e with v's names in scope.
export function scopedExpansion(e: Extract<Expr, { t: "recordAccess" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    core = placed({ t: "block", stmts: [placed(opening(e.rec), e), e.argument!], style: "{" }, e);
    sugar.set(e, core);
    return core;
}
// v.[a, b] is [v.a, v.b], and v.[p = a, q = b] the record [p = v.a, q = v.b],
// v read once, by a name no program can write.
const SELECTED = "$selected";
export function selectionExpansion(e: Extract<Expr, { t: "pluck" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    const held: Expr = { t: "var", name: SELECTED };
    const field = (key: string): Expr => ({ t: "app", f: held, a: { t: "string", v: key }, field: true });
    const value: Expr = e.entries.every(entry => typeof entry === "string")
        ? { t: "list", v: (e.entries as string[]).map(field) }
        : { t: "record", v: (e.entries as [string, string][]).map(([key, name]) => [name, field(key)]) };
    core = placed({ t: "block", style: "{", stmts: [{ t: "stmDef", name: SELECTED, clauses: [{ params: [], body: e.rec }] }, value] }, e);
    sugar.set(e, core);
    return core;
}
// v.x = y is v "x" = y (setItem: with v "x" y), v.[x,y] = vs those in turn,
// vs read once (a renamed v.[x = a] = r takes r.a), and a path's records are
// updated outward: v.a.x = y is v "a" = (v.a "x" = y). A merge, v._ = r,
// stays a node of its own, at the end of its path.
const ASSIGNED = "$assigned";
export function updateExpansion(e: Extract<Expr, { t: "setFields" }>): Expr | undefined {
    const merge = e.entries.length === 1 && e.entries[0] === "_", path = e.path ?? [];
    if (merge && !path.length) return undefined;
    let core = sugar.get(e);
    if (core) return core;
    const key = (rec: Expr, name: string): Expr => ({ t: "app", f: rec, a: { t: "string", v: name }, field: true });
    const literal = !e.aliases && e.value.t === "list" ? e.value.v : undefined;
    const held: Expr = { t: "var", name: ASSIGNED };
    const given = (n: number): Expr => e.aliases ? key(held, e.aliases[n]) : literal ? literal[n] : { t: "app", f: held, a: { t: "int", v: BigInt(n) } };
    const at = path.reduce(key, e.rec);
    let updated: Expr = merge ? { t: "setFields", rec: at, entries: ["_"], value: e.value }
        : e.entries.reduce((rec: Expr, name, n): Expr => ({ t: "setItem", rec, index: { t: "string", v: name }, value: given(n) }), at);
    for (let n = path.length - 1; n >= 0; n--) updated = { t: "setItem", rec: path.slice(0, n).reduce(key, e.rec), index: { t: "string", v: path[n] }, value: updated };
    core = placed(literal || merge ? updated
        : { t: "block", style: "{", stmts: [{ t: "stmDef", name: ASSIGNED, clauses: [{ params: [], body: e.value }] }, updated] }, e);
    sugar.set(e, core);
    return core;
}
// A block with a statement that runs (x <- m, or one that binds nothing, not
// last) is a do-block, Haskell's: { x <- m; rest } is m >>= (x -> { rest }),
// { e; rest } is e >> { rest }, which is e >>= (_ -> { rest }), a binding
// scopes the rest, and a last x <- m is m. A pattern that may fail, Some x <-
// m, is m >>= (v -> v ~ [Some x -> { rest }, _ -> throw ...]): the monad's
// failure (None, [], Err), as Haskell's fail. The whole is return [] >>= (_ -> ...), the same by return x >>= f =
// f x, so that each run reads its statements anew (a cell's contents too).
const BOUND = "$bound";
export function doExpansion(e: Extract<Expr, { t: "block" }>): Expr | undefined {
    const binds = (s: Expr) => s.t === "stmDef" || s.t === "typeDef" || s.t === "patDef" && !s.eager || isUse(s);
    const runs = (stmts: Expr[]) => stmts.findIndex((s, n) => s.t === "patDef" ? !!s.eager : !binds(s) && n < stmts.length - 1);
    if (runs(e.stmts) < 0) return undefined;
    let core = sugar.get(e);
    if (core) return core;
    const call = (op: string, m: Expr, k: Expr): Expr => ({ t: "app", f: { t: "app", f: { t: "var", name: op }, a: m }, a: k });
    const bound = (p: Pattern, k: Expr): Expr => p.p === "var" || p.p === "wildcard" ? { t: "patternLambda", params: [p], body: k } : {
        t: "patternLambda", params: [{ p: "var", name: BOUND }], body: { t: "binop", op: "~", l: { t: "var", name: BOUND }, r: { t: "list", v: [
            { t: "patternLambda", params: [p], body: k },
            { t: "patternLambda", params: [{ p: "wildcard" }], body: { t: "app", f: { t: "var", name: "throw" }, a: { t: "string", v: "pattern match failure in a do-block's <-" } } },
        ] } },
    };
    const chain = (stmts: Expr[]): Expr => {
        const first = runs(stmts);
        if (first < 0) return { t: "block", stmts, style: "{" };
        const s = stmts[first], rest = stmts.slice(first + 1);
        // (e >> k is e >>= _ -> k, as Haskell defines it.)
        const step = s.t !== "patDef" ? call(">>=", s, { t: "patternLambda", params: [{ p: "wildcard" }], body: chain(rest) })
            : rest.length ? call(">>=", s.value, bound(s.pattern, chain(rest))) : s.value;
        return { t: "block", stmts: [...stmts.slice(0, first), step], style: "{" };
    };
    const unit: Expr = { t: "app", f: { t: "var", name: "return" }, a: { t: "list", v: [] } };
    core = placed(call(">>=", unit, { t: "patternLambda", params: [{ p: "wildcard" }], body: chain(e.stmts) }), e);
    sugar.set(e, core);
    return core;
}
// The core a sugar node is wherever it is written (-x, c ? a : b, v.x,
// v.(e), v.[a, b]): every reader, the run, the checker and its analyses,
// reads it in the node's place.
export function coreOf(e: Expr): Expr | undefined {
    switch (e.t) {
        case "unop": return prefixExpansion(e);
        case "ternary": return ternaryExpansion(e);
        case "recordAccess": return e.scoped ? scopedExpansion(e) : fieldExpansion(e);
        case "pluck": return e.quoted !== false ? selectionExpansion(e) : undefined;
        // (A chain regrouped where it runs needs its scope's fixities.)
        case "binop": return e.reassociate ? undefined : operatorExpansion(e);
        case "pipe": return operatorExpansion(e);
        case "range": return rangeExpansion(e);
        case "record": return recordExpansion(e);
        default: return undefined;
    }
}
// An operator given its two operands, however written: a op b, f $ x, or the
// call (op a) b they are.
export type Operands = { op: string; l: Expr; r: Expr };
export function operands(e: Expr): Operands | undefined {
    if (e.t === "binop") return { op: e.op, l: e.l, r: e.r };
    if (e.t === "pipe") return { op: "$", l: e.f, r: e.x };
    if (e.t !== "app" || e.f.t !== "app" || e.f.f.t !== "var" || ![...e.f.f.name].every(c => OPERATOR_CHARS.includes(c))) return undefined;
    return { op: e.f.f.name, l: e.f.a, r: e.a };
}
// a op b is (op a) b, and f $ x is ($ f) x: the operator applied, as any
// function is, with what it means where written.
export function operatorExpansion(e: Extract<Expr, { t: "binop" | "pipe" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    const [op, l, r] = e.t === "binop" ? [e.op, e.l, e.r] : ["$", e.f, e.x];
    const partial = placed({ t: "app", f: placed({ t: "var", name: op }, e), a: l }, e);
    core = placed({ t: "app", f: partial, a: r }, e);
    sugar.set(e, core);
    return core;
}
// -x is negate x and !x is not x, with whatever those mean where written.
export function prefixExpansion(e: Extract<Expr, { t: "unop" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    core = placed({ t: "app", f: { t: "var", name: e.op === "not" ? "not" : "negate" }, a: e.e }, e);
    sugar.set(e, core);
    return core;
}
// A guarded pattern (p | g) is its clause's guard, written on the pattern:
// f (n | n > 0) = e is f n | n > 0 = e, several joined by &&, before a guard
// the clause writes after them. A guard needs a clause to fall to the next
// one of, so one in any other pattern (a binding's) is an error.
export function liftGuards(node: unknown): void {
    const lift = (p: Pattern, guards: Expr[]): Pattern => {
        if (p.p === "guarded") { const value = lift(p.value, guards); guards.push(p.guard); return value; }
        const out: Record<string, unknown> = { ...p };
        let changed = false;
        for (const [key, x] of Object.entries(p)) {
            const parts = Array.isArray(x) ? x.map(y => y && typeof y === "object" && "p" in y ? lift(y as Pattern, guards) : y) : x && typeof x === "object" && "p" in x ? lift(x as Pattern, guards) : x;
            if (Array.isArray(x) ? (parts as unknown[]).some((y, n) => y !== x[n]) : parts !== x) { out[key] = parts; changed = true; }
        }
        return changed ? out as Pattern : p;
    };
    // (Each clause lifts its own first; one left is in no clause.)
    walkObjects(node, n => {
        if (Array.isArray(n.params) && n.params.some(q => q && typeof q === "object" && "p" in q)) {
            const guards: Expr[] = [];
            n.params = (n.params as Pattern[]).map(q => lift(q, guards));
            if (n.guard) guards.push(n.guard as Expr);
            if (guards.length) n.guard = guards.reduce((l, r) => ({ t: "binop", op: "&&", l, r }));
        }
        if (n.p === "guarded") throw new APNError("parse", "a guarded pattern (p | g) needs a clause to fall to the next one of", { hint: "write it as a function's or a match's pattern" });
    });
}
// [a, b] is a :: b :: [], with whatever :: means where it is written.
export function listExpansion(e: Extract<Expr, { t: "list" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    core = e.v.reduceRight<Expr>((tail, item) => placed({ t: "binop", op: "::", l: item, r: tail }, item), placed({ t: "list", v: [] }, e));
    sugar.set(e, core);
    return core;
}
// [a..] is enumFrom a, [a,b..c] enumFromThenTo a b c, and so on.
export function rangeName(e: Extract<Expr, { t: "range" }>): string {
    return e.second ? e.hi ? "enumFromThenTo" : "enumFromThen" : e.hi ? "enumFromTo" : "enumFrom";
}
// The range functions, with the arguments each takes.
export const RANGE_FUNCTIONS = new Map([["enumFrom", 1], ["enumFromThen", 2], ["enumFromTo", 2], ["enumFromThenTo", 3]]);
// A range's bounds however written: [a,b..c], or enumFromThenTo a b c it is.
export function rangeBounds(e: Expr): { lo: Expr; second: Expr | null; hi: Expr | null } | undefined {
    if (e.t === "range") return e;
    const args: Expr[] = [];
    let head: Expr = e;
    for (; head.t === "app"; head = head.f) args.unshift(head.a);
    if (head.t !== "var" || RANGE_FUNCTIONS.get(head.name) !== args.length) return undefined;
    return { lo: args[0], second: head.name.includes("Then") ? args[1] : null, hi: head.name.endsWith("To") ? args[args.length - 1] : null };
}
export function rangeExpansion(e: Extract<Expr, { t: "range" }>): Expr {
    let core = sugar.get(e);
    if (core) return core;
    core = [e.second, e.hi].reduce<Expr>((f, a) => a ? placed({ t: "app", f, a }, e) : f, placed({ t: "app", f: placed({ t: "var", name: rangeName(e) }, e), a: e.lo }, e));
    sugar.set(e, core);
    return core;
}
export function listPatternExpansion(p: Extract<Pattern, { p: "list" }>): Pattern {
    return p.v.reduceRight<Pattern>((tail, head) => ({ p: "cons", head, tail }), { p: "list", v: [] });
}
// A match of a value against written one-parameter alternatives.
export type PatternLambda = Extract<Expr, { t: "patternLambda" }>;
export type CoreMatch = { value: Expr; alternatives: PatternLambda[] };
const expansions = new WeakMap<Expr, CoreMatch>();
// A Bool given [True = a, False = b] (truthy c [...], True [...]), a match on
// it: [True -> a, False -> b]. The caller finds that Bool and get are the
// prelude's.
export function boolSelection(e: Expr): CoreMatch | undefined {
    const fields = e.t === "app" ? writtenFields(e.a) : undefined;
    if (e.t !== "app" || fields?.length !== 2) return undefined;
    const head = e.f, given = new Map(fields), yes = given.get("True"), no = given.get("False");
    if (!yes || !no || head.t !== "bool" && !(head.t === "app" && head.f.t === "var" && head.f.name === "truthy")) return undefined;
    let core = expansions.get(e);
    if (core) return core;
    const branch = (v: boolean, body: Expr): PatternLambda => placed({ t: "patternLambda", params: [{ p: "bool", v }], body }, body);
    core = { value: head, alternatives: [branch(true, yes), branch(false, no)] };
    expansions.set(e, core);
    return core;
}
// x ~ [alternatives] (or (~) x [alternatives], or f x [...] for an f the
// caller has found to be the builtin ~) written with one-parameter lambdas. A
// lambda's parameter is a pattern that is a name (n -> n + 1).
const namedAlternatives = new WeakMap<Expr, PatternLambda>();
export function matchOperands(e: Expr): { head: string; value: Expr; alternatives: Expr } | undefined {
    if (e.t === "binop" && e.op === "~") return { head: "~", value: e.l, alternatives: e.r };
    if (e.t === "app" && e.f.t === "app" && e.f.f.t === "var") return { head: e.f.f.name, value: e.f.a, alternatives: e.a };
    return undefined;
}
export function writtenMatch(e: Expr): CoreMatch | undefined {
    const operands = matchOperands(e);
    if (!operands || operands.alternatives.t !== "list" || !operands.alternatives.v.length) return undefined;
    if (expansions.has(e)) return expansions.get(e);
    const alternatives: PatternLambda[] = [];
    for (const x of operands.alternatives.v) {
        if (x.t === "patternLambda" && x.params.length === 1) alternatives.push(x);
        else if (x.t === "lambda" && x.params.length === 1) {
            let named = namedAlternatives.get(x);
            if (!named) {
                const [name] = x.params;
                named = { t: "patternLambda", params: [name === "_" ? { p: "wildcard" } : { p: "var", name }], body: x.body };
                const place = sourceLocations.get(x);
                if (place) sourceLocations.set(named, place);
                namedAlternatives.set(x, named);
            }
            alternatives.push(named);
        } else return undefined;
    }
    const core = { value: operands.value, alternatives };
    expansions.set(e, core);
    return core;
}

// A function whose body matches its parameters in order (x -> x ~
// alternatives, or [x, y] ~ ... for two) is the function of the
// alternatives as clauses: clauses are a match on the arguments. Not when
// an alternative is guarded or reads a parameter, nor when two have
// equivalent patterns (the later never runs; as clauses they would overload).
// builtinMatch: whether ~ there is the builtin one.
export function matchedClauses(params: Pattern[], body: Expr, builtinMatch: boolean): { params: Pattern[]; body: Expr }[] | undefined {
    const names = params.map(p => p.p === "var" ? p.name : "");
    if (!names.length || names.includes("") || new Set(names).size !== names.length) return undefined;
    while (body.t === "block" && body.stmts.length === 1) body = body.stmts[0];
    const written = builtinMatch && matchOperands(body)?.head === "~" ? writtenMatch(body) : undefined;
    if (!written) return undefined;
    const { value } = written, parameter = (e: Expr, n: number) => e.t === "var" && e.name === names[n];
    if (!(names.length === 1 && parameter(value, 0)) && !(value.t === "list" && value.v.length === names.length && value.v.every(parameter))) return undefined;
    const clauses: { params: Pattern[]; body: Expr }[] = [];
    for (const { params: [p], body, guard } of written.alternatives) {
        if (guard || mentions(body, new Set(names.filter(name => !patternNames(p).includes(name))))) return undefined;
        if (names.length === 1) clauses.push({ params: [p], body });
        else if (p.p === "list" && p.v.length === names.length) clauses.push({ params: p.v, body });
        else return undefined;
    }
    const keys = clauses.map(c => clauseKey("", c));
    return new Set(keys).size === keys.length ? clauses : undefined;
}
// The names a pattern binds.
export function patternNames(p: Pattern): string[] {
    switch (p.p) {
        case "var": return [p.name];
        case "as": return [...patternNames(p.left), ...patternNames(p.right)];
        case "typeBind": return [p.name, ...patternNames(p.value)];
        case "schema": return patternNames(p.value);
        case "list": return p.v.flatMap(patternNames);
        case "cons": return [...patternNames(p.head), ...patternNames(p.tail)];
        case "constr": return p.args.flatMap(patternNames);
        case "recPat": return p.v.map(([, binding]) => binding);
        default: return [];
    }
}
// Clauses with equivalent patterns (and guards): parameter names do not
// matter (f (Int x) and f (Int y) are the same), and _ is a name nothing uses.
export function clauseKey(name: string, clause: { params: Pattern[]; guard?: Expr }): string {
    let keys = clauseKeys.get(clause);
    if (!keys) clauseKeys.set(clause, keys = new Map());
    let key = keys.get(name);
    if (key === undefined) keys.set(name, key = writtenClauseKey(name, clause));
    return key;
}
const clauseKeys = new WeakMap<object, Map<string, string>>();
function writtenClauseKey(name: string, clause: { params: Pattern[]; guard?: Expr }): string {
    const names = new Map<string, number>([[name, -1]]);
    let unused = 0;
    // A name a pattern binds is renamed in order; a name a type in it reads
    // (Int in (List Int xs)) is kept.
    return JSON.stringify([clause.params, clause.guard ?? null], function (this: Record<string, unknown>, field, value) {
        if (value && typeof value === "object" && value.p === "wildcard") return { p: "var", name: `\0${unused++}` };
        if (field === "name" && (typeof this.p === "string" || names.has(value))) { if (!names.has(value)) names.set(value, names.size); return names.get(value); }
        return typeof value === "bigint" ? `${value}n` : value;
    });
}

// A function's clauses after more are defined for it: a clause with an
// equivalent pattern and the same result type rebinds that clause in place;
// one with another result type overloads it, as does any other clause, added
// after the existing ones. result gives a clause's result type when known.
export function mergeClauses<C extends { params: Pattern[]; guard?: Expr }>(name: string, existing: C[], added: C[], result: (clause: C) => string | undefined = () => undefined): C[] {
    const out = [...existing];
    for (const clause of added) {
        const k = clauseKey(name, clause);
        const same = out.flatMap((c, i) => clauseKey(name, c) === k ? [i] : []);
        if (!same.length) { out.push(clause); continue; }
        // Only clauses with equal patterns need their result types.
        const head = result(clause);
        const i = same.find(j => head === undefined || result(out[j]) === undefined || result(out[j]) === head);
        if (i === undefined) out.push(clause); else out[i] = clause;
    }
    return out;
}

// A direct load call (load "file", load $ path): <- may bind its exports.
export function isLoadCall(e: Expr): boolean {
    if (e.t === "block" && e.style === "(" && e.stmts.length === 1) return isLoadCall(e.stmts[0]);
    return (e.t === "app" || e.t === "pipe") && e.f.t === "var" && e.f.name === "load";
}
// [..] = r opens r: it binds each of r's fields under its own name and yields
// nothing, as = does, so in code it is a binding's item. The parser writes it
// as this name, which no program can, applied to r.
export const OPEN = "[..]";
export function opening(value: Expr): Expr {
    return { t: "app", f: { t: "var", name: OPEN }, a: value };
}
export function isUse(e: Expr): e is Extract<Expr, { t: "app" }> {
    return e.t === "app" && e.f.t === "var" && e.f.name === OPEN;
}
// Whether a top-level statement gives a value: an expression, not a binding
// ([..] = r binds, as every = does, and gives nothing).
export function givesValue(statement: TopLevel | undefined): statement is Extract<TopLevel, { t: "expr" }> {
    return statement?.t === "expr" && !isUse(statement.value);
}
// The path an import written with a literal one reads (import "std/text").
export function importedPath(e: Expr): string | undefined {
    if (e.t === "block" && e.style === "(" && e.stmts.length === 1) return importedPath(e.stmts[0]);
    const path = e.t === "app" ? e.a : e.t === "pipe" ? e.x : undefined;
    return (e.t === "app" || e.t === "pipe") && e.f.t === "var" && e.f.name === "import" && path?.t === "string" ? path.v : undefined;
}

