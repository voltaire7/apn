// Extracts the language-neutral corpus from the test suite: deno run
// --allow-read --allow-write tests/corpus/extract.ts. Each test runs as usual
// while every interpreter's top-level runs are recorded (a program's source,
// what it printed, and the value the test rendered or the error it failed
// with); a session is kept only where a fresh interpreter reproduces it, so it
// needs nothing the test set up outside APN. One JSON line per session, one
// file per test file (see README.md beside this script).
import { Interpreter } from "../../src/interp.ts";
import { sourceLocations } from "../../src/ast.ts";
import preludeSource from "../../lib/prelude.apn" with { type: "text" };
import { capturing, failure, replay, type Session, type Step } from "./session.ts";

// The source text a parsed program was read from: its nearest node's (a node
// deeper in may be one the program shares with another source, the prelude's).
function sourceOf(program: unknown): string | undefined {
    const seen = new Set<object>();
    for (let layer: unknown[] = [program]; layer.length;) {
        const next: unknown[] = [];
        for (const x of layer) {
            if (!x || typeof x !== "object" || seen.has(x)) continue;
            seen.add(x);
            const at = sourceLocations.get(x as never);
            if (at) return at.source;
            next.push(...Object.values(x));
        }
        layer = next;
    }
    return undefined;
}

let testName = "";
// (Weakly: an interpreter a test is done with is let go; its session is data.)
const sessions = new WeakMap<Interpreter, Session>(), results = new WeakMap<Interpreter, [unknown, Step]>();
let recorded: Session[] = [];
const run = Interpreter.prototype.run, render = Interpreter.prototype.renderString;
let depth = 0;
Interpreter.prototype.run = function (this: Interpreter, program, ...rest) {
    // (An interpreter runs the prelude as it is made: no step of a session.)
    const found = depth === 0 ? sourceOf(program) : undefined;
    const source = found === preludeSource ? undefined : found;
    const recording = source !== undefined;
    depth++;
    try {
        const [value, stdout, error] = capturing(() => run.call(this, program, ...rest), true);
        if (recording) {
            const session = sessions.get(this) ?? { test: testName, checked: !!(this as unknown as { checkedExecution?: boolean }).checkedExecution, steps: [] };
            if (!sessions.has(this)) { sessions.set(this, session); recorded.push(session); }
            const step: Step = { source, stdout, ...error ? { error: failure(error) } : {} };
            session.steps.push(step);
            if (!error) results.set(this, [value, step]);
        }
        if (error) throw error;
        return value as never;
    } finally { depth--; }
};
// (A module an interpreter loads, as it is made or as a program imports it, is
// no step either: its runs are nested.)
const proto = Interpreter.prototype as unknown as { runModuleFile: (...args: unknown[]) => unknown };
const runModule = proto.runModuleFile;
proto.runModuleFile = function (this: unknown, ...args: unknown[]) {
    depth++;
    try { return runModule.apply(this, args); } finally { depth--; }
};
Interpreter.prototype.renderString = function (this: Interpreter, value, raw = false) {
    const text = render.call(this, value, raw);
    const last = results.get(this);
    if (last && last[0] === value && last[1].value === undefined) { last[1].value = text; if (raw) last[1].raw = true; }
    return text;
};

const tests: { name: string; fn: () => unknown; ignore?: boolean }[] = [];
(Deno as unknown as { test: unknown }).test = (a: unknown, b?: unknown) => {
    if (typeof a === "string") tests.push({ name: a, fn: b as () => unknown });
    else tests.push(a as { name: string; fn: () => unknown; ignore?: boolean });
};
const here = new URL("./", import.meta.url), testsDir = new URL("../", import.meta.url);
const only = Deno.args;
for (const entry of [...Deno.readDirSync(testsDir)].map(e => e.name).filter(n => n.endsWith("-test.ts")).sort()) {
    if (only.length && !only.includes(entry)) continue;
    tests.length = 0; recorded = [];
    await import(new URL(entry, testsDir).href);
    for (const test of tests) {
        if (test.ignore) continue;
        testName = test.name;
        try { await test.fn(); } catch { /* a failing test's sessions are left out below */ }
    }
    // (A run stopped by an interrupt depends on when the host interrupted it:
    // no expectation of the language; replaying it would never end.)
    const interrupted = (s: Session) => s.steps.some(step => step.error?.endsWith(": interrupted"));
    const kept = recorded.filter(s => s.steps.length && !interrupted(s) && !replay(s, run, render));
    const file = new URL(entry.replace(/-test\.ts$/, ".jsonl"), here);
    if (kept.length) Deno.writeTextFileSync(file, kept.map(s => JSON.stringify(s)).join("\n") + "\n");
    else try { Deno.removeSync(file); } catch { /* none */ }
    console.error(`${entry}: ${kept.length} of ${recorded.length} sessions`);
}
