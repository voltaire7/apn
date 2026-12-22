// C interop (docs/c-interop.md): withLibrary opens a shared
// library, binds the functions a record of signatures names and closes it
// when its callback returns; allocate, peek, poke, offset and nullPointer
// work native memory. Dependency-free: dlopen and dlsym come from the C
// library, and a call passes its integer and float arguments in their
// register classes (the x86-64 System V and AArch64 conventions), so one
// call shape per result class serves every signature of up to six integer
// and eight float parameters.

use crate::engine::Engine;
use crate::error::Result;
use crate::numbers::{self, Numeric};
use crate::value::*;
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::rc::Rc;

pub struct Pointer {
    pub address: usize,
    // The allocation it points into, where APN made it, and how many bytes
    // remain from it.
    pub buffer: Option<Rc<RefCell<Vec<u8>>>>,
    pub length: Option<usize>,
    // The type an allocation holds (set writes one).
    pub element: Option<Rc<str>>,
    // The library it came from, once closed no longer usable.
    pub owner: Option<Rc<Cell<bool>>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(target_os = "linux", link(name = "dl"))]
extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *const c_char;
}
// (A browser opens no C library.)
#[cfg(target_arch = "wasm32")]
unsafe fn dlopen(_: *const c_char, _: c_int) -> *mut c_void {
    std::ptr::null_mut()
}
#[cfg(target_arch = "wasm32")]
unsafe fn dlsym(_: *mut c_void, _: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}
#[cfg(target_arch = "wasm32")]
unsafe fn dlclose(_: *mut c_void) -> c_int {
    0
}
#[cfg(target_arch = "wasm32")]
unsafe fn dlerror() -> *const c_char {
    c"C libraries open only in the command-line runtime".as_ptr()
}
const RTLD_NOW: c_int = 2;

fn fail<T>(message: impl AsRef<str>) -> Result<T> {
    Err(crate::error::runtime(format!("C interop: {}", message.as_ref())))
}

const TYPES: [&str; 15] = ["Int8", "UInt8", "Int16", "UInt16", "Int32", "UInt32", "Int64", "UInt64", "Float32", "Float", "Float64", "Bool", "Pointer", "String", "[]"];
fn width(name: &str) -> Option<usize> {
    Some(match name {
        "Int8" | "UInt8" | "Bool" => 1,
        "Int16" | "UInt16" => 2,
        "Int32" | "UInt32" | "Float32" => 4,
        "Int64" | "UInt64" | "Float" | "Float64" => 8,
        _ => return None,
    })
}

// A C-compatible type's name.
fn type_name(e: &mut Engine, v: &V) -> Result<String> {
    let t = e.force(v)?;
    if matches!(&*t, Value::Nil) {
        return Ok("[]".into());
    }
    match &*t {
        Value::Type(ty) if ty.family.is_none() && ty.arguments.is_empty() && TYPES.contains(&&*ty.name) => Ok(ty.name.to_string()),
        _ => fail("expected a C-compatible type (use fixed-width integers, Float, Bool, String, Pointer or [])"),
    }
}

// A result descriptor: a C type, or IO of one for a call that is an action.
fn result_of(e: &mut Engine, v: &V) -> Result<(String, bool)> {
    let t = e.force(v)?;
    match &*t {
        Value::Type(ty) if &*ty.name == "IO" && ty.family.is_none() && ty.arguments.len() == 1 => Ok((type_name(e, &ty.arguments[0])?, true)),
        _ => Ok((type_name(e, &t)?, false)),
    }
}

fn pointer(e: &mut Engine, v: &V) -> Result<Rc<Pointer>> {
    let x = e.force(v)?;
    let Value::Pointer(p) = &*x else { return fail("expected Pointer") };
    if p.owner.as_ref().is_some_and(|o| o.get()) {
        return fail("pointer belongs to a closed library");
    }
    Ok(p.clone())
}
fn make(address: usize, owner: Option<Rc<Cell<bool>>>) -> V {
    Rc::new(Value::Pointer(Rc::new(Pointer { address, buffer: None, length: None, element: None, owner })))
}
fn count(e: &mut Engine, v: &V) -> Result<usize> {
    match &*e.force(v)? {
        Value::Num(Numeric::Int(k), _) if !k.is_negative() => k.to_i64().map(|n| n as usize).map_or_else(|| fail("expected a nonnegative safe integer"), Ok),
        _ => fail("expected a nonnegative safe integer"),
    }
}

// An argument as the bits it passes: an integer register's, or a float
// register's (a Float32 in the low half).
enum Arg {
    Int(u64),
    Float(u64),
}
fn encode(e: &mut Engine, name: &str, v: &V, keep: &mut Vec<CString>) -> Result<Arg> {
    if name == "Pointer" {
        return Ok(Arg::Int(pointer(e, v)?.address as u64));
    }
    let x = e.force(v)?;
    if name == "Bool" {
        return match &*x {
            Value::Bool(b) => Ok(Arg::Int(*b as u64)),
            _ => fail("Bool argument expected"),
        };
    }
    if name == "String" {
        let text = match &*x {
            Value::Str(..) => e.text_of(&x)?,
            _ => return fail("String argument expected"),
        };
        if text.contains('\0') {
            return fail("C strings cannot contain an embedded NUL");
        }
        let c = CString::new(text).unwrap_or_default();
        let at = c.as_ptr() as u64;
        keep.push(c);
        return Ok(Arg::Int(at));
    }
    let n = match &*e.base_value(&x)? {
        Value::Num(n, _) => n.clone(),
        _ => return fail(format!("{name} argument must be numeric")),
    };
    let converted = numbers::cast_numeric(name, &n, false)?;
    Ok(match (name, converted) {
        ("Float32", Numeric::Float(f)) => Arg::Float((f as f32).to_bits() as u64),
        (_, Numeric::Float(f)) => Arg::Float(f.to_bits()),
        // (A UInt64 above Int64's range: its bits.)
        (_, Numeric::Int(k)) => Arg::Int(k.to_i64().map(|v| v as u64).or_else(|| k.to_string().parse::<u64>().ok()).unwrap_or(0)),
        _ => return fail(format!("{name} must convert to a C float")),
    })
}
fn typed(name: &str, n: Numeric) -> V {
    Rc::new(Value::Num(n, Some(name.into())))
}
// A result's bits as an APN value of its type.
fn decode(e: &mut Engine, name: &str, int: u64, float: u64, owner: Option<Rc<Cell<bool>>>) -> Result<V> {
    Ok(match name {
        "[]" => nil(),
        "Pointer" => make(int as usize, owner),
        "String" => {
            if int == 0 {
                return fail("C function returned a null String pointer");
            }
            let text = unsafe { CStr::from_ptr(int as *const c_char) }.to_string_lossy().into_owned();
            string(&text)
        }
        "Bool" => boolean(int as u8 != 0),
        "Float32" => typed("Float32", Numeric::Float(f32::from_bits(float as u32) as f64)),
        "Float" | "Float64" => {
            let f = f64::from_bits(float);
            if name == "Float" { num(Numeric::Float(f)) } else { typed(name, Numeric::Float(f)) }
        }
        _ => {
            let v: i128 = match name {
                "Int8" => int as u8 as i8 as i128,
                "UInt8" => int as u8 as i128,
                "Int16" => int as u16 as i16 as i128,
                "UInt16" => int as u16 as i128,
                "Int32" => int as u32 as i32 as i128,
                "UInt32" => int as u32 as i128,
                "Int64" => int as i64 as i128,
                _ => int as i128,
            };
            let _ = e;
            typed(name, Numeric::Int(crate::bigint::BigInt::parse_radix(&v.to_string(), 10).unwrap_or_else(|| crate::bigint::BigInt::from_i64(0))))
        }
    })
}

// The bytes from p on, size of them, after the checks a read or write needs.
fn checked(p: &Pointer, size: usize) -> Result<()> {
    if p.address == 0 {
        return fail("cannot dereference a null pointer");
    }
    if p.length.is_some_and(|l| size > l) {
        return fail("pointer access exceeds allocated memory");
    }
    Ok(())
}
fn read(p: &Pointer, name: &str) -> Result<(u64, u64)> {
    let size = width(name).unwrap_or(8);
    checked(p, size)?;
    let mut bytes = [0u8; 8];
    unsafe { std::ptr::copy_nonoverlapping(p.address as *const u8, bytes.as_mut_ptr(), size) };
    let bits = u64::from_ne_bytes(bytes);
    // (Native byte order; a narrower value in the low bytes on a little-endian host.)
    let bits = if cfg!(target_endian = "big") { bits >> (64 - 8 * size as u32) } else { bits };
    Ok((bits, bits))
}
fn write(p: &Pointer, name: &str, arg: &Arg) -> Result<()> {
    let size = width(name).unwrap_or(8);
    checked(p, size)?;
    let bits = match arg {
        Arg::Int(b) | Arg::Float(b) => *b,
    };
    let bytes = bits.to_ne_bytes();
    let from = if cfg!(target_endian = "big") { &bytes[8 - size..] } else { &bytes[..size] };
    unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), p.address as *mut u8, size) };
    Ok(())
}

type IntCall = extern "C" fn(u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> u64;
type FloatCall = extern "C" fn(u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> f64;

// A C function called with its arguments in their register classes.
fn call(symbol: *mut c_void, args: &[Arg], float_result: bool) -> Result<(u64, u64)> {
    if !(cfg!(target_arch = "x86_64") || cfg!(target_arch = "aarch64")) {
        return fail("calls need an x86-64 or AArch64 host");
    }
    let (mut ints, mut floats) = ([0u64; 6], [0f64; 8]);
    let (mut i, mut f) = (0, 0);
    for a in args {
        match a {
            Arg::Int(b) => {
                if i == 6 {
                    return fail("a C function takes at most 6 integer and pointer arguments here");
                }
                ints[i] = *b;
                i += 1;
            }
            Arg::Float(b) => {
                if f == 8 {
                    return fail("a C function takes at most 8 float arguments here");
                }
                floats[f] = f64::from_bits(*b);
                f += 1;
            }
        }
    }
    let [a, b, c, d, g, h] = ints;
    let [p, q, r, s, t, u, v, w] = floats;
    unsafe {
        if float_result {
            let fun: FloatCall = std::mem::transmute(symbol);
            let x = fun(a, b, c, d, g, h, p, q, r, s, t, u, v, w);
            Ok((x.to_bits(), x.to_bits()))
        } else {
            let fun: IntCall = std::mem::transmute(symbol);
            let x = fun(a, b, c, d, g, h, p, q, r, s, t, u, v, w);
            Ok((x, x))
        }
    }
}

pub fn native(e: &mut Engine, name: &str, args: &[V]) -> Result<V> {
    match name {
        "nullPointer" => Ok(make(0, None)),
        "allocate" => {
            let t = type_name(e, &args[0])?;
            let Some(size) = width(&t) else { return fail("allocate requires a scalar numeric or Bool type") };
            let bytes = size * count(e, &args[1])?;
            if bytes > 64 * 1024 * 1024 {
                return fail("allocation exceeds 64 MiB");
            }
            let buffer = Rc::new(RefCell::new(vec![0u8; bytes.max(1)]));
            let address = buffer.borrow().as_ptr() as usize;
            Ok(Rc::new(Value::Pointer(Rc::new(Pointer { address, buffer: Some(buffer), length: Some(bytes), element: Some(t.as_str().into()), owner: None }))))
        }
        "offset" => {
            let n = count(e, &args[0])?;
            let p = pointer(e, &args[1])?;
            if p.address == 0 {
                return fail("cannot offset a null pointer");
            }
            if p.length.is_some_and(|l| n > l) {
                return fail("pointer offset exceeds allocated memory");
            }
            Ok(Rc::new(Value::Pointer(Rc::new(Pointer { address: p.address + n, buffer: p.buffer.clone(), length: p.length.map(|l| l - n), element: p.element.clone(), owner: p.owner.clone() }))))
        }
        "peek" | "poke" => {
            let t = type_name(e, &args[0])?;
            if width(&t).is_none() {
                return fail("peek/poke require a scalar numeric or Bool type");
            }
            let p = pointer(e, &args[if name == "peek" { 1 } else { 2 }])?;
            if name == "peek" {
                let (int, float) = read(&p, &t)?;
                return decode(e, &t, int, float, None);
            }
            let arg = encode(e, &t, &args[1], &mut vec![])?;
            write(&p, &t, &arg)?;
            Ok(nil())
        }
        _ => with_library(e, args),
    }
}

// set p x for an allocation: a poke of the type it holds.
pub fn set(e: &mut Engine, p: &Rc<Pointer>, value: &V) -> Result<V> {
    let Some(t) = p.element.clone() else {
        return Err(crate::error::runtime("set needs a typed APN allocation; use ffi.poke Type for untyped pointers"));
    };
    let arg = encode(e, &t, value, &mut vec![])?;
    write(p, &t, &arg)?;
    Ok(nil())
}

fn with_library(e: &mut Engine, args: &[V]) -> Result<V> {
    let given = e.force(&args[0])?;
    let path = match &*given {
        Value::Str(..) => e.text_of(&given)?,
        _ => return fail("withLibrary expects a library path string"),
    };
    let definitions = match &*e.force(&args[1])? {
        Value::Record(fields) => fields.clone(),
        _ => return fail("withLibrary expects a record of function signatures"),
    };
    let mut signatures: Vec<(Rc<str>, Vec<String>, String, bool)> = vec![];
    for (symbol, raw) in definitions {
        if signatures.iter().any(|(s, ..)| *s == symbol) {
            return fail(format!("duplicate C symbol {}", crate::json::quote(&symbol)));
        }
        let Value::Record(fields) = &*e.force(&raw)? else { return fail(format!("{symbol}: expected ffi.function parameters result")) };
        let fields = fields.clone();
        let (Some(parameters), Some(result)) = (fields.iter().find(|(k, _)| &**k == "parameters"), fields.iter().find(|(k, _)| &**k == "result")) else {
            return fail(format!("{symbol}: missing parameters or result"));
        };
        let mut types = vec![];
        for p in e.elements(&parameters.1.clone())? {
            types.push(type_name(e, &p)?);
        }
        if types.iter().any(|t| t == "[]") {
            return fail(format!("{symbol}: [] is a result descriptor; use [] for no C parameters"));
        }
        let (result, action) = result_of(e, &result.1.clone())?;
        signatures.push((symbol, types, result, action));
    }
    let resolved = if path.starts_with('/') || e.source_dir.as_os_str() == "." { path.clone() } else { e.source_dir.join(&path).display().to_string() };
    let c_path = CString::new(resolved).unwrap_or_default();
    let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        let why = unsafe { dlerror() };
        let why = if why.is_null() { String::new() } else { unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned() };
        return fail(format!("cannot open {}: {}", crate::json::quote(&path), why)).map_err(crate::error::Error::of_run);
    }
    let owner = Rc::new(Cell::new(false));
    let mut bindings: Vec<(Rc<str>, V)> = vec![];
    for (symbol, parameters, result, action) in signatures {
        let name = CString::new(symbol.as_bytes()).unwrap_or_default();
        let address = unsafe { dlsym(handle, name.as_ptr()) };
        if address.is_null() {
            unsafe { dlclose(handle) };
            return fail(format!("cannot find {} in {}", crate::json::quote(&symbol), crate::json::quote(&path)));
        }
        bindings.push((symbol.clone(), e.foreign(symbol, address as usize, parameters, result, owner.clone(), action)));
    }
    // (The callback's result is demanded while the library is open; one that
    // escapes later finds it closed.)
    let record = Rc::new(Value::Record(bindings));
    let r = e.apply_value(&args[2], record).and_then(|x| e.run_statement_value(x)).and_then(|x| e.force(&x));
    owner.set(true);
    unsafe { dlclose(handle) };
    r
}

// A bound C function called with APN values.
pub fn invoke(e: &mut Engine, symbol: &str, address: usize, parameters: &[String], result: &str, owner: &Rc<Cell<bool>>, values: &[V]) -> Result<V> {
    if owner.get() {
        return fail(format!("cannot call {symbol}: library is closed"));
    }
    let mut keep = vec![];
    let mut converted = vec![];
    let mut origins: Vec<Rc<Pointer>> = vec![];
    for (t, v) in parameters.iter().zip(values) {
        if t == "Pointer" {
            origins.push(pointer(e, v)?);
        }
        converted.push(encode(e, t, v, &mut keep)?);
    }
    let float_result = matches!(result, "Float" | "Float32" | "Float64");
    let (int, float) = call(address as *mut c_void, &converted, float_result)?;
    drop(keep);
    // (A pointer into an allocation an argument held keeps it alive, and
    // knows what remains of it.)
    if result == "Pointer" {
        let at = int as usize;
        for o in origins {
            if let (Some(buffer), Some(length)) = (&o.buffer, o.length) {
                if at >= o.address && at <= o.address + length {
                    return Ok(Rc::new(Value::Pointer(Rc::new(Pointer { address: at, buffer: Some(buffer.clone()), length: Some(length - (at - o.address)), element: o.element.clone(), owner: Some(owner.clone()) }))));
                }
            }
        }
    }
    decode(e, result, int, float, Some(owner.clone()))
}
