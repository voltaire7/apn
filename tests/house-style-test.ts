import { styleFindings } from "./style.ts";

// The repository's own APN keeps the house style, which the linter reports
// (style is no part of the language: the parser reads any spacing).
function apnFiles(dir: URL): URL[] {
    const files: URL[] = [];
    for (const entry of Deno.readDirSync(dir)) {
        const url = new URL(entry.name + (entry.isDirectory ? "/" : ""), dir);
        if (entry.isDirectory) files.push(...apnFiles(url));
        else if (entry.name.endsWith(".apn")) files.push(url);
    }
    return files.sort((a, b) => a.href.localeCompare(b.href));
}
const root = new URL("../", import.meta.url);
for (const folder of ["lib/", "examples/", "tests/fixtures/"]) {
    for (const file of apnFiles(new URL(folder, root))) {
        const name = file.pathname.slice(root.pathname.length);
        Deno.test(`house style: ${name}`, () => {
            const source = Deno.readTextFileSync(file);
            const findings = styleFindings(source);
            if (findings.length) {
                const at = (pos: number) => source.slice(0, pos).split("\n").length;
                throw new Error(findings.map(f => `${name}:${at(f.pos)}: ${f.message}`).join("\n"));
            }
        });
    }
}
