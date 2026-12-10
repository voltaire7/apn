// Prints each named file's parsed program as canonical JSON (keys sorted,
// false and absent fields left out, numbers as text), one line per file, for
// comparing the Rust parser with this one: rust/target/release/apn --ast
// prints the same form. deno run --allow-read tests/corpus/ast.ts FILE...
import { parse } from "../../src/parser.ts";
import { numberText } from "../../src/numbers.ts";

function canon(x: unknown, key = ""): unknown {
    if (Array.isArray(x)) return x.map(y => canon(y));
    if (typeof x === "bigint" || typeof x === "number") return String(x);
    if (!x || typeof x !== "object") return x;
    const node = x as Record<string, unknown>;
    if (key === "v" && node.kind) return numberText(node as never);
    const out: Record<string, unknown> = {};
    for (const k of Object.keys(node).sort()) {
        const v = node[k];
        if (v === undefined || v === null || v === false && k !== "v") continue;
        if ((k === "parameters" || k === "fields") && Array.isArray(v) && !v.length) continue;
        out[k] = canon(v, k);
    }
    return out;
}
for (const file of Deno.args) {
    try { console.log(JSON.stringify(canon(parse(Deno.readTextFileSync(file))))); }
    catch (e) { console.log(`error ${(e as { kind?: string }).kind}: ${(e as Error).message}`); }
}
