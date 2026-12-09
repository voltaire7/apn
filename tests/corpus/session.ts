// A corpus session (see README.md): an interpreter's runs, each a program's
// source, what it printed, and the value it gave (rendered) or its error.
import { Interpreter } from "../../src/interp.ts";
import { parse } from "../../src/parser.ts";
import { APNError } from "../../src/errors.ts";

export type Step = { source: string; stdout: string; value?: string; raw?: boolean; error?: string };
export type Session = { test: string; checked: boolean; steps: Step[] };

export const failure = (error: unknown) => error instanceof APNError ? `${error.kind}: ${error.message}` : `host: ${(error as Error)?.message ?? error}`;

// Printed output, from console.log and direct writes, while f runs; passed
// on to the writers it replaces where through is set (a test's own hook on
// console.log keeps seeing what is printed).
export function capturing<T>(f: () => T, through = false): [T | undefined, string, unknown] {
    const [log, write] = [console.log, Deno.stdout.writeSync];
    let out = "";
    console.log = (...xs: unknown[]) => { out += xs.join(" ") + "\n"; if (through) log(...xs); };
    Deno.stdout.writeSync = (data: Uint8Array) => { out += new TextDecoder().decode(data); return through ? write.call(Deno.stdout, data) : data.length; };
    try { return [f(), out, undefined]; } catch (error) { return [undefined, out, error]; }
    finally { [console.log, Deno.stdout.writeSync] = [log, write]; }
}

// A fresh interpreter's run of the session: undefined where it reproduces the
// session, else what differs. run and render are the interpreter's own (the
// extractor records through wrappers of them).
export function replay(session: Session, run = Interpreter.prototype.run, render = Interpreter.prototype.renderString): string | undefined {
    const i = new Interpreter();
    if (session.checked) i.enableChecking();
    for (const [n, step] of session.steps.entries()) {
        const [value, stdout, error] = capturing(() => {
            const result = run.call(i, parse(step.source));
            return step.value === undefined ? undefined : render.call(i, result, step.raw ?? false);
        });
        const got = error ? failure(error) : undefined;
        if (stdout !== step.stdout) return `step ${n}: printed ${JSON.stringify(stdout)}, not ${JSON.stringify(step.stdout)}`;
        if (got !== step.error) return `step ${n}: ${got ?? "no error"}, not ${step.error ?? "no error"}`;
        if (step.value !== undefined && value !== step.value) return `step ${n}: ${value}, not ${step.value}`;
    }
    return undefined;
}
