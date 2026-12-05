import { Interpreter } from "../src/interp.ts";
import { exprToSource, parse } from "../src/parser.ts";
import { runSource } from "../src/repl.ts";
import { lambdaTree, setTreeRunner, type Tree } from "../src/sk.ts";
import type { Expr } from "../src/ast.ts";

// The tree runner (apn --sk, docs/lambda.md): a function as its tree of S and K.

const show = (t: Tree, argument = false): string => {
    const s = t.t === "app" ? `${show(t.f)} ${show(t.a, true)}`
        : t.t === "leaf" ? exprToSource(t.expr) : t.t === "name" ? t.name : t.t;
    return argument && s.includes(" ") ? `(${s})` : s;
};

// Each row of lambda.md's table of translations: every form written gives the tree.
const doc = Deno.readTextFileSync(new URL("../docs/lambda.md", import.meta.url));
const table = doc.slice(doc.indexOf("| Written | Tree |")).split("\n\n")[0].split("\n").slice(2);
for (const row of table) {
    const [, written, tree] = row.split("|").map(cell => cell.trim());
    for (const form of written.match(/`[^`]+`/g)!.map(code => code.slice(1, -1))) {
        Deno.test(`the tree of ${form} is ${tree}`, () => {
            const [statement] = parse(form);
            const e = (statement.t === "expr" ? statement.value : statement) as Expr;
            if (e.t !== "lambda") throw new Error(`${form} is no lambda`);
            const got = show(lambdaTree(e.params, e.body)!);
            if (got !== tree.slice(1, -1)) throw new Error(`got ${got}`);
        });
    }
}

// Programs print the same run as trees as run as closures. (A guard's or an
// assertion's message quotes its argument as written, which a tree's argument
// is not, so programs that print one, like the showcase, are left out.)
function output(path: URL, trees: boolean): string {
    const i = new Interpreter(), printed: string[] = [];
    i.enableChecking();
    i.sourceDir = new URL(".", path).pathname;
    i.sourceFile = path.pathname;
    const [log, write] = [console.log, Deno.stdout.writeSync];
    console.log = (...xs: unknown[]) => { printed.push(xs.join(" ") + "\n"); };
    Deno.stdout.writeSync = (data: Uint8Array) => { printed.push(new TextDecoder().decode(data)); return data.length; };
    setTreeRunner(trees);
    try { runSource(Deno.readTextFileSync(path), i, true, true); }
    finally { [console.log, Deno.stdout.writeSync] = [log, write]; setTreeRunner(false); }
    return printed.join("");
}
for (const path of [
    "../examples/features.apn", "../examples/combinators.apn", "../examples/standard-library.apn",
    "../examples/metacircular.apn", "../examples/types/dependent-vectors.apn",
    "../examples/types/dynamic-boundaries.apn", "../examples/packages/main.apn",
    "../examples/editor-playground.apn",
]) Deno.test(`trees compute what closures do: ${path}`, () => {
    const url = new URL(path, import.meta.url), closures = output(url, false), trees = output(url, true);
    if (!closures || trees !== closures) throw new Error(`as trees:\n${trees}\nas closures:\n${closures}`);
});
