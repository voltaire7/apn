// Replays the corpus on this interpreter: deno run --allow-read
// tests/corpus/replay.ts [FILE.jsonl ...]. Each session must reproduce; a
// planned one (planned.jsonl) is the Rust engine's to pass and is only counted.
import { replay, type Session } from "./session.ts";

const here = new URL("./", import.meta.url);
const files = Deno.args.length ? Deno.args : [...Deno.readDirSync(here)].map(e => e.name).filter(n => n.endsWith(".jsonl")).sort();
let failed = 0, passed = 0, planned = 0;
for (const file of files) {
    for (const line of Deno.readTextFileSync(new URL(file, here)).split("\n").filter(Boolean)) {
        const session = JSON.parse(line) as Session & { planned?: boolean };
        const wrong = replay(session);
        if (session.planned) { if (wrong) planned++; else passed++; continue; }
        if (!wrong) { passed++; continue; }
        failed++;
        console.log(`${file}: ${session.test}: ${wrong}`);
    }
}
console.log(`${passed} reproduced, ${failed} differ, ${planned} planned (the Rust engine's)`);
if (failed) Deno.exit(1);
