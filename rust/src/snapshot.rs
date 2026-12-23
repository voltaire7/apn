// A program's snapshot (compile.rs writes it) read back, in an executable or
// a browser page: the definitions run again, which gives the values they
// gave (only actions have effects); what the actions gave is bound instead
// of running them; the cells' contents are put back; and the entry is an
// expression in the scope that makes.

use crate::ast::{TopLevel, E};
use crate::engine::Engine;
use crate::error::{mistyped, runtime, Result};
use crate::json::{self, Json};
use crate::value::*;
use std::collections::BTreeMap;
use std::rc::Rc;

pub fn read(text: &str) -> Result<Json> {
    json::parse(text).map_err(|m| runtime(format!("a program's bundle: {m}")))
}

// A snapshot's expression read back.
pub fn data_expression(text: &str) -> Result<E> {
    let program = crate::parser::parse(text)?;
    match program.statements.into_iter().next() {
        Some(TopLevel::Expr(e)) => Ok(e),
        _ => Err(runtime("a snapshot this runtime cannot read")),
    }
}

// The files a program was bundled with, which its engine reads instead of
// the host's.
pub fn open(engine: &mut Engine, given: &Json) {
    let files: BTreeMap<String, String> = match given.get("modules") {
        Some(Json::Obj(m)) => m.iter().map(|(k, v)| (k.clone(), v.str().unwrap_or("").to_string())).collect(),
        _ => BTreeMap::new(),
    };
    engine.files.bundle = Some(Rc::new(files));
    engine.source_dir = "/app".into();
    engine.program_dir = "/app".into();
    engine.echo = true;
}

// What was written of a value: its expression, or why it could not be.
fn outcome(j: &Json) -> std::result::Result<String, String> {
    match (j.get("value").and_then(|v| v.str()), j.get("unfit").and_then(|v| v.str())) {
        (Some(text), _) => Ok(text.to_string()),
        (_, Some(why)) => Err(why.to_string()),
        _ => Err("a snapshot this runtime cannot read".into()),
    }
}

// The snapshot's program defined in the engine: its entry.
pub fn restore(engine: &mut Engine, given: &Json) -> Result<E> {
    open(engine, given);
    let kept: BTreeMap<String, std::result::Result<String, String>> = match given.get("recorded") {
        Some(Json::Obj(m)) => m.iter().map(|(k, v)| (k.clone(), outcome(v))).collect(),
        _ => BTreeMap::new(),
    };
    if let Some(Json::Arr(sources)) = given.get("sources") {
        for s in sources {
            engine.replay(s.str().unwrap_or(""), &|n| kept.get(n).cloned())?;
        }
    }
    let scope = engine.program_scope();
    if let Some(Json::Arr(list)) = given.get("cells") {
        for c in list {
            let Json::Arr(parts) = c else { continue };
            let (Some(Json::Arr(path)), Some(value)) = (parts.first(), parts.get(1)) else { continue };
            let path: Vec<&str> = path.iter().filter_map(|p| p.str()).collect();
            let Some(mut v) = path.first().and_then(|n| scope.get(n)) else { continue };
            for k in &path[1..] {
                let x = engine.force(&v)?;
                let Value::Record(fields) = &*x else { break };
                let Some((_, f)) = fields.iter().find(|(n, _)| &**n == *k) else { break };
                v = f.clone();
            }
            // (The cell itself, not what it holds.)
            let x = engine.reference(&v)?;
            if let Value::Mutable(cell) = &*x {
                let contents = match outcome(value) {
                    Ok(text) => {
                        let e = data_expression(&text)?;
                        let made = engine.eval(&e, &scope)?;
                        engine.force(&made)?
                    }
                    Err(why) => deferred(move |_| Err(mistyped(why))),
                };
                *cell.borrow_mut() = contents;
            }
        }
    }
    data_expression(given.get("entry").and_then(|e| e.str()).unwrap_or(""))
}

// The constructor of what a page shows: a view, a browser program or a
// p5.js sketch.
pub fn page_tag(v: &Value) -> Result<Rc<str>> {
    match v {
        Value::Variant { tag, .. } if ["HtmlText", "HtmlElement", "HtmlSketch", "BrowserSandbox", "BrowserElement", "P5Sketch"].contains(&&**tag) => Ok(tag.clone()),
        _ => Err(runtime("a page shows a view, a browser program (browser.sandbox or browser.element) or a p5.js sketch")),
    }
}
