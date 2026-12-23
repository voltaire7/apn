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

// A fast hash for names (FxHash): scopes are looked up on every name read.
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);
impl std::hash::Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn finish(&self) -> u64 {
        // (A table reads the low bits, which an address's product has as
        // zeros: the high ones, which every bit of it moved, go there.)
        self.0.rotate_left(26)
    }
}
pub type FastMap<K, T> = HashMap<K, T, std::hash::BuildHasherDefault<FxHasher>>;
pub type FastSet<K> = std::collections::HashSet<K, std::hash::BuildHasherDefault<FxHasher>>;

// Whether two names are one (most are a few letters: compared here, no call
// made to do it).
#[inline]
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && (a.as_ptr() == b.as_ptr() || if a.len() <= 8 { a.iter().zip(b).all(|(x, y)| x == y) } else { a == b })
}
// A scope's names in the order first bound; a large scope is also indexed.
#[derive(Default)]
#[derive(Clone)]
pub struct Vars {
    entries: Vec<(Rc<str>, V)>,
    index: Option<FastMap<Rc<str>, usize>>,
    // The bits of the names here (see bit): a name whose bit is not among
    // them is not here.
    bits: u64,
}
// One of 64 bits a name has.
#[inline]
fn bit(name: &str) -> u64 {
    let b = name.as_bytes();
    let (first, last) = (b.first().copied().unwrap_or(0) as usize, b.last().copied().unwrap_or(0) as usize);
    1 << ((first * 7 + last * 3 + b.len()) % 64)
}
impl Vars {
    fn of(entries: Vec<(Rc<str>, V)>) -> Vars {
        let bits = entries.iter().fold(0, |bits, (n, _)| bits | bit(n));
        let twice = |i: usize| entries[..i].iter().any(|(n, _)| *n == entries[i].0);
        if entries.len() <= 8 && !(1..entries.len()).any(twice) {
            return Vars { entries, index: None, bits };
        }
        let mut vars = Vars::default();
        for (n, v) in entries {
            if !vars.contains_key(&n) {
                vars.insert(n, v);
            }
        }
        vars
    }
    #[inline]
    pub fn get(&self, name: &str) -> Option<&V> {
        self.get_at(name, bit(name))
    }
    #[inline(always)]
    fn get_at(&self, name: &str, bit: u64) -> Option<&V> {
        if self.bits & bit == 0 {
            return None;
        }
        self.sought(name)
    }
    fn sought(&self, name: &str) -> Option<&V> {
        match &self.index {
            Some(index) => index.get(name).map(|&i| &self.entries[i].1),
            None => self.entries.iter().find(|(k, _)| same_name(k, name)).map(|(_, v)| v),
        }
    }
    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
    // Sets a name: whether it is new here.
    pub fn insert(&mut self, key: Rc<str>, v: V) -> bool {
        let at = match &self.index {
            Some(index) => index.get(&key).copied(),
            None => self.entries.iter().position(|(k, _)| *k == key),
        };
        if let Some(i) = at {
            self.entries[i].1 = v;
            return false;
        }
        self.bits |= bit(&key);
        self.entries.push((key.clone(), v));
        if let Some(index) = &mut self.index {
            index.insert(key, self.entries.len() - 1);
        } else if self.entries.len() > 8 {
            self.index = Some(self.entries.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect());
        }
        true
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Rc<str>, &V)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &Rc<str>> {
        self.entries.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.entries.iter_mut().map(|(_, v)| v)
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index = None;
        self.bits = 0;
    }
}

pub struct Scope {
    pub parent: Option<Env>,
    pub vars: RefCell<Vars>,
    // A version continues its parent's scope (a rebinding started it).
    pub version: bool,
    // A version that keeps the names bound in it: a check's, which leaves the
    // scope it checks for as it was.
    pub trial: bool,
    // A scope holding a function's parameters.
    pub parameters: bool,
    // Its place among the scopes there are (see collect.rs).
    pub place: usize,
}
pub type Env = Rc<Scope>;

pub fn scope(parent: Option<&Env>, version: bool) -> Env {
    crate::collect::made(Scope { parent: parent.cloned(), vars: RefCell::new(Vars::default()), version, trial: false, parameters: false, place: 0 })
}
pub fn trial(parent: &Env) -> Env {
    crate::collect::made(Scope { parent: Some(parent.clone()), vars: RefCell::new(Vars::default()), version: true, trial: true, parameters: false, place: 0 })
}
// Code's scope, its names these values.
pub fn bound(names: &[Rc<str>], values: Vec<V>, parent: &Env) -> Env {
    let bits = names.iter().fold(0, |bits, n| bits | bit(n));
    let vars = Vars { entries: names.iter().cloned().zip(values).collect(), index: None, bits };
    crate::collect::made(Scope { parent: Some(parent.clone()), vars: RefCell::new(vars), version: false, trial: false, parameters: true, place: 0 })
}
// A function's parameters, bound (a name bound twice, to one value, once).
pub fn parameters(parent: &Env, entries: Vec<(Rc<str>, V)>) -> Env {
    crate::collect::made(Scope { parent: Some(parent.clone()), vars: RefCell::new(Vars::of(entries)), version: false, trial: false, parameters: true, place: 0 })
}

impl Scope {
    pub fn get(self: &Env, name: &str) -> Option<V> {
        let mut s = self;
        let bit = bit(name);
        loop {
            if let Some(v) = s.vars.borrow().get_at(name, bit) {
                return Some(v.clone());
            }
            match &s.parent {
                Some(p) => s = p,
                None => return None,
            }
        }
    }
    pub fn put(&self, name: Rc<str>, v: V) {
        self.vars.borrow_mut().insert(name, v);
    }
    pub fn set(&self, name: &str, v: V) {
        self.vars.borrow_mut().insert(name.into(), v);
    }
    // The names bound here, in the order first bound.
    pub fn order(&self) -> Vec<Rc<str>> {
        self.vars.borrow().keys().cloned().collect()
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
        while s.version && !s.trial {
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
    // A named subtype's base (Count = Int: Int): its values are the base's,
    // held under the name.
    pub base: Option<V>,
    // The type an earlier input declared, which this one adds to: they are
    // one type.
    pub earlier: Option<Rc<Family>>,
}
impl Family {
    pub fn same(a: &Rc<Family>, b: &Rc<Family>) -> bool {
        let first = |f: &Rc<Family>| {
            let mut f = f.clone();
            while let Some(e) = f.earlier.clone() {
                f = e;
            }
            f
        };
        Rc::ptr_eq(a, b) || Rc::ptr_eq(&first(a), &first(b))
    }
}

pub struct ClauseFn {
    pub name: Rc<str>,
    pub clauses: Vec<Clause>,
    pub arity: usize,
    pub env: Env,
    // An overloaded name's previous meaning, applied when no clause matches.
    pub fallback: Option<V>,
    // What its clauses are, read once (see Shape).
    pub shape: std::cell::OnceCell<Rc<Shape>>,
}

// Facts about a function's clauses that do not change: whether a parameter
// is named as the function, and the order they are tried in when it does
// not depend on the arguments.
pub struct Shape {
    pub self_named: bool,
    pub fixed_order: Option<Rc<[usize]>>,
    // Each clause's place among them, most specific first (see clause_places).
    pub places: Vec<usize>,
    // Each clause's overloads differing only in result type, itself among
    // them (none for a clause without).
    pub overloads: Vec<Vec<usize>>,
    // Its tree, if it has one (apn --sk).
    pub tree: std::cell::OnceCell<Option<Rc<crate::sk::Tree>>>,
}

// A C function a library binds (see ffi.rs): its symbol, address, parameter and
// result types, and whether its library is closed. A call declared IO T is an
// action (action), each run calling C.
pub struct Foreign {
    pub symbol: Rc<str>,
    pub address: usize,
    pub parameters: Rc<[String]>,
    pub result: Rc<str>,
    pub owner: Rc<std::cell::Cell<bool>>,
    pub action: bool,
}
#[derive(Clone)]
pub enum NativeKind {
    // An intrinsic, by name (intrinsics.add, print, ...).
    Named(Rc<str>),
    // A constructor of a declared type, with its logic if it has any.
    Constructor { tag: Rc<str>, family: Option<Rc<Family>>, logic: Option<V> },
    // A function under a function type's contract (f : Int -> Int): its
    // argument made a from, its result a to.
    Contract { target: V, from: V, to: V },
    Foreign(Rc<Foreign>),
    // A method of a p5 object the page holds (see p5.rs): its target as the
    // page reads it, its name, and whether it yields p5's answer (call).
    Host { target: Rc<str>, method: Rc<str>, call: bool },
    // A leaf of a function's tree (apn --sk, see sk.rs): S, K, or what it
    // takes from the run, in the function's scope.
    Tree(Rc<crate::sk::Tree>, Env),
}


#[derive(Clone)]
pub struct Native {
    pub kind: NativeKind,
    pub arity: usize,
}

pub enum Pending {
    Return(V),
    Throw(V),
    Bind(V, V),
    // A call whose clause has overloads differing only in result type: the
    // function, its arguments, and the clauses (by place) the context
    // chooses among.
    Call(Rc<ClauseFn>, Vec<V>, Vec<usize>),
}

// What a tree applies, and what it is applied to: a value, or a part of the
// tree in its function's scope, no value until it is read.
#[derive(Clone)]
pub enum Part {
    Value(V),
    Tree(Rc<crate::sk::Tree>, Env),
}
pub enum Thunk {
    Pending(E, Env),
    Deferred(Box<dyn FnOnce(&mut crate::engine::Engine) -> Result<V>>),
    // A field, as a member of the type its value's type gives it.
    As(V, V),
    // A tree applied to arguments, the last first (--sk), and whether they are
    // reduced as far as they go before a call.
    Tree(Part, Box<Vec<Part>>, bool),
    // A tree's value, read as that of the expression it is made from.
    Read(V, E, Env),
    // A cons's tail, checked to be a list when it is read.
    Tail(V),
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
    // A family of lists (Vect n a): how many items each step of its index adds.
    pub counts: Option<usize>,
    // A function's type as typeOf describes it (a -> b -> a).
    pub description: Option<Rc<str>>,
    // Read off a value (List a's a): what reading it gives, which nothing is
    // checked against (a type variable's type is the checker's to compare).
    pub read: bool,
}

// How a value was written: its expression, the scope it was written in, and
// whether it is an item of code (a list's item), which code reads as it is;
// any other (an argument) is read through the name it is.
pub struct Written {
    pub expr: E,
    // (None once a collection finds the value computed, and held only where
    // how it was written is not read: see collect.rs.)
    env: RefCell<Option<Env>>,
    pub item: std::cell::Cell<bool>,
    // An argument as a call writes it (f (c + 1)), which an action runs
    // afresh each time it runs.
    pub call: bool,
}
impl Written {
    pub fn new(expr: &E, env: &Env, item: bool, call: bool) -> Written {
        Written { expr: expr.clone(), env: RefCell::new(Some(env.clone())), item: std::cell::Cell::new(item), call }
    }
    pub fn env(&self) -> Option<Env> {
        self.env.borrow().clone()
    }
    pub fn forget(&self) -> Option<Env> {
        self.env.take()
    }
}

pub type IoFn = Rc<dyn Fn(&mut crate::engine::Engine) -> Result<IoStep>>;
pub enum IoStep {
    Done(V),
    // The action to continue with (a do-block's last step), run by the caller's loop.
    Then(V),
    // An action to continue with, and the type of what it yields (IO T).
    As(V, V),
}

pub enum Value {
    // A number, and the numeric type it was made as (Int8, Float32, Char...).
    Num(Numeric, Option<Rc<str>>),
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
    Map(Entries),
    // An address in native memory (see ffi.rs).
    Pointer(Rc<crate::ffi::Pointer>),
    // A value no monad has been decided for yet: return x, throw e, and a
    // bind on one, made in the monad a context names (see Engine::realize).
    Pending(Rc<Pending>),
    // An endless range, [lo, lo + step ..], read from its nth item on: a list
    // made as it is read, holding none of its cells (lo + n * step is the next).
    Range(Numeric, Numeric, u64),
    Mutable(RefCell<V>),
}

// A HashMap's pairs, each key once, in the order first inserted.
#[derive(Clone, Default)]
pub struct Entries {
    pairs: Vec<(V, V)>,
    // (Filled when a key is sought: see Engine::map_position.)
    pub places: Box<RefCell<Places>>,
}
// Where the first `count` pairs' keys are, by hash: a key whose place another
// has (an equal hash) is at the next free one. `others` have no hash.
#[derive(Clone, Default)]
pub struct Places {
    pub at: FastMap<u64, usize>,
    pub others: Vec<usize>,
    pub count: usize,
}
impl From<Vec<(V, V)>> for Entries {
    fn from(pairs: Vec<(V, V)>) -> Entries {
        Entries { pairs, places: Default::default() }
    }
}
impl std::ops::Deref for Entries {
    type Target = [(V, V)];
    fn deref(&self) -> &[(V, V)] {
        &self.pairs
    }
}
impl Entries {
    // These pairs, of the same keys.
    pub fn with(&self, pairs: Vec<(V, V)>) -> Entries {
        Entries { pairs, places: self.places.clone() }
    }
    // A pair whose key none here equals.
    pub fn push(&mut self, pair: (V, V)) {
        self.pairs.push(pair);
    }
    // A pair whose key equals the one there.
    pub fn set(&mut self, at: usize, pair: (V, V)) {
        self.pairs[at] = pair;
    }
}

pub fn num(n: Numeric) -> V {
    Rc::new(Value::Num(n, None))
}
pub fn typed_num(n: Numeric, name: Option<Rc<str>>) -> V {
    Rc::new(Value::Num(n, name))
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
    Rc::new(Value::Thunk(RefCell::new(Thunk::Pending(e.clone(), env.clone())), Some(Written::new(e, env, false, false))))
}
// A call's argument as written.
pub fn call_thunk(e: &E, env: &Env) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Pending(e.clone(), env.clone())), Some(Written::new(e, env, false, true))))
}
// The value a literal writes, whatever its scope.
pub fn literal_value(e: &E) -> Option<V> {
    Some(match &**e {
        Expr::Int(v) => num(Numeric::Int(v.clone())),
        Expr::Float(v) => num(Numeric::Float(*v)),
        Expr::Numeric(n) => num(n.clone()),
        Expr::Bool(b) => boolean(*b),
        Expr::Str(s) => Rc::new(Value::Str(s.clone(), 0)),
        Expr::Char(c) => Rc::new(Value::Char(*c)),
        _ => return None,
    })
}
// A list's item: written code.
pub fn item(e: &E, env: &Env) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Pending(e.clone(), env.clone())), Some(Written::new(e, env, true, false))))
}
// A value already known, as written (an argument naming it).
pub fn known(v: V, e: &E, env: &Env) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Done(v)), Some(Written::new(e, env, false, false))))
}
pub fn deferred(f: impl FnOnce(&mut crate::engine::Engine) -> Result<V> + 'static) -> V {
    Rc::new(Value::Thunk(RefCell::new(Thunk::Deferred(Box::new(f))), None))
}
pub fn type_named(name: &str) -> V {
    Rc::new(Value::Type(Rc::new(TypeV { name: name.into(), arguments: vec![], family: None, choices: vec![], refine: None, counts: None, description: None, read: false })))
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

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    // Every step moves or makes these: what few values need goes behind a
    // pointer (see docs/implementation-notes.md, Memory).
    #[test]
    fn values_stay_small() {
        use std::mem::size_of;
        assert!(size_of::<super::Value>() <= 80);
        assert!(size_of::<super::Thunk>() <= 32);
        assert!(size_of::<crate::error::Error>() <= 8);
    }
}
