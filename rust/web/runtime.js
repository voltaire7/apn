// The page's side of a program compiled to WebAssembly (apn --html, --site):
// it starts the interpreter (rust/src/web.rs) on the bundled program, patches
// the view it renders into the page, turns page events, subscriptions and
// commands' answers into its messages, and holds the p5 objects its sketches
// use (rust/src/p5.rs). Strings cross as UTF-8 JSON in the module's memory.

const SVG = "http://www.w3.org/2000/svg";
const root = document.getElementById("app");
const errors = document.getElementById("apn-error");
// A view's error shows until a later render succeeds; an update's (whose
// message is lost) and a sketch's (which stops its drawing) stay.
let viewError = false;
const report = (error, fromView = false) => { errors.textContent = String(error); errors.hidden = false; viewError = fromView; };
const recovered = () => { if (viewError) errors.hidden = true; };

// ---- the module

let wasm;
const encoder = new TextEncoder(), decoder = new TextDecoder();
const read = (pointer, length) => decoder.decode(new Uint8Array(wasm.memory.buffer, pointer, length));
// A string written into the module's memory: its pointer and length.
function put(text) {
    const bytes = encoder.encode(text), pointer = wasm.apn_alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, pointer, bytes.length).set(bytes);
    return [pointer, bytes.length];
}
// An export's answer, as JSON; a failure it reports is thrown, as its text.
function ask(name, ...args) {
    const length = wasm[name](...args);
    const answer = JSON.parse(read(wasm.apn_result_ptr(), length));
    if (answer !== null && typeof answer === "object" && "error" in answer) throw answer.error;
    return answer;
}
let printed = "";
const imports = { apn: {
    host_now: () => Date.now(),
    host_random: () => Math.random(),
    host_print: (pointer, length, newline) => {
        printed += read(pointer, length);
        if (newline) { console.log(printed); printed = ""; }
    },
    host_command: (pointer, length) => command(JSON.parse(read(pointer, length))),
    host_p5: (pointer, length) => {
        const [answer, size] = put(JSON.stringify(p5Request(JSON.parse(read(pointer, length)))));
        wasm.apn_answer(answer, size);
        return size;
    },
} };

// ---- bundled files

const payload = JSON.parse(document.getElementById("apn-program").textContent);
// A bundled data file, by the path a program names, as a URL (made once).
const urls = new Map();
function assetUrl(path) {
    const key = new URL(path.startsWith("/") ? path : `/app/${path}`, "file:///").pathname;
    const entry = payload.modules[key];
    if (entry === undefined || key.endsWith(".apn")) return path;
    if (urls.has(key)) return urls.get(key);
    let url;
    // A font loads through CSS, which takes no blob URL from an opaque-origin
    // page (a sandboxed frame).
    if (entry.startsWith("data:font/")) url = entry;
    else if (entry.startsWith("data:")) {
        const mime = entry.slice(5, entry.indexOf(";")), bytes = atob(entry.slice(entry.indexOf(",") + 1));
        url = URL.createObjectURL(new Blob([Uint8Array.from(bytes, c => c.charCodeAt(0))], { type: mime }));
    } else url = URL.createObjectURL(new Blob([entry], { type: "text/plain" }));
    urls.set(key, url);
    return url;
}

// ---- commands

// A command's answer, given back: its message is applied.
function deliver(token, answer) {
    try { ask("apn_deliver", token, ...put(JSON.stringify(answer))); } catch (error) { report(error); return; }
    changed();
}
const fileInfo = file => ({ name: file.name, size: file.size, mime: file.type, url: URL.createObjectURL(file) });
// A command the program gave: answered after the update that gave it.
function command(c) {
    const later = answer => setTimeout(() => deliver(c.token, answer), 0);
    if (c.kind === "defer") later({});
    else if (c.kind === "viewport") later({ width: innerWidth, height: innerHeight });
    else if (c.kind === "http") {
        fetch(c.url).then(async response => later({ status: response.status, body: await response.text() }),
            error => later({ error: error instanceof Error ? error.message : String(error) }));
    } else if (c.kind === "select") {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = c.mimes.join(",");
        input.multiple = c.multiple;
        input.onchange = () => later({ files: [...input.files ?? []].map(fileInfo) });
        input.click();
    } else if (c.kind === "download") {
        const link = document.createElement("a");
        link.href = URL.createObjectURL(new Blob([c.content], { type: c.mime }));
        link.download = c.name;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 0);
    }
}

// ---- the view

// What an event handler sees: the target's value, a key, the pointer, files.
function eventInfo(e) {
    const target = e.target, transfer = e.dataTransfer;
    const files = [...(transfer?.files ?? target?.files ?? [])].map(fileInfo);
    return { value: target?.value ?? "", checked: target?.checked ?? false, key: e.key ?? "", pageX: e.pageX ?? 0, pageY: e.pageY ?? 0, files };
}
// After an update: the subscriptions it asks for at once, and the view at the
// next animation frame. The view is drawn at most once a frame, as Elm draws
// it, so events between frames (a held key's repeats) cost no drawing.
let stale = false, drawing = false, current;
function changed() {
    try { subscriptions.update(ask("apn_subscriptions")); } catch (error) { report(error, true); }
    stale = true;
    if (!drawing) { drawing = true; requestAnimationFrame(() => { drawing = false; draw(); }); }
}
function draw() {
    if (!stale) return;
    stale = false;
    try {
        const next = ask("apn_render");
        patch(root, root.firstChild ?? undefined, current, next, false);
        current = next;
        recovered();
    } catch (error) { report(error, true); }
}
const kind = node => "text" in node ? "#text" : "sketch" in node ? "#sketch" : node.tag;
const sketches = new WeakMap();
function patch(parent, dom, before, after, svg) {
    const inSvg = svg || after.tag === "svg";
    if (!dom || !before || kind(before) !== kind(after)) {
        const fresh = "text" in after ? document.createTextNode(after.text) : "sketch" in after ? document.createElement("div")
            : inSvg ? document.createElementNS(SVG, after.tag) : document.createElement(after.tag);
        if (dom) parent.replaceChild(fresh, dom); else parent.appendChild(fresh);
        if ("sketch" in after) sketches.set(fresh, new Sketch(fresh, after.sketch));
        dom = fresh; before = undefined;
    }
    if ("text" in after) {
        if (dom.nodeValue !== after.text) dom.nodeValue = after.text;
        return dom;
    }
    if ("sketch" in after) {
        sketches.get(dom).update(after.sketch);
        return dom;
    }
    const element = dom, old = before && "tag" in before ? before : undefined;
    for (const name of Object.keys(old?.attributes ?? {})) if (!(name in after.attributes)) {
        element.removeAttribute(name);
        if (name === "value") element.value = "";
        if (name === "checked") element.checked = false;
    }
    // Only what changed is written: rewriting an unchanged attribute or style
    // (an SVG's viewBox every frame) can make a browser lay the page out again.
    for (const [name, value] of Object.entries(after.attributes)) {
        if (old?.attributes[name] !== value) {
            if (value === false) element.removeAttribute(name); else element.setAttribute(name, value === true ? "" : value);
        }
        // What the visitor typed or ticked is the element's, not its attribute's.
        if (name === "value" && element.value !== String(value)) element.value = String(value);
        if (name === "checked") element.checked = value === true;
    }
    for (const name of Object.keys(old?.styles ?? {})) if (!(name in after.styles)) element.style.removeProperty(name);
    for (const [name, value] of Object.entries(after.styles)) if (old?.styles[name] !== value) element.style.setProperty(name, value);
    // One listener per event, reading the newest handler when it fires.
    const listeners = element.apnListeners ??= new Map();
    for (const [event, entry] of listeners) if (!(event in after.events)) { element.removeEventListener(event, entry.listener); listeners.delete(event); }
    for (const [event, id] of Object.entries(after.events)) {
        const prevent = after.prevented.includes(event), entry = listeners.get(event);
        if (entry) { entry.id = id; entry.prevent = prevent; continue; }
        const fresh = { id, prevent, listener: e => {
            if (fresh.prevent) e.preventDefault();
            try { ask("apn_event", fresh.id, ...put(JSON.stringify(eventInfo(e)))); } catch (error) { report(error); return; }
            changed();
        } };
        element.addEventListener(event, fresh.listener);
        listeners.set(event, fresh);
    }
    after.children.forEach((child, index) => patch(element, element.childNodes[index], old?.children[index], child, inSvg && after.tag !== "foreignObject"));
    while (element.childNodes.length > after.children.length) element.lastChild.remove();
    return element;
}

// ---- subscriptions

// A page opened with #stats shows, each second, what it did: animation frames
// and the slowest one's work, input events with the slowest handler and the
// longest an event waited to be handled, and the keys the browser reports
// held. It tells a slow or throttled browser from lost or queued input.
const stats = location.hash === "#stats" ? (() => {
    const box = document.createElement("pre");
    box.style.cssText = "position:fixed;top:0;right:0;margin:0;padding:6px 8px;z-index:9;font:12px/1.4 monospace;"
        + "background:rgba(0,0,0,.75);color:#fff;pointer-events:none";
    document.body.appendChild(box);
    let frames = 0, work = 0, events = 0, handled = 0, waited = 0, last = "none";
    const held = new Set(), watch = { capture: true, passive: true };
    addEventListener("keydown", e => { held.add(e.key); last = `keydown ${e.key}${e.repeat ? " (repeat)" : ""}`; }, watch);
    addEventListener("keyup", e => { held.delete(e.key); last = `keyup ${e.key}`; }, watch);
    addEventListener("blur", () => { last = "the page lost focus"; });
    setInterval(() => {
        box.textContent = [
            `frames/s       ${frames}   slowest ${work.toFixed(1)} ms`,
            `input events/s ${events}   slowest ${handled.toFixed(1)} ms`,
            `longest wait   ${waited.toFixed(0)} ms`,
            `keys held      ${[...held].join(" ") || "none"}`,
            `last key event ${last}`,
        ].join("\n");
        frames = work = events = handled = waited = 0;
    }, 1000);
    return {
        frame(ms) { frames++; work = Math.max(work, ms); },
        event(e, start) {
            events++;
            handled = Math.max(handled, performance.now() - start);
            waited = Math.max(waited, start - e.timeStamp);
        },
    };
})() : undefined;

// The subscriptions the model asks for, by key: installed once, removed when
// no longer asked for (the program applies the newest message functions).
const subscriptions = (() => {
    const active = new Map();
    const fire = (key, ...args) => {
        try { ask("apn_notify", ...put(key), ...put(JSON.stringify(args))); } catch (error) { report(error); return; }
        changed();
    };
    const start = s => {
        if (s.kind === "every") { const timer = setInterval(() => fire(s.key, Date.now()), Number(s.detail)); return () => clearInterval(timer); }
        if (s.kind === "frame") {
            let frame = 0, last = performance.now();
            // A frame's update draws in that frame.
            const tick = now => {
                const start = performance.now(), delta = now - last;
                last = now;
                fire(s.key, s.detail === "delta" ? delta : Date.now());
                draw();
                stats?.frame(performance.now() - start);
                frame = requestAnimationFrame(tick);
            };
            frame = requestAnimationFrame(tick);
            return () => cancelAnimationFrame(frame);
        }
        if (s.kind === "key") return listen(document, s.detail, e => fire(s.key, e.key));
        if (s.kind === "mouse") return listen(document, s.detail, e => fire(s.key, e.pageX, e.pageY));
        if (s.kind === "resize") return listen(window, "resize", () => fire(s.key, innerWidth, innerHeight));
        return listen(document, "visibilitychange", () => fire(s.key, document.visibilityState === "visible"));
    };
    // Passive, as Elm's are: a subscription never cancels what the browser
    // does, so the browser need not wait for it on each of a held key's repeats.
    const listen = (target, event, f) => {
        const handle = e => { const start = performance.now(); f(e); stats?.event(e, start); };
        target.addEventListener(event, handle, { passive: true });
        return () => target.removeEventListener(event, handle);
    };
    return {
        update(wanted) {
            const keys = new Set(wanted.map(s => s.key));
            for (const s of wanted) if (!active.has(s.key)) active.set(s.key, start(s));
            for (const [key, stop] of active) if (!keys.has(key)) { stop(); active.delete(key); }
        },
    };
})();

// ---- p5 sketches

// p5.js, loaded once, when a page first draws a sketch.
const P5_URL = "https://cdn.jsdelivr.net/npm/p5@2.3.3/lib/p5.min.js";
let p5Loading;
const loadP5 = () => p5Loading ??= new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = P5_URL;
    script.onload = () => resolve(globalThis.p5);
    script.onerror = () => reject(new Error("Could not load p5.js; check your network connection"));
    document.head.appendChild(script);
});
// The p5 objects APN holds (one p5 gave back), by number.
const handles = [], handleIds = new Map();
const isPlain = value => Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null;
// The sketch whose callback is running: its p is the one requests name.
let running;
const p5Request = request => {
    try {
        if (!running) throw "p5 objects work inside a running sketch";
        return { value: running.request(request) };
    } catch (error) { return { error: error instanceof Error ? error.message : String(error) }; }
};

// A sketch in container: the view's sketch number n (a program's is 0),
// which each render gives anew.
class Sketch {
    constructor(container, n) {
        this.n = n;
        // The objects it has made, by description; a load is pending until done.
        this.objects = new Map();
        // Images by URL (undefined while loading, null when they failed).
        this.images = new Map();
        loadP5().then(P5 => new P5(p => {
            this.p = p;
            const { events, preload } = this.within(() => ask("apn_sketch", this.n));
            for (const event of events) p[event] = () => this.run(event);
            // preload's objects load first; setup runs once they have (p5 waits for it).
            p.setup = async () => {
                try {
                    const loads = this.within(() => preload.map(item => {
                        if (item?.$object === undefined) throw "preload lists p5 objects (p5.loadImage path, ...)";
                        return this.start(item.$object).pending;
                    }));
                    await Promise.allSettled(loads);
                } catch (error) { report(error); return; }
                this.run("setup");
            };
        }, container), report);
    }
    // A view's newest callbacks: a canvas that is not looping (noLoop) draws
    // once with them, so it shows the newest model.
    update(n) {
        this.n = n;
        if (typeof this.p?.isLooping === "function" && !this.p.isLooping()) this.p.redraw();
    }
    within(run) {
        const outer = running;
        running = this;
        try { return run(); } finally { running = outer; }
    }
    run(event) {
        try {
            const answer = this.within(() => ask("apn_sketch_dispatch", this.n, ...put(event)));
            if (answer.changed) changed();
            return answer.value ?? undefined;
        } catch (error) { this.p.noLoop(); report(error); }
    }
    // A description's object, made (or its load started) the first time.
    start(n) {
        let state = this.objects.get(n);
        if (state) return state;
        const { make, args } = ask("apn_description", n);
        const first = args[0];
        state = { label: typeof first === "string" ? first : first?.$asset ?? make };
        this.objects.set(n, state);
        const values = args.map(arg => this.fromApn(arg));
        const made = make === "modify" ? this.apply(values[0], "modify", [values[1]]) : this.apply(this.p, make, values);
        if (made && typeof made.then === "function") {
            const loading = state;
            loading.pending = made.then(value => { loading.value = value; }, error => { loading.error = error; })
                .finally(() => { loading.pending = undefined; });
        } else state.value = made;
        return state;
    }
    object(n) {
        const state = this.start(n);
        if (state.pending) throw `${state.label} has not loaded yet; list it in the sketch's preload`;
        if (state.error !== undefined) throw `could not load ${state.label}`;
        return state.value;
    }
    // An image given by URL: loaded once, drawn from the frame it has loaded.
    source(url) {
        if (!this.images.has(url)) {
            this.images.set(url, undefined);
            Promise.resolve(this.apply(this.p, "loadImage", [url])).then(image => this.images.set(url, image), () => this.images.set(url, null));
        }
        return this.images.get(url) ?? undefined;
    }
    apply(target, name, values) {
        const method = target?.[name];
        if (typeof method !== "function") throw `method '${name}' is unavailable`;
        return method.apply(target, values);
    }
    target(t) {
        return t === "p" ? this.p : t.$object !== undefined ? this.object(t.$object) : handles[t.$handle];
    }
    // A request a method or property of p, or of an object, makes.
    request(r) {
        const target = this.target(r.target);
        if ("property" in r) return this.toApn(target[r.property]);
        const values = r.args.map(arg => this.fromApn(arg));
        // (prompt asks the visitor for text: "" when they cancel.)
        if (r.binding) return r.method === "prompt" ? globalThis.prompt?.(String(values[0])) ?? "" : null;
        // (An image not loaded yet is drawn once it is.)
        if (r.args[0]?.$image !== undefined && !values[0]) return null;
        const result = this.apply(target, r.method, values);
        return r.result ? this.toApn(result) : null;
    }
    // A value APN gave, as p5 takes it.
    fromApn(v) {
        if (v === null || typeof v !== "object") return v;
        if (Array.isArray(v)) return v.map(x => this.fromApn(x));
        if (v.$object !== undefined) return this.object(v.$object);
        if (v.$handle !== undefined) return handles[v.$handle];
        if (v.$asset !== undefined) return assetUrl(v.$asset);
        if (v.$image !== undefined) return this.source(assetUrl(v.$image));
        // A function p5 calls back: given p5's arguments, or the sketch's p
        // when it has none (buildGeometry's draws with it).
        if (v.$fn !== undefined) return (...args) => this.within(() =>
            this.fromApn(ask("apn_call", v.$fn, ...put(JSON.stringify(args.map(a => this.toApn(a))))).value));
        return Object.fromEntries(Object.entries(v).map(([key, x]) => [key, this.fromApn(x)]));
    }
    // What p5 gave, as APN takes it: another p5 object (a color, a
    // framebuffer's texture) as a handle, passed back as itself.
    toApn(value) {
        if (typeof value === "number" || typeof value === "string" || typeof value === "boolean") return value;
        if (value === null || value === undefined || typeof value !== "object") return null;
        if (Array.isArray(value)) return value.map(x => this.toApn(x));
        if (isPlain(value)) return Object.fromEntries(Object.entries(value).map(([key, x]) => [key, this.toApn(x)]));
        if (!handleIds.has(value)) { handleIds.set(value, handles.length); handles.push(value); }
        return { $handle: handleIds.get(value) };
    }
}

// ---- start

try {
    const bytes = Uint8Array.from(atob(document.getElementById("apn-wasm").textContent), c => c.charCodeAt(0));
    wasm = (await WebAssembly.instantiate(bytes, imports)).instance.exports;
    const started = ask("apn_start", ...put(JSON.stringify({ source: payload.source, modules: payload.modules })));
    if (started.kind === "sketch") new Sketch(root, started.sketch);
    else { changed(); draw(); }
} catch (error) { report(error); }
