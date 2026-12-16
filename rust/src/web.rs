// The browser's side of a program compiled to WebAssembly (the page's
// script, web/runtime.js, drives it): a program started from a bundle, and
// an app (src/html.ts BrowserApp): its view as JSON for the page to patch
// in, its events and subscriptions as messages, its commands as requests the
// page answers later. Strings cross as UTF-8 in the module's memory: the
// page writes one where apn_alloc says, and reads a result where
// apn_result_ptr says.

use crate::engine::Engine;
use crate::error::{runtime, Error, Result};
use crate::json::{self, Json};
use crate::value::*;
use std::collections::BTreeMap;
use std::rc::Rc;

#[link(wasm_import_module = "apn")]
extern "C" {
    // A command the page carries out: its request as JSON; it answers with
    // apn_deliver(token, answer) when done.
    fn host_command(json: *const u8, len: usize);
}

// What a page event, a subscription or a command's answer turns into a
// message: a message itself, a function of the input's text, of the event.
enum Handler {
    Message(V),
    Input(V),
    Event(V),
}
// What a command waits for: the page's answer, made a message.
enum Waiting {
    Task(V, V),
    Attempt(V, V, V),
    Http { json: bool, success: V, failure: V, url: String },
    Files(V),
    Viewport(V),
}
struct Subscription {
    key: String,
    // every:ms, frame:time|delta, key:event, mouse:event, resize, visibility.
    kind: String,
    detail: String,
    to_message: V,
}
struct App {
    model: V,
    update: V,
    view: V,
    subscriptions_of: Option<V>,
    fixed: Option<V>,
    handlers: Vec<Handler>,
    subscriptions: Vec<Subscription>,
}
pub struct Page {
    pub engine: Engine,
    app: Option<App>,
    waiting: BTreeMap<u32, Waiting>,
    next_token: u32,
    // The callbacks of the sketches the last view drew, by number.
    pub sketches: Vec<V>,
    // Messages a sketch sent (p.send), applied once its callback returns.
    queued: Vec<V>,
}
thread_local! {
    // The last export's answer, which the page reads at apn_result_ptr.
    static RESULT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}
// An export's answer kept for the page: its length.
fn keep(text: String) -> usize {
    RESULT.with(|r| {
        *r.borrow_mut() = text.into_bytes();
        r.borrow().len()
    })
}

static mut PAGE: Option<*mut Page> = None;
// The page's state. (The page runs one thread, and calls back in while a
// call is under way, as a sketch's p5 calls do: so a pointer, not a cell.)
#[allow(static_mut_refs)]
pub fn page() -> &'static mut Page {
    unsafe { &mut *PAGE.expect("apn_start first") }
}

fn fail<T>(message: impl AsRef<str>) -> Result<T> {
    Err(runtime(format!("HTML: {}", message.as_ref())))
}
fn text(e: &mut Engine, v: &V) -> Result<String> {
    e.text_of(v).map_err(|_| runtime("HTML: expected String; use to String for numbers"))
}
fn variant(e: &mut Engine, v: &V) -> Result<(Rc<str>, Vec<V>)> {
    match &*e.force(v)? {
        Value::Variant { tag, fields, .. } => Ok((tag.clone(), fields.clone())),
        _ => fail("expected a command or subscription"),
    }
}
fn record(fields: Vec<(&str, V)>) -> V {
    Rc::new(Value::Record(fields.into_iter().map(|(k, v)| (Rc::from(k), v)).collect()))
}
fn number(n: f64) -> V {
    if n.fract() == 0.0 && n.abs() < 9007199254740992.0 { int(n as i64) } else { measured(n) }
}
// What the browser measures is a Float, as Elm's, even when it is whole.
fn measured(n: f64) -> V {
    num(crate::numbers::Numeric::Float(n))
}
fn field(fields: &[(Rc<str>, V)], key: &str) -> Option<V> {
    fields.iter().find(|(k, _)| &**k == key).map(|(_, v)| v.clone())
}
fn file_value(f: &Json) -> V {
    let s = |k: &str| string(f.get(k).and_then(|x| x.str()).unwrap_or(""));
    record(vec![("name", s("name")), ("size", number(f.get("size").and_then(|x| x.num()).unwrap_or(0.0))), ("mime", s("mime")), ("url", s("url"))])
}
fn event_value(info: &Json) -> V {
    let s = |k: &str| string(info.get(k).and_then(|x| x.str()).unwrap_or(""));
    let n = |k: &str| measured(info.get(k).and_then(|x| x.num()).unwrap_or(0.0));
    let files = info.get("files").map(|f| f.arr().iter().map(file_value).collect()).unwrap_or_default();
    record(vec![("value", s("value")), ("checked", boolean(info.get("checked").is_some_and(|c| c.bool()))), ("key", s("key")), ("pageX", n("pageX")), ("pageY", n("pageY")), ("files", list_of(files))])
}

const UNSAFE_TAGS: [&str; 8] = ["script", "iframe", "object", "embed", "base", "meta", "link", "foreignobject"];
const VOID_TAGS: [&str; 4] = ["input", "br", "hr", "img"];

impl Page {
    fn request(&mut self, kind: &str, fields: Vec<(&str, String)>, waiting: Option<Waiting>) {
        let token = self.next_token;
        self.next_token += 1;
        if let Some(w) = waiting {
            self.waiting.insert(token, w);
        }
        let mut out = format!("{{\"kind\":{},\"token\":{}", json::quote(kind), token);
        for (k, v) in fields {
            out.push_str(&format!(",{}:{}", json::quote(k), v));
        }
        out.push('}');
        unsafe { host_command(out.as_ptr(), out.len()) };
    }
    // An element's [model, command].
    fn pair(&mut self, v: &V, what: &str) -> Result<(V, V)> {
        let items = self.engine.elements(v)?;
        if items.len() != 2 {
            return fail(format!("{what} must give [model,command]"));
        }
        Ok((self.engine.force(&items[0])?, items[1].clone()))
    }
    fn start_app(&mut self, program: &V) -> Result<()> {
        let e = &mut self.engine;
        let (tag, fields) = match &*e.force(program)? {
            Value::Variant { tag, fields, .. } => (tag.clone(), fields.clone()),
            _ => return fail("main must be a view or a browser program (browser.sandbox or browser.element)"),
        };
        if matches!(&*tag, "HtmlText" | "HtmlElement" | "HtmlSketch") {
            self.app = Some(App { model: nil(), update: nil(), view: nil(), subscriptions_of: None, fixed: Some(program.clone()), handlers: vec![], subscriptions: vec![] });
            return Ok(());
        }
        if !matches!(&*tag, "BrowserSandbox" | "BrowserElement") {
            return fail("main must be a view or a browser program (browser.sandbox or browser.element)");
        }
        let element = &*tag == "BrowserElement";
        let what = if element { "element" } else { "sandbox" };
        let spec = match &*e.force(&fields[0])? {
            Value::Record(f) => f.clone(),
            _ => return fail(format!("{what} expects [init = ..., update = ..., view = ...{}]", if element { ", subscriptions = ..." } else { "" })),
        };
        let get = |k: &str| field(&spec, k).ok_or_else(|| runtime(format!("HTML: {what} is missing '{k}'")));
        let update = e.force(&get("update")?)?;
        let view = e.force(&get("view")?)?;
        if element {
            let subscriptions_of = Some(e.force(&get("subscriptions")?)?);
            let init = get("init")?;
            self.app = Some(App { model: nil(), update, view, subscriptions_of, fixed: None, handlers: vec![], subscriptions: vec![] });
            let (model, command) = self.pair(&init, "init")?;
            self.app.as_mut().unwrap().model = model;
            self.run(&command)?;
        } else {
            let model = e.force(&get("init")?)?;
            self.app = Some(App { model, update, view, subscriptions_of: None, fixed: None, handlers: vec![], subscriptions: vec![] });
        }
        Ok(())
    }
    // A message applied. A failed update keeps the model it had.
    fn send(&mut self, message: V) -> Result<()> {
        let app = self.app.as_ref().ok_or_else(|| runtime("no app is running"))?;
        let (update, old, element) = (app.update.clone(), app.model.clone(), app.subscriptions_of.is_some());
        let f = self.engine.apply_value(&update, message)?;
        let next = self.engine.apply_value(&f, old)?;
        if element {
            let (model, command) = self.pair(&next, "update")?;
            self.app.as_mut().unwrap().model = model;
            self.run(&command)?;
        } else {
            let model = self.engine.force(&next)?;
            self.app.as_mut().unwrap().model = model;
        }
        Ok(())
    }
    // A command: none, a batch, a task, an HTTP request, a file picker or
    // download, the viewport; what waits for the page is asked of it.
    fn run(&mut self, command: &V) -> Result<()> {
        let (tag, f) = variant(&mut self.engine, command)?;
        match &*tag {
            "EffectNone" => {}
            "EffectBatch" => {
                for each in self.engine.elements(&f[0])? {
                    self.run(&each)?;
                }
            }
            "TaskPerform" => self.request("defer", vec![], Some(Waiting::Task(f[0].clone(), f[1].clone()))),
            "TaskAttempt" => self.request("defer", vec![], Some(Waiting::Attempt(f[0].clone(), f[1].clone(), f[2].clone()))),
            "HttpGet" => {
                let url = text(&mut self.engine, &f[0])?;
                let expect = match &*self.engine.force(&f[1])? {
                    Value::Record(fields) => fields.clone(),
                    _ => vec![],
                };
                let json_wanted = match field(&expect, "json") {
                    Some(j) => matches!(&*self.engine.force(&j)?, Value::Bool(true)),
                    None => return fail("http.get expects an expectation"),
                };
                let (success, failure) = (field(&expect, "success").unwrap_or_else(nil), field(&expect, "failure").unwrap_or_else(nil));
                let quoted = json::quote(&url);
                self.request("http", vec![("url", quoted)], Some(Waiting::Http { json: json_wanted, success, failure, url }));
            }
            "FileSelect" => {
                let mut mimes = vec![];
                for m in self.engine.elements(&f[0])? {
                    mimes.push(json::quote(&text(&mut self.engine, &m)?));
                }
                let multiple = matches!(&*self.engine.force(&f[1])?, Value::Bool(true));
                self.request("select", vec![("mimes", format!("[{}]", mimes.join(","))), ("multiple", multiple.to_string())], Some(Waiting::Files(f[2].clone())));
            }
            "FileDownload" => {
                let (name, mime, content) = (text(&mut self.engine, &f[0])?, text(&mut self.engine, &f[1])?, text(&mut self.engine, &f[2])?);
                self.request("download", vec![("name", json::quote(&name)), ("mime", json::quote(&mime)), ("content", json::quote(&content))], None);
            }
            "ViewportGet" => self.request("viewport", vec![], Some(Waiting::Viewport(f[0].clone()))),
            other => return fail(format!("unknown command {other}")),
        }
        Ok(())
    }
    // A command's answer: its message, applied.
    fn deliver(&mut self, token: u32, answer: &Json) -> Result<()> {
        let Some(waiting) = self.waiting.remove(&token) else { return Ok(()) };
        let message = match waiting {
            Waiting::Task(task, to_message) => {
                let r = self.engine.run_statement_value(task)?;
                self.engine.apply_value(&to_message, r)?
            }
            Waiting::Attempt(task, success, failure) => match self.engine.run_statement_value(task) {
                Ok(r) => self.engine.apply_value(&success, r)?,
                Err(e) => self.engine.apply_value(&failure, string(&e.message))?,
            },
            Waiting::Http { json: wanted, success, failure, url } => {
                let status = answer.get("status").and_then(|s| s.num()).unwrap_or(0.0);
                let body = answer.get("body").and_then(|b| b.str()).unwrap_or("").to_string();
                let failed = |e: &mut Engine, status: f64, reason: String| -> Result<V> {
                    let f = e.apply_value(&failure, int(status as i64))?;
                    e.apply_value(&f, string(&reason))
                };
                if let Some(error) = answer.get("error").and_then(|x| x.str()) {
                    failed(&mut self.engine, 0.0, error.to_string())?
                } else if !(200.0..300.0).contains(&status) {
                    failed(&mut self.engine, status, format!("{url} answered {status}"))?
                } else if wanted {
                    match crate::engine::from_json(&body, "fromJson") {
                        Ok(v) => self.engine.apply_value(&success, v)?,
                        Err(e) => failed(&mut self.engine, -1.0, e.message)?,
                    }
                } else {
                    self.engine.apply_value(&success, string(&body))?
                }
            }
            Waiting::Files(to_message) => {
                let files: Vec<V> = answer.get("files").map(|f| f.arr().iter().map(file_value).collect()).unwrap_or_default();
                if files.is_empty() {
                    return Ok(());
                }
                self.engine.apply_value(&to_message, list_of(files))?
            }
            Waiting::Viewport(to_message) => {
                let n = |k: &str| number(answer.get(k).and_then(|x| x.num()).unwrap_or(0.0));
                self.engine.apply_value(&to_message, record(vec![("width", n("width")), ("height", n("height"))]))?
            }
        };
        self.send(message)
    }
    // The subscriptions the model asks for, flattened, as JSON.
    fn subscriptions(&mut self) -> Result<String> {
        let Some(app) = &self.app else { return Ok("[]".into()) };
        let (Some(of), model) = (app.subscriptions_of.clone(), app.model.clone()) else { return Ok("[]".into()) };
        let wanted = self.engine.apply_value(&of, model)?;
        let mut found = vec![];
        self.visit(&wanted, &mut found)?;
        let out: Vec<String> = found.iter().map(|s| format!("{{\"key\":{},\"kind\":{},\"detail\":{}}}", json::quote(&s.key), json::quote(&s.kind), json::quote(&s.detail))).collect();
        self.app.as_mut().unwrap().subscriptions = found;
        Ok(format!("[{}]", out.join(",")))
    }
    fn visit(&mut self, v: &V, found: &mut Vec<Subscription>) -> Result<()> {
        let (tag, f) = variant(&mut self.engine, v)?;
        let mut add = |kind: &str, detail: String, to: &V| {
            let key = if detail.is_empty() { kind.to_string() } else { format!("{kind}:{detail}") };
            found.push(Subscription { key, kind: kind.to_string(), detail, to_message: to.clone() });
        };
        match &*tag {
            "EffectNone" => {}
            "EffectBatch" => {
                for each in self.engine.elements(&f[0])? {
                    self.visit(&each, found)?;
                }
            }
            "TimeEvery" => {
                let ms = match &*self.engine.force(&f[0])? {
                    Value::Num(n, _) => crate::numbers::as_float(n),
                    _ => return fail("every expects milliseconds"),
                };
                add("every", format!("{ms}"), &f[1]);
            }
            "FrameSub" => {
                let which = text(&mut self.engine, &f[0])?;
                add("frame", which, &f[1]);
            }
            "KeySub" => {
                let event = text(&mut self.engine, &f[0])?;
                add("key", event, &f[1]);
            }
            "MouseSub" => {
                let event = text(&mut self.engine, &f[0])?;
                add("mouse", event, &f[1]);
            }
            "ResizeSub" => add("resize", String::new(), &f[0]),
            "VisibilitySub" => add("visibility", String::new(), &f[0]),
            other => return fail(format!("unknown subscription {other}")),
        }
        Ok(())
    }
    // A subscription's message from what the page saw.
    fn notify(&mut self, key: &str, args: &Json) -> Result<()> {
        let app = self.app.as_ref().ok_or_else(|| runtime("no app is running"))?;
        let Some(s) = app.subscriptions.iter().find(|s| s.key == key) else { return Ok(()) };
        let measures = s.kind == "frame" && s.detail == "delta" || s.kind == "mouse";
        let mut message = s.to_message.clone();
        for a in args.arr() {
            let v = match a {
                Json::Num(n) => if measures { measured(*n) } else { number(*n) },
                Json::Str(t) => string(t),
                Json::Bool(b) => boolean(*b),
                _ => nil(),
            };
            message = self.engine.apply_value(&message, v)?;
        }
        self.send(message)
    }
    // A page event on handler id: its message, applied.
    fn event(&mut self, id: usize, info: &Json) -> Result<()> {
        let app = self.app.as_ref().ok_or_else(|| runtime("no app is running"))?;
        let message = match app.handlers.get(id) {
            Some(Handler::Message(m)) => m.clone(),
            Some(Handler::Input(f)) => {
                let f = f.clone();
                let value = info.get("value").and_then(|v| v.str()).unwrap_or("").to_string();
                self.engine.apply_value(&f, string(&value))?
            }
            Some(Handler::Event(f)) => {
                let f = f.clone();
                self.engine.apply_value(&f, event_value(info))?
            }
            None => return fail("unknown event handler"),
        };
        self.send(message)
    }
    // The view, as JSON.
    fn render(&mut self) -> Result<String> {
        let app = self.app.as_ref().ok_or_else(|| runtime("no app is running"))?;
        let tree = match &app.fixed {
            Some(v) => v.clone(),
            None => {
                let (view, model) = (app.view.clone(), app.model.clone());
                self.engine.apply_value(&view, model)?
            }
        };
        let mut handlers = vec![];
        self.sketches.clear();
        let mut out = String::new();
        self.node(&tree, &mut handlers, &mut out)?;
        self.app.as_mut().unwrap().handlers = handlers;
        Ok(out)
    }
    fn node(&mut self, v: &V, handlers: &mut Vec<Handler>, out: &mut String) -> Result<()> {
        let (tag, f) = match &*self.engine.force(v)? {
            Value::Variant { tag, fields, .. } => (tag.clone(), fields.clone()),
            _ => return fail("view must return text or an HTML element"),
        };
        match &*tag {
            "HtmlText" => {
                let t = text(&mut self.engine, &f[0])?;
                out.push_str(&format!("{{\"text\":{}}}", json::quote(&t)));
                return Ok(());
            }
            "HtmlSketch" => {
                self.sketches.push(f[0].clone());
                out.push_str(&format!("{{\"sketch\":{}}}", self.sketches.len() - 1));
                return Ok(());
            }
            "HtmlElement" if f.len() == 3 => {}
            _ => return fail("invalid HTML node"),
        }
        let name = text(&mut self.engine, &f[0])?;
        let mut chars = name.chars();
        if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-') || UNSAFE_TAGS.contains(&name.to_lowercase().as_str()) {
            return fail(format!("unsupported element '{name}'"));
        }
        let (mut attributes, mut styles, mut events, mut prevented) = (vec![], vec![], vec![], vec![]);
        for item in self.engine.elements(&f[1])? {
            let (attr, a) = match &*self.engine.force(&item)? {
                Value::Variant { tag, fields, .. } => (tag.clone(), fields.clone()),
                _ => return fail("invalid attribute"),
            };
            let mut handle = |event: &str, h: Handler, events: &mut Vec<String>| {
                events.push(format!("{}:{}", json::quote(event), handlers.len()));
                handlers.push(h);
            };
            match &*attr {
                "HtmlClick" => handle("click", Handler::Message(a[0].clone()), &mut events),
                "HtmlSubmit" => {
                    handle("submit", Handler::Message(a[0].clone()), &mut events);
                    prevented.push(json::quote("submit"));
                }
                "HtmlInput" => {
                    let f = self.engine.force(&a[0])?;
                    handle("input", Handler::Input(f), &mut events);
                }
                "HtmlOn" => {
                    let event = text(&mut self.engine, &a[0])?;
                    if event.is_empty() || !event.chars().all(|c| c.is_ascii_lowercase()) {
                        return fail(format!("unsupported event '{event}'"));
                    }
                    let f = self.engine.force(&a[1])?;
                    handle(&event, Handler::Event(f), &mut events);
                    if matches!(&*self.engine.force(&a[2])?, Value::Bool(true)) {
                        prevented.push(json::quote(&event));
                    }
                }
                "HtmlStyle" => {
                    let (k, v) = (text(&mut self.engine, &a[0])?, text(&mut self.engine, &a[1])?);
                    styles.push(format!("{}:{}", json::quote(&k), json::quote(&v)));
                }
                "HtmlAttr" => {
                    let key = text(&mut self.engine, &a[0])?;
                    let lower = key.to_lowercase();
                    let mut cs = key.chars();
                    let fine = cs.next().is_some_and(|c| c.is_ascii_alphabetic()) && cs.all(|c| c.is_ascii_alphanumeric() || ":_-".contains(c));
                    if !fine || lower.starts_with("on") || lower == "srcdoc" {
                        return fail(format!("unsupported attribute '{key}'"));
                    }
                    let raw = self.engine.force(&a[1])?;
                    let content = match &*raw {
                        Value::Bool(b) => b.to_string(),
                        _ => {
                            let t = text(&mut self.engine, &raw)?;
                            let squeezed: String = t.chars().filter(|c| *c as u32 > 0x20).collect::<String>().to_lowercase();
                            if ["href", "src", "action", "formaction", "xlink:href"].contains(&lower.as_str()) && ["javascript:", "vbscript:", "data:"].iter().any(|p| squeezed.starts_with(p)) {
                                return fail("unsafe URL attribute");
                            }
                            json::quote(&t)
                        }
                    };
                    attributes.push(format!("{}:{}", json::quote(&key), content));
                }
                other => return fail(format!("unknown attribute '{other}'")),
            }
        }
        out.push_str(&format!("{{\"tag\":{},\"attributes\":{{{}}},\"styles\":{{{}}},\"events\":{{{}}},\"prevented\":[{}],\"children\":[", json::quote(&name), attributes.join(","), styles.join(","), events.join(","), prevented.join(",")));
        let children = self.engine.elements(&f[2])?;
        if VOID_TAGS.contains(&name.to_lowercase().as_str()) && !children.is_empty() {
            return fail(format!("{name} cannot have children"));
        }
        for (n, child) in children.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            self.node(child, handlers, out)?;
        }
        out.push_str("]}");
        Ok(())
    }
}

// ---- the exports

fn answer(r: Result<String>) -> usize {
    keep(match r {
        Ok(t) => t,
        Err(e) => format!("{{\"error\":{}}}", json::quote(&describe(&e))),
    })
}
// A failure as the page shows it.
fn describe(e: &Error) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::cli::format_error(e, None, false);
    #[cfg(target_arch = "wasm32")]
    {
        let head = match e.kind {
            crate::error::Kind::Type => "type error",
            crate::error::Kind::Parse | crate::error::Kind::Lex => "parse error",
            _ => "runtime error",
        };
        match &e.hint {
            Some(h) => format!("{head}: {}\n  hint: {h}", e.message),
            None => format!("{head}: {}", e.message),
        }
    }
}
fn input(ptr: *mut u8, len: usize) -> String {
    let bytes = unsafe { Vec::from_raw_parts(ptr, len, len) };
    String::from_utf8_lossy(&bytes).into_owned()
}

#[no_mangle]
pub extern "C" fn apn_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}
#[no_mangle]
pub extern "C" fn apn_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

// Start a program: the JSON {source, modules} a build bundled. The answer:
// {"kind": "app"}, {"kind": "sketch", "sketch": n}, or {"error": ...}.
#[no_mangle]
pub extern "C" fn apn_start(ptr: *mut u8, len: usize) -> usize {
    let payload = input(ptr, len);
    let engine = match Engine::new(true) {
        Ok(e) => e,
        Err(e) => {
            let page = Box::new(Page { engine: Engine::new(false).expect("an engine"), app: None, waiting: BTreeMap::new(), next_token: 0, sketches: vec![], queued: vec![] });
            unsafe { PAGE = Some(Box::into_raw(page)) };
            return answer(Err(e));
        }
    };
    let page = Box::new(Page { engine, app: None, waiting: BTreeMap::new(), next_token: 0, sketches: vec![], queued: vec![] });
    unsafe { PAGE = Some(Box::into_raw(page)) };
    answer(start(&payload))
}
fn start(payload: &str) -> Result<String> {
    let p = page();
    let given = json::parse(payload).map_err(|m| runtime(format!("a program's bundle: {m}")))?;
    let source = given.get("source").and_then(|s| s.str()).unwrap_or("").to_string();
    let mut modules = BTreeMap::new();
    if let Some(Json::Obj(entries)) = given.get("modules") {
        for (k, v) in entries {
            modules.insert(k.clone(), v.str().unwrap_or("").to_string());
        }
    }
    p.engine.files.bundle = Some(Rc::new(modules));
    p.engine.source_dir = "/app".into();
    p.engine.program_dir = "/app".into();
    p.engine.echo = true;
    p.engine.file = true;
    p.engine.run(&source)?;
    let main = p.engine.bound_value("main").ok_or_else(|| runtime("APN browser app must define main"))?;
    let value = p.engine.force(&main)?;
    if let Value::Variant { tag, .. } = &*value {
        if &**tag == "P5Sketch" {
            p.sketches = vec![value.clone()];
            return Ok("{\"kind\":\"sketch\",\"sketch\":0}".into());
        }
    }
    p.start_app(&value)?;
    Ok("{\"kind\":\"app\"}".into())
}
#[no_mangle]
pub extern "C" fn apn_render() -> usize {
    answer(page().render())
}
#[no_mangle]
pub extern "C" fn apn_subscriptions() -> usize {
    answer(page().subscriptions())
}
// A page event: handler id and what the page saw, as JSON.
#[no_mangle]
pub extern "C" fn apn_event(id: usize, ptr: *mut u8, len: usize) -> usize {
    let info = json::parse(&input(ptr, len)).unwrap_or(Json::Null);
    answer(page().event(id, &info).map(|()| "{}".into()))
}
// A subscription fired: its key and the values the page measured, as JSON.
#[no_mangle]
pub extern "C" fn apn_notify(key: *mut u8, key_len: usize, ptr: *mut u8, len: usize) -> usize {
    let key = input(key, key_len);
    let args = json::parse(&input(ptr, len)).unwrap_or(Json::Arr(vec![]));
    answer(page().notify(&key, &args).map(|()| "{}".into()))
}
// A command's answer.
#[no_mangle]
pub extern "C" fn apn_deliver(token: u32, ptr: *mut u8, len: usize) -> usize {
    let a = json::parse(&input(ptr, len)).unwrap_or(Json::Null);
    answer(page().deliver(token, &a).map(|()| "{}".into()))
}
// A message a sketch sent its view's program (p.send).
pub fn send_message(message: V) -> Result<()> {
    page().send(message)
}

// ---- sketches (see p5.rs)

thread_local! {
    static ANSWER: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
// The page's answer to a request (host_p5), which it wrote with apn_answer.
pub fn host_answer(_len: usize) -> String {
    ANSWER.with(|a| std::mem::take(&mut *a.borrow_mut()))
}
#[no_mangle]
pub extern "C" fn apn_answer(ptr: *mut u8, len: usize) {
    let text = input(ptr, len);
    ANSWER.with(|a| *a.borrow_mut() = text);
}
pub fn queue_message(message: V) -> Result<()> {
    let p = page();
    if p.app.is_none() {
        return Err(runtime("p5: send needs a canvas inside a browser program (p5.canvas)"));
    }
    p.queued.push(message);
    Ok(())
}
// A sketch's callback record: a program's (p5.sketch) or a view's canvas.
fn callbacks(n: usize) -> Result<Vec<(Rc<str>, V)>> {
    let p = page();
    let v = p.sketches.get(n).cloned().ok_or_else(|| runtime("p5: no such sketch"))?;
    let v = p.engine.force(&v)?;
    let v = match &*v {
        Value::Variant { tag, fields, .. } if &**tag == "P5Sketch" => p.engine.force(&fields[0])?,
        _ => v,
    };
    let Value::Record(fields) = &*v else { return Err(runtime("p5: a sketch expects a callback record")) };
    for (k, _) in fields {
        if &**k != "preload" && !crate::p5::P5_EVENTS.contains(&&**k) {
            return Err(runtime(format!("p5: unknown callback '{k}'")));
        }
    }
    Ok(fields.clone())
}
// The events a sketch's p5 reports, and the objects its preload names.
#[no_mangle]
pub extern "C" fn apn_sketch(n: usize) -> usize {
    answer((|| {
        let fields = callbacks(n)?;
        let events: Vec<String> = crate::p5::P5_EVENTS.iter().map(|k| json::quote(k)).collect();
        let mut preload = vec![];
        if let Some((_, list)) = fields.iter().find(|(k, _)| &**k == "preload") {
            let e = &mut page().engine;
            for item in e.elements(list)? {
                preload.push(crate::p5::encode(e, &item)?);
            }
        }
        Ok(format!("{{\"events\":[{}],\"preload\":[{}]}}", events.join(","), preload.join(",")))
    })())
}
// A sketch's callback run with its p; what it gives (a Bool for p5), and
// whether a message it sent changed the view's program.
#[no_mangle]
pub extern "C" fn apn_sketch_dispatch(n: usize, ptr: *mut u8, len: usize) -> usize {
    let event = input(ptr, len);
    answer((|| {
        let fields = callbacks(n)?;
        let Some((_, callback)) = fields.iter().find(|(k, _)| **k == *event) else { return Ok("{}".into()) };
        let p = page();
        let applied = p.engine.apply_value(callback, crate::p5::sketch_record())?;
        let result = p.engine.run_statement_value(applied)?;
        let result = p.engine.force(&result)?;
        let value = match &*result {
            Value::Bool(b) => b.to_string(),
            _ => "null".into(),
        };
        let queued = std::mem::take(&mut p.queued);
        let changed = !queued.is_empty();
        for m in queued {
            p.send(m)?;
        }
        Ok(format!("{{\"value\":{value},\"changed\":{changed}}}"))
    })())
}
// An APN function p5 calls back, given p5's arguments (or the sketch's p
// when it gives none): what it gives, as JSON.
#[no_mangle]
pub extern "C" fn apn_call(n: usize, ptr: *mut u8, len: usize) -> usize {
    let args = json::parse(&input(ptr, len)).unwrap_or(Json::Arr(vec![]));
    answer((|| {
        let f = crate::p5::CROSSING.with(|c| c.borrow().functions.get(n).cloned()).ok_or_else(|| runtime("p5: no such function"))?;
        let e = &mut page().engine;
        let given: Vec<V> = if args.arr().is_empty() { vec![crate::p5::sketch_record()] } else { args.arr().iter().map(crate::p5::decode).collect() };
        let mut r = f;
        for a in given {
            r = e.apply_value(&r, a)?;
        }
        let r = e.run_statement_value(r)?;
        Ok(format!("{{\"value\":{}}}", crate::p5::encode(e, &r)?))
    })())
}
// How the page makes an object a description names: its maker and arguments.
#[no_mangle]
pub extern "C" fn apn_description(n: usize) -> usize {
    answer((|| {
        let (make, args) = crate::p5::CROSSING.with(|c| c.borrow().descriptions.get(n).map(|(m, a, _)| (m.clone(), a.clone()))).ok_or_else(|| runtime("p5: no such object"))?;
        let parts = crate::p5::encode_args(&mut page().engine, &make, &args)?;
        Ok(format!("{{\"make\":{},\"args\":[{}]}}", json::quote(&make), parts.join(",")))
    })())
}

// A source colored for the examples editor: HTML spans by token type.
#[no_mangle]
pub extern "C" fn apn_highlight(ptr: *mut u8, len: usize) -> usize {
    let source = input(ptr, len);
    keep(crate::highlight::html(&source))
}
