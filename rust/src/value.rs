// Runtime values and scopes. A value is shared (Rc); a thunk is a value
// computed once, when first needed (laziness), and a scope is a chain of maps
// in which a rebinding starts a version (see Engine::bind_names).
use crate::ast::{Clause, DataDef, Expr, E};
use crate::error::Result;
use crate::numbers::Numeric;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub type V = Rc<Value>;

pub struct Scope {
    pub parent: Option<Env>,
    pub vars: RefCell<HashMap<Rc<str>, V>>,
    // The names in the order they were first bound here.
    pub order: RefCell<Vec<Rc<str>>>,
    // A version continues its parent's scope (a rebinding started it).
    pub version: bool,
    // A scope holding a function's parameters.
    pub parameters: bool,
}
pub type Env = Rc<Scope>;

pub fn scope(parent: Option<&Env>, version: bool) -> Env {
    Rc::new(Scope { parent: parent.cloned(), vars: RefCell::new(HashMap::new()), order: RefCell::new(vec![]), version, parameters: false })
}
pub fn parameters(parent: &Env) -> Env {
    Rc::new(Scope { parent: Some(parent.clone()), vars: RefCell::new(HashMap::new()), order: RefCell::new(vec![]), version: false, parameters: true })
}

impl Scope {
    pub fn get(self: &Env, name: &str) -> Option<V> {
        let mut s = self;
        loop {
            if let Some(v) = s.vars.borrow().get(name) {
                return Some(v.clone());
            }
            match &s.parent {
                Some(p) => s = p,
                None => return None,
            }
        }
    }
    pub fn set(&self, name: &str, v: V) {
        let key: Rc<str> = name.into();
        if self.vars.borrow_mut().insert(key.clone(), v).is_none() {
            self.order.borrow_mut().push(key);
        }
    }
    // Whether name, seen from here, is a function's parameter.
    pub fn parameter_scope(self: &Env, name: &str) -> bool {
        let mut s = self;
        loop {
            if s.vars.borrow().contains_key(name) {
                return s.parameters;
            }
            match &s.parent {
                Some(p) => s = p,
                None => return false,
            }
        }
    }
    // The scope a version continues: the first that is no version.
    pub fn root(self: &Env) -> Env {
        let mut s = self.clone();
        while s.version {
            s = s.parent.clone().unwrap();
        }
        s
    }
}

// A type declared with constructors (Option a = Some a | None).
pub struct Family {
    pub name: Rc<str>,
    pub def: DataDef,
    pub env: Env,
}

pub struct ClauseFn {
    pub name: Rc<str>,
    pub clauses: Vec<Clause>,
    pub arity: usize,
    pub env: Env,
    // An overloaded name's previous meaning, applied when no clause matches.
    pub fallback: Option<V>,
}

#[derive(Clone)]
pub enum NativeKind {
    // An intrinsic, by name (intrinsics.add, print, ...).
    Named(Rc<str>),
    // A constructor of a declared type, with its logic if it has any.
    Constructor { tag: Rc<str>, family: Option<Rc<Family>>, logic: Option<V> },
}

#[derive(Clone)]
pub struct Native {
    pub kind: NativeKind,
    pub arity: usize,
}

pub enum Thunk {
    Pending(E, Env),
    Deferred(Box<dyn FnOnce(&mut crate::engine::Engine) -> Result<V>>),
    Busy,
    Done(V),
}

pub struct TypeV {
    pub name: Rc<str>,
    pub arguments: Vec<V>,
    pub family: Option<Rc<Family>>,
    // A union's members, for a type made of others (Int | String).
    pub choices: Vec<V>,
    // A refinement's condition.
    pub refine: Option<V>,
}

// How a value was written: its expression, the scope it was written in, and
// whether it is an item of code (a list's item), which code reads as it is;
// any other (an argument) is read through the name it is.
pub struct Written {
    pub expr: E,
    pub env: Env,
    pub item: std::cell::Cell<bool>,
}

pub type IoFn = Rc<dyn Fn(&mut crate::engine::Engine) -> Result<IoStep>>;
pub enum IoStep {
    Done(V),
    // The action to continue with (a do-block's last step), run by the caller's loop.
    Then(V),
}

pub enum Value {
    Num(Numeric),
    Bool(bool),
    // A string from a byte offset on: the rest of a string is a string.
    Str(Rc<str>, usize),
    Char(char),
    Nil,
    Cons(V, V),
    Record(Vec<(Rc<str>, V)>),
    Variant { tag: Rc<str>, fields: Vec<V>, family: Option<Rc<Family>> },
    Closure { params: Rc<[Rc<str>]>, at: usize, body: E, env: Env, applied: Vec<V> },
    Clauses(Rc<ClauseFn>, Vec<V>),
    Native(Native, Vec<V>),
    Type(Rc<TypeV>),
    Io(IoFn),
    // A value computed when needed, and how it was written, if it was (kept
    // after it is computed: code reads it).
    Thunk(RefCell<Thunk>, Option<Written>),
    // A HashMap: its pairs, each key once, in the order first inserted.
    Map(Vec<(V, V)>),
    Mutable(RefCell<V>),
}

pub fn num(n: Numeric) -> V {
    Rc::new(Value::Num(n))
}
pub fn int(n: i64) -> V {
    num(Numeric::Int(crate::bigint::BigInt::from_i64(n)))
}
pub fn boolean(b: bool) -> V {
    Rc::new(Value::Bool(b))
}
pub fn string(s: &str) -> V {
    Rc::new(Value::Str(s.into(), 0))
}
pub fn nil() -> V {
    Rc::new(Value::Nil)
}
pub fn cons(h: V, t: V) -> V {
    Rc::new(Value::Cons(h, t))
}
pub fn thunk(e: &E, env: &Env) -> V {
    // (A literal or a name needs no thunk of its own: it costs nothing.)
    Rc::new(Value::Thunk(RefCell::new(Thunk::Pending(e.clone(), env.clone())), Some(Written { expr: e.clone(), env: env.clone(), item: std::cell::Cell::new(false) })))
}
// A list's item: written code.
pub fn item(e: &E, env: &Env) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Pending(e.clone(), env.clone())), Some(Written { expr: e.clone(), env: env.clone(), item: std::cell::Cell::new(true) })))
}
// A value already known, as written (an argument naming it).
pub fn known(v: V, e: &E, env: &Env) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Done(v)), Some(Written { expr: e.clone(), env: env.clone(), item: std::cell::Cell::new(false) })))
}
pub fn deferred(f: impl FnOnce(&mut crate::engine::Engine) -> Result<V> + 'static) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Deferred(Box::new(f))), None))
}
pub fn type_named(name: &str) -> V {
    Rc::new(Value::Type(Rc::new(TypeV { name: name.into(), arguments: vec![], family: None, choices: vec![], refine: None })))
}
pub fn list_of(items: Vec<V>) -> V {
    let mut l = nil();
    for x in items.into_iter().rev() {
        l = cons(x, l);
    }
    l
}
pub fn unit() -> V {
    nil()
}

// Whether an expression is a literal, which costs nothing to hold at once.
pub fn literal(e: &Expr) -> bool {
    matches!(e, Expr::Int(_) | Expr::Float(_) | Expr::Numeric(_) | Expr::Bool(_) | Expr::Str(_) | Expr::Char(_) | Expr::Lambda { .. } | Expr::PatternLambda { .. })
}
