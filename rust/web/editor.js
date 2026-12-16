// The examples editor (apn --site): edits a program, colors it as the REPL and
// the language server do (the interpreter's own highlighter, from its
// WebAssembly module), and runs it in a sandboxed frame beside it.

// data: the examples' data files, by the path a program names them with;
// theme: the token colors of each theme, as CSS.
const site = JSON.parse(document.getElementById("apn-site").textContent);
const runtime = document.getElementById("apn-runtime").textContent;
const module = document.getElementById("apn-wasm").textContent;
const element = id => document.getElementById(id);
const source = element("source"), highlight = element("highlight"), gutter = element("gutter");
const picker = element("examples"), preview = element("preview");
const original = element("original"), themeButton = element("theme");

// The interpreter's highlighter. (Its host functions are never called here.)
const wasm = (await WebAssembly.instantiate(Uint8Array.from(atob(module), c => c.charCodeAt(0)), { apn: {
    host_now: () => Date.now(), host_random: () => Math.random(), host_print() {}, host_command() {}, host_p5: () => 0,
} })).instance.exports;
function highlightHtml(text) {
    const bytes = new TextEncoder().encode(text), pointer = wasm.apn_alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, pointer, bytes.length).set(bytes);
    const length = wasm.apn_highlight(pointer, bytes.length);
    return new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, wasm.apn_result_ptr(), length));
}

// Storage may be unavailable (a private window, blocked site data).
const stored = store => ({
    get(key) { try { return store().getItem(key); } catch { return null; } },
    set(key, value) { try { store().setItem(key, value); } catch { /* not kept */ } },
});
const session = stored(() => sessionStorage), local = stored(() => localStorage);

// Light or dark: the visitor's choice, else the system's.
const style = document.createElement("style");
style.textContent = site.theme;
document.head.appendChild(style);
const systemDark = matchMedia("(prefers-color-scheme: dark)");
function applyTheme() {
    const theme = local.get("apn-theme") ?? (systemDark.matches ? "dark" : "light");
    document.documentElement.dataset.theme = theme;
    themeButton.textContent = theme === "dark" ? "Light" : "Dark";
    themeButton.title = `Switch to the ${theme === "dark" ? "light" : "dark"} theme`;
}
themeButton.addEventListener("click", () => { local.set("apn-theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark"); applyTheme(); });
systemDark.addEventListener("change", applyTheme);
applyTheme();

const names = Object.keys(site.examples);
// An example's title and source link come from its first comment line:
// "# Title, from https://...".
const firstLine = name => /^#\s*(.*)$/m.exec(site.examples[name])?.[1] ?? "";
// The comment an example starts with, which names its title and original.
const leadingComment = name => /^(?:#.*\n?)*/.exec(site.examples[name])?.[0] ?? "";
const titleOf = name => firstLine(name).split(",")[0] || name;
names.sort((a, b) => titleOf(a).localeCompare(titleOf(b)));
for (const name of names) picker.add(new Option(titleOf(name), name));
let current = names[0];

function render() {
    highlight.innerHTML = highlightHtml(source.value) + "\n";
    gutter.textContent = source.value.split("\n").map((_, n) => n + 1).join("\n");
    // The textarea grows with its text, so the panel scrolls both layers together.
    source.style.height = "0";
    source.style.height = `${highlight.scrollHeight}px`;
    source.style.width = "0";
    source.style.width = `${Math.max(highlight.scrollWidth, source.parentElement.clientWidth)}px`;
}
function open(name) {
    current = site.examples[name] === undefined ? names[0] : name;
    picker.value = current;
    source.value = session.get(`apn:${current}`) ?? site.examples[current];
    const link = /https?:\/\/\S+/.exec(leadingComment(current))?.[0];
    original.hidden = !link;
    if (link) original.href = link;
    document.title = `${titleOf(current)} · APN`;
    render();
    run();
}
function run() {
    // The data files the source names (as a string literal), as the build bundles them.
    const named = Object.entries(site.data).filter(([path]) => source.value.includes(JSON.stringify(path)));
    const modules = { ...site.modules, ...Object.fromEntries(named.map(([path, entry]) => ["/app/" + path, entry])) };
    const payload = JSON.stringify({ source: source.value, modules }).replace(/</g, "\\u003c");
    preview.srcdoc = `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">`
        + `<style>${site.style}</style><body><div id="app"></div><pre id="apn-error" role="alert" hidden></pre>`
        + `<script id="apn-program" type="application/json">${payload}<\/script><script id="apn-wasm" type="text/plain">${module}<\/script>`
        + `<script type="module">${runtime}<\/script></body></html>`;
}
source.addEventListener("input", () => { session.set(`apn:${current}`, source.value); render(); });
source.addEventListener("keydown", event => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) { event.preventDefault(); run(); return; }
    const { selectionStart: start, selectionEnd: end, value } = source;
    const lineStart = value.lastIndexOf("\n", start - 1) + 1;
    if (event.key === "Tab") {
        event.preventDefault();
        if (event.shiftKey) source.setRangeText("", lineStart, lineStart + (value.startsWith("    ", lineStart) ? 4 : 0), "preserve");
        else source.setRangeText("    ", start, end, "end");
    } else if (event.key === "Enter") {
        // Keep the line's indentation, 4 deeper after an opening { or [.
        event.preventDefault();
        const line = value.slice(lineStart, start), indent = /^ */.exec(line)[0];
        source.setRangeText("\n" + indent + (/[{[]\s*$/.test(line) ? "    " : ""), start, end, "end");
    } else return;
    source.dispatchEvent(new Event("input"));
});
picker.addEventListener("change", () => { location.hash = picker.value; });
element("run").addEventListener("click", run);
element("reset").addEventListener("click", () => { session.set(`apn:${current}`, site.examples[current]); open(current); });
addEventListener("hashchange", () => open(decodeURIComponent(location.hash.slice(1))));
addEventListener("resize", render);
open(decodeURIComponent(location.hash.slice(1)));
