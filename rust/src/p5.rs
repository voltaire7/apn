// p5.js sketches (docs/p5.md, src/p5.ts): the fields of a sketch's p and of
// the objects p5 makes, and how APN values cross to the page's p5 and back.
// The page (web/runtime.js) holds the p5 objects; APN holds each as a record
// whose methods ask the page (a handle), or, for one p5Object describes, how
// to make it (a description the page makes once per sketch). A function given
// to p5 crosses as a number the page calls back with (apn_call).

use crate::engine::Engine;
use crate::error::{runtime, Result};
use crate::json::{self, Json};
use crate::value::*;
use std::rc::Rc;

// A sketch's methods, curried by the arity shown; one taking none is an
// action field (p.noStroke).
pub const P5_METHODS: &[(&str, usize)] = &[
    ("createCanvas", 2), ("resizeCanvas", 2), ("noCanvas", 0), ("background", 1), ("clear", 0), ("pixelDensity", 1),
    ("describe", 1), ("describeElement", 2), ("textOutput", 0), ("noSmooth", 0),
    ("fill", 1), ("noFill", 0), ("stroke", 1), ("noStroke", 0), ("strokeWeight", 1), ("strokeCap", 1), ("strokeJoin", 1),
    ("circle", 3), ("ellipse", 4), ("rect", 4), ("square", 3), ("line", 4), ("point", 2),
    ("triangle", 6), ("quad", 8), ("arc", 6), ("bezier", 8),
    ("beginShape", 0), ("vertex", 2), ("splineVertex", 2), ("splineProperty", 2), ("endShape", 0),
    ("push", 0), ("pop", 0), ("translate", 2), ("rotate", 1), ("scale", 1), ("rotateX", 1), ("rotateY", 1), ("rotateZ", 1),
    ("text", 3), ("textSize", 1), ("textAlign", 1), ("textFont", 1), ("textStyle", 1), ("textWidth", 1),
    ("rectMode", 1), ("ellipseMode", 1), ("angleMode", 1), ("colorMode", 1), ("imageMode", 1),
    ("color", 1), ("lerpColor", 3), ("red", 1), ("green", 1), ("blue", 1), ("alpha", 1), ("hue", 1), ("saturation", 1), ("brightness", 1),
    ("frameRate", 1), ("noLoop", 0), ("loop", 0), ("redraw", 0), ("isLooping", 0),
    ("random", 2), ("randomGaussian", 0), ("randomSeed", 1), ("noise", 1), ("noiseSeed", 1),
    ("millis", 0), ("second", 0), ("minute", 0), ("hour", 0), ("day", 0), ("month", 0), ("year", 0),
    ("cursor", 1), ("noCursor", 0), ("keyIsDown", 1),
    ("image", 3), ("tint", 1), ("noTint", 0), ("copy", 9), ("get", 2), ("set", 3), ("loadPixels", 0), ("updatePixels", 0), ("filter", 1),
    ("box", 3), ("plane", 2), ("sphere", 1), ("torus", 2), ("cylinder", 2), ("cone", 2), ("ellipsoid", 3), ("model", 1),
    ("camera", 9), ("perspective", 4), ("ortho", 6), ("orbitControl", 0), ("lights", 0),
    ("ambientLight", 1), ("directionalLight", 4), ("pointLight", 4), ("spotLight", 10),
    ("normalMaterial", 0), ("ambientMaterial", 1), ("specularMaterial", 1), ("emissiveMaterial", 1), ("shininess", 1),
    ("texture", 1), ("textureMode", 1), ("textureWrap", 1), ("shader", 1), ("resetShader", 0),
    ("getItem", 1), ("storeItem", 2), ("saveJSON", 2), ("saveStrings", 3),
];
// The methods of the objects p5 makes, by the same rules.
pub const OBJECT_METHODS: &[(&str, usize)] = &[
    ("loadPixels", 0), ("updatePixels", 0), ("get", 2), ("set", 3), ("mask", 1), ("resize", 2), ("copy", 9), ("filter", 1),
    ("play", 0), ("pause", 0), ("stop", 0), ("loop", 0), ("noLoop", 0), ("hide", 0), ("show", 0), ("volume", 1), ("speed", 1),
    ("size", 2), ("showControls", 0), ("attribute", 2), ("time", 0),
    ("setUniform", 2), ("begin", 0), ("end", 0), ("normalize", 0),
];
// An object's properties, read when used (actions).
const OBJECT_PROPERTIES: &[&str] = &["width", "height", "color", "depth", "duration"];
pub const P5_OBJECTS: [&str; 17] = ["loadImage", "loadFont", "loadModel", "createImage", "createGraphics", "createVideo", "createAudio",
    "createCapture", "createShader", "createFilterShader", "createFramebuffer", "buildGeometry",
    "baseFilterShader", "baseColorShader", "baseMaterialShader", "baseNormalShader", "modify"];
pub const P5_EVENTS: [&str; 19] = ["setup", "draw", "mousePressed", "mouseReleased", "mouseClicked", "mouseMoved", "mouseDragged",
    "doubleClicked", "mouseWheel", "keyPressed", "keyReleased", "keyTyped", "windowResized", "touchStarted", "touchMoved", "touchEnded",
    "deviceMoved", "deviceTurned", "deviceShaken"];
const NUMBER_PROPERTIES: &[&str] = &["width", "height", "windowWidth", "windowHeight", "displayWidth", "displayHeight",
    "mouseX", "mouseY", "pmouseX", "pmouseY", "keyCode", "frameCount", "deltaTime",
    "accelerationX", "accelerationY", "accelerationZ", "pAccelerationX", "pAccelerationY", "pAccelerationZ",
    "rotationX", "rotationY", "rotationZ", "PI", "TWO_PI", "HALF_PI", "QUARTER_PI"];
const BOOL_PROPERTIES: &[&str] = &["mouseIsPressed", "keyIsPressed"];
const STRING_PROPERTIES: &[&str] = &["key", "code"];
const CONSTANTS: &[&str] = &["mouseButton",
    "CENTER", "CORNER", "CORNERS", "RADIUS", "LEFT", "RIGHT", "TOP", "BOTTOM", "BASELINE",
    "CLOSE", "CHORD", "PIE", "OPEN", "RGB", "HSB", "HSL", "DEGREES", "RADIANS", "P2D", "WEBGL",
    "POINTS", "LINES", "TRIANGLES", "TRIANGLE_STRIP", "TRIANGLE_FAN", "QUADS", "QUAD_STRIP",
    "NORMAL", "IMAGE", "REPEAT", "CLAMP", "MIRROR", "ROUND", "SQUARE", "PROJECT", "BOLD", "ITALIC",
    "GRAY", "INVERT", "THRESHOLD", "BLUR", "POSTERIZE", "OPAQUE", "ERODE", "DILATE", "COVER", "CONTAIN", "VIDEO", "AUDIO",
    "UP_ARROW", "DOWN_ARROW", "LEFT_ARROW", "RIGHT_ARROW", "ENTER", "RETURN", "ESCAPE", "BACKSPACE", "DELETE", "SHIFT",
    "CONTROL", "OPTION", "ALT", "TAB", "ARROW", "CROSS", "HAND", "MOVE", "TEXT", "WAIT"];

fn properties() -> impl Iterator<Item = &'static str> {
    NUMBER_PROPERTIES.iter().chain(BOOL_PROPERTIES).chain(STRING_PROPERTIES).chain(CONSTANTS).copied()
}
fn property_type(name: &str) -> &'static str {
    if NUMBER_PROPERTIES.contains(&name) {
        "Number"
    } else if BOOL_PROPERTIES.contains(&name) {
        "Bool"
    } else if STRING_PROPERTIES.contains(&name) {
        "String"
    } else {
        "Dynamic"
    }
}

// The Sketch type: its properties typed, its methods Dynamic.
pub fn sketch_type() -> V {
    let mut fields: Vec<(Rc<str>, V)> = vec![];
    for (name, _) in P5_METHODS.iter().chain(BINDING_METHODS).chain(&[("call", 2)]) {
        fields.push(((*name).into(), type_named("Dynamic")));
    }
    for p in properties() {
        fields.push((p.into(), type_named(property_type(p))));
    }
    Rc::new(Value::Record(fields))
}

fn fail<T>(message: impl AsRef<str>) -> Result<T> {
    Err(runtime(format!("p5: {}", message.as_ref())))
}

// What a method's target is, as the page reads it: the running sketch's p,
// an object a description makes, or a handle to one the page holds.
#[derive(Clone)]
pub enum Target {
    Sketch,
    Description(usize),
    Handle(usize),
}
impl Target {
    fn json(&self) -> String {
        match self {
            Target::Sketch => "\"p\"".into(),
            Target::Description(n) => format!("{{\"$object\":{n}}}"),
            Target::Handle(n) => format!("{{\"$handle\":{n}}}"),
        }
    }
}

// The values that cross to the page by number: descriptions, handles and
// functions; by the record's address, which record each is.
#[derive(Default)]
pub struct Crossing {
    pub descriptions: Vec<(String, Vec<V>, V)>,
    pub handles: Vec<V>,
    pub functions: Vec<V>,
    which: std::collections::HashMap<usize, (std::rc::Weak<Value>, Target)>,
}
thread_local! {
    pub static CROSSING: std::cell::RefCell<Crossing> = std::cell::RefCell::new(Crossing::default());
}
fn target_of(v: &V) -> Option<Target> {
    CROSSING.with(|c| c.borrow().which.get(&(Rc::as_ptr(v) as usize)).filter(|(w, _)| w.upgrade().is_some_and(|x| Rc::ptr_eq(&x, v))).map(|(_, t)| t.clone()))
}

// A method of a target as a record field: a curried function whose last
// argument makes an action, or an action when it takes nothing.
fn method(target: &Target, name: &str, arity: usize, call: bool) -> V {
    let kind = NativeKind::Host { target: target.json().into(), method: name.into(), call };
    if arity == 0 {
        let (t, m) = (target.json(), name.to_string());
        return Rc::new(Value::Io(Rc::new(move |e: &mut Engine| Ok(IoStep::Done(ask(e, &t, &m, &[], call)?)))));
    }
    Rc::new(Value::Native(Native { kind, arity }, vec![]))
}
fn object_record(target: Target) -> V {
    // (Every method and property, each once; a property, a framebuffer's
    // color, is read when used, an action.)
    let mut fields: Vec<(Rc<str>, V)> = vec![];
    let mut seen: Vec<&str> = vec![];
    let names = P5_METHODS.iter().chain(OBJECT_METHODS).map(|(n, a)| (*n, *a)).chain(OBJECT_PROPERTIES.iter().map(|n| (*n, 0)));
    for (name, arity) in names {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let field = if OBJECT_PROPERTIES.contains(&name) {
            let (t, m) = (target.json(), name.to_string());
            Rc::new(Value::Io(Rc::new(move |e: &mut Engine| Ok(IoStep::Done(property(e, &t, &m)?)))))
        } else {
            method(&target, name, arity, false)
        };
        fields.push((name.into(), field));
    }
    fields.push(("call".into(), method(&target, "call", 2, true)));
    let record = Rc::new(Value::Record(fields));
    CROSSING.with(|c| c.borrow_mut().which.insert(Rc::as_ptr(&record) as usize, (Rc::downgrade(&record), target)));
    record
}

// p5Object make args: an object a sketch makes the first time it uses it.
pub fn object(make: &str, args: Vec<V>) -> Result<V> {
    if !P5_OBJECTS.contains(&make) {
        return fail(format!("unknown object maker '{make}'"));
    }
    let n = CROSSING.with(|c| c.borrow().descriptions.len());
    let record = object_record(Target::Description(n));
    CROSSING.with(|c| c.borrow_mut().descriptions.push((make.to_string(), args, record.clone())));
    Ok(record)
}

// The sketch's p: its methods, call, send, prompt, and its properties read
// when a callback uses them.
pub fn sketch_record() -> V {
    let t = Target::Sketch;
    let mut fields: Vec<(Rc<str>, V)> = vec![];
    for (name, arity) in P5_METHODS {
        fields.push(((*name).into(), method(&t, name, *arity, false)));
    }
    for (name, arity) in BINDING_METHODS {
        fields.push(((*name).into(), method(&t, name, *arity, false)));
    }
    fields.push(("call".into(), method(&t, "call", 2, true)));
    for p in properties() {
        let name = p.to_string();
        fields.push((p.into(), deferred(move |e| {
            let v = property(e, "\"p\"", &name)?;
            // (A typed property p5 has not set reads as 0, "" or False.)
            Ok(if matches!(&*v, Value::Nil) {
                match property_type(&name) {
                    "Number" => int(0),
                    "String" => string(""),
                    "Bool" => boolean(false),
                    _ => v,
                }
            } else {
                v
            })
        })));
    }
    Rc::new(Value::Record(fields))
}

// A value as the page's p5 takes it, JSON with numbered crossings.
pub fn encode(e: &mut Engine, v: &V) -> Result<String> {
    let x = e.force(v)?;
    if let Some(t) = target_of(&x) {
        return Ok(t.json());
    }
    Ok(match &*x {
        Value::Str(..) => json::quote(&e.text_of(&x)?),
        Value::Char(c) => json::quote(&c.to_string()),
        Value::Bool(b) => b.to_string(),
        Value::Num(n, _) => {
            if let crate::numbers::Numeric::Int(k) = n {
                match k.to_i64().filter(|i| i.unsigned_abs() <= 9007199254740991) {
                    Some(i) => i.to_string(),
                    None => return fail("integer exceeds JavaScript's safe range; use inexact explicitly"),
                }
            } else {
                let f = crate::numbers::as_float(n);
                if f.is_finite() { format!("{f}") } else { "null".into() }
            }
        }
        Value::Nil | Value::Cons(..) => {
            let mut parts = vec![];
            for item in e.elements(&x)? {
                parts.push(encode(e, &item)?);
            }
            format!("[{}]", parts.join(","))
        }
        Value::Record(fields) => {
            let mut parts = vec![];
            for (k, f) in fields.clone() {
                parts.push(format!("{}:{}", json::quote(&k), encode(e, &f)?));
            }
            format!("{{{}}}", parts.join(","))
        }
        Value::Map(pairs) => {
            let mut parts = vec![];
            for (k, f) in pairs.clone() {
                let key = e.force(&k)?;
                let key = match &*key {
                    Value::Str(..) => e.text_of(&key)?,
                    _ => crate::show::render(e, &key, true)?,
                };
                parts.push(format!("{}:{}", json::quote(&key), encode(e, &f)?));
            }
            format!("{{{}}}", parts.join(","))
        }
        // (A function p5 calls back: given p5's arguments, or the sketch's p.)
        Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) => {
            let n = CROSSING.with(|c| {
                let mut c = c.borrow_mut();
                c.functions.push(x.clone());
                c.functions.len() - 1
            });
            format!("{{\"$fn\":{n}}}")
        }
        _ => return fail("arguments must be numbers, strings, booleans, lists, records, HashMaps, functions or p5 objects"),
    })
}
// What the page's p5 gave, as an APN value; an object it holds, a record of
// its methods (one record per handle).
pub fn decode(j: &Json) -> V {
    match j {
        Json::Null => nil(),
        Json::Bool(b) => boolean(*b),
        Json::Num(n) => {
            if n.fract() == 0.0 && n.abs() <= 9007199254740991.0 { int(*n as i64) } else { num(crate::numbers::Numeric::Float(*n)) }
        }
        Json::Str(s) => string(s),
        Json::Arr(items) => list_of(items.iter().map(decode).collect()),
        Json::Obj(fields) => {
            if let Some(n) = fields.get("$handle").and_then(|h| h.num()) {
                let n = n as usize;
                if let Some(r) = CROSSING.with(|c| c.borrow().handles.get(n).cloned()) {
                    return r;
                }
                let record = object_record(Target::Handle(n));
                CROSSING.with(|c| {
                    let mut c = c.borrow_mut();
                    while c.handles.len() <= n {
                        c.handles.push(nil());
                    }
                    c.handles[n] = record.clone();
                });
                return record;
            }
            Rc::new(Value::Record(fields.iter().map(|(k, v)| (Rc::from(k.as_str()), decode(v))).collect()))
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "apn")]
extern "C" {
    // A p5 request to the page: its answer's length, at apn_result_ptr.
    fn host_p5(json: *const u8, len: usize) -> usize;
}
// The page's answer to a request, as JSON.
fn host(request: &str) -> Result<Json> {
    #[cfg(target_arch = "wasm32")]
    {
        let n = unsafe { host_p5(request.as_ptr(), request.len()) };
        let answer = crate::web::host_answer(n);
        let j = json::parse(&answer).map_err(runtime)?;
        if let Some(error) = j.get("error").and_then(|e| e.str()) {
            return fail(error);
        }
        return Ok(j.get("value").cloned().unwrap_or(Json::Null));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = request;
        fail("p5 runs in a browser: build the program with apn --html")
    }
}
// The methods that yield a value; the others yield [] (an action's result).
const RESULTS: &[&str] = &["random", "randomGaussian", "noise", "millis", "second", "minute", "hour", "day", "month", "year",
    "isLooping", "color", "lerpColor", "red", "green", "blue", "alpha", "hue", "saturation", "brightness", "textWidth",
    "get", "getItem", "keyIsDown", "time", "call", "prompt"];
// The functions whose string arguments may name a file the build bundled.
const ASSET_FUNCTIONS: &[&str] = &["loadImage", "loadFont", "loadModel", "createVideo", "createAudio", "cursor", "image", "texture"];
// Storage a sandboxed page may not use: nothing kept, nothing read.
const STORAGE: &[&str] = &["getItem", "storeItem"];
// The binding's own methods, which p5 does not have: the page asks the
// visitor (prompt), the sketch's view's program takes a message (send).
pub const BINDING_METHODS: &[(&str, usize)] = &[("prompt", 1), ("send", 1)];

// A method's arguments as the page takes them: a string an asset function
// is given may name a bundled file ($asset), and an image or texture given by
// path is one the page loads once and draws once loaded ($image).
pub fn encode_args(e: &mut Engine, name: &str, args: &[V]) -> Result<Vec<String>> {
    let mut parts = vec![];
    for (n, a) in args.iter().enumerate() {
        parts.push(if !ASSET_FUNCTIONS.contains(&name) {
            encode(e, a)?
        } else if n == 0 && matches!(name, "image" | "texture") && matches!(&*e.force(a)?, Value::Str(..)) {
            format!("{{\"$image\":{}}}", encode(e, a)?)
        } else {
            asset(e, a)?
        });
    }
    Ok(parts)
}
// A value whose strings (alone or in a list) may name bundled files.
fn asset(e: &mut Engine, v: &V) -> Result<String> {
    let x = e.force(v)?;
    match &*x {
        Value::Str(..) => Ok(format!("{{\"$asset\":{}}}", encode(e, &x)?)),
        Value::Nil | Value::Cons(..) => {
            let mut parts = vec![];
            for item in e.elements(&x)? {
                parts.push(asset(e, &item)?);
            }
            Ok(format!("[{}]", parts.join(",")))
        }
        _ => encode(e, &x),
    }
}
// A method called on a target: what it yields, or []. call takes the
// method's name and a list of its arguments and always yields p5's result.
pub fn ask(e: &mut Engine, target: &str, name: &str, args: &[V], call: bool) -> Result<V> {
    let (name, args): (String, Vec<V>) = if call {
        let n = e.text_of(&args[0]).map_err(|_| runtime("p5: call expects a method name string"))?;
        (n, e.elements(&args[1])?)
    } else {
        (name.to_string(), args.to_vec())
    };
    let binding = !call && BINDING_METHODS.iter().any(|(m, _)| *m == name);
    if !binding && !P5_METHODS.iter().chain(OBJECT_METHODS).any(|(m, _)| *m == name) {
        return fail(format!("unsupported method '{name}'"));
    }
    if binding && name == "send" {
        #[cfg(target_arch = "wasm32")]
        return crate::web::queue_message(args[0].clone()).map(|()| nil());
        #[cfg(not(target_arch = "wasm32"))]
        return fail("send needs a canvas inside a browser program (p5.canvas)");
    }
    let wanted = call || RESULTS.contains(&name.as_str());
    let parts = encode_args(e, &name, &args)?;
    let request = format!("{{\"target\":{target},\"method\":{},\"args\":[{}],\"result\":{wanted},\"binding\":{binding}}}", json::quote(&name), parts.join(","));
    match host(&request) {
        Ok(answer) if wanted => Ok(decode(&answer)),
        Ok(_) => Ok(nil()),
        Err(_) if STORAGE.contains(&name.as_str()) => Ok(nil()),
        Err(error) => Err(error),
    }
}
pub fn property(_e: &mut Engine, target: &str, name: &str) -> Result<V> {
    let answer = host(&format!("{{\"target\":{target},\"property\":{}}}", json::quote(name)))?;
    Ok(decode(&answer))
}
