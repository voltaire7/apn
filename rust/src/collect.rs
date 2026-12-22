// Frees the scopes nothing reaches but themselves. Values are counted (Rc),
// so a cycle through a scope (a block's names, whose code holds the block's
// scope; a local function naming itself) would never be freed. Now and then
// the references among the scopes left are counted: a scope held from
// anywhere else, or reached from one that is, stays; the others are emptied
// (a scope's names, a thunk's value, a cell's), which frees them.
//
// What it cannot look into (an action, a value still to be computed by the
// host) counts as somewhere else, so it frees too little, never too much.
use crate::ast::{Expr, E};
use crate::value::{ClauseFn, Env, NativeKind, Pending, Scope, Thunk, Value, Vars, V};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

// The fewest scopes there are when a collection runs.
const FEWEST: usize = 50_000;

// The scopes there are, each at its place, and the places free. (A scope
// leaves when it is freed: a loop that keeps nothing never needs collecting.)
#[derive(Default)]
struct Made {
    scopes: Vec<Weak<Scope>>,
    free: Vec<usize>,
}
thread_local! {
    static MADE: RefCell<Made> = const { RefCell::new(Made { scopes: vec![], free: vec![] }) };
    static NEXT: Cell<usize> = const { Cell::new(FEWEST) };
    static DUE: Cell<bool> = const { Cell::new(false) };
}

pub fn made(mut s: Scope) -> Env {
    MADE.with_borrow_mut(|made| {
        s.place = made.free.pop().unwrap_or(made.scopes.len());
        let place = s.place;
        let env = Rc::new(s);
        match made.scopes.get_mut(place) {
            Some(slot) => *slot = Rc::downgrade(&env),
            None => made.scopes.push(Rc::downgrade(&env)),
        }
        if made.scopes.len() - made.free.len() >= NEXT.get() {
            DUE.set(true);
        }
        env
    })
}
impl Drop for Scope {
    fn drop(&mut self) {
        // (As the thread ends, the table may be gone first.)
        let _ = MADE.try_with(|made| {
            let mut made = made.borrow_mut();
            made.scopes[self.place] = Weak::new();
            made.free.push(self.place);
        });
    }
}
pub fn due() -> bool {
    DUE.get()
}

// The next collection: once there are this many scopes more.
pub fn after(more: usize) {
    MADE.with_borrow(|made| NEXT.set(made.scopes.len() - made.free.len() + FEWEST.max(more)));
}

#[derive(Clone)]
enum Node {
    Scope(Env),
    Value(V),
    Function(Rc<ClauseFn>),
    Undecided(Rc<Pending>),
}

// The code records were written as, with its scope, by the record: a part of it.
pub type Records = HashMap<usize, (Weak<Value>, Vec<E>, Env)>;

// The graph: each node with the references it has had counted against it
// (its count when met, less those met), and the nodes it refers to.
#[derive(Default)]
struct Graph<'a> {
    nodes: Vec<Node>,
    held: Vec<usize>,
    at: HashMap<usize, usize>,
    edges: Vec<usize>,
    ranges: Vec<(usize, usize)>,
    // What was read for each node: its references and parts.
    read: Vec<usize>,
    // What only one thing holds is a part of that thing.
    parts: Vec<V>,
    records: Option<&'a Records>,
    // While emptying what is unreachable: what it held, freed at the end.
    emptied: Option<(Vec<Vars>, Vec<Thunk>, Vec<V>)>,
}
impl Graph<'_> {
    fn meet(&mut self, key: usize, count: usize, node: impl FnOnce() -> Node) {
        let next = self.nodes.len();
        let at = *self.at.entry(key).or_insert(next);
        if at == next {
            self.nodes.push(node());
            self.held.push(count);
        }
        self.held[at] = self.held[at].saturating_sub(1);
        self.edges.push(at);
    }
    fn scope(&mut self, env: &Env) {
        self.meet(Rc::as_ptr(env) as usize, Rc::strong_count(env), || Node::Scope(env.clone()));
    }
    fn value(&mut self, v: &V) {
        match &**v {
            Value::Num(..) | Value::Bool(_) | Value::Str(..) | Value::Char(_) | Value::Nil | Value::Range(..) | Value::Io(_) | Value::Type(_) | Value::Pointer(_) => {}
            // (A clone of it makes two: it is read once, before that.)
            _ if Rc::strong_count(v) == 1 => self.parts.push(v.clone()),
            _ => self.meet(Rc::as_ptr(v) as *const u8 as usize, Rc::strong_count(v), || Node::Value(v.clone())),
        }
    }
    fn function(&mut self, f: &Rc<ClauseFn>) {
        self.meet(Rc::as_ptr(f) as usize, Rc::strong_count(f), || Node::Function(f.clone()));
    }
    fn value_parts(&mut self, v: &V) {
        match &**v {
            Value::Cons(h, t) => {
                self.value(h);
                self.value(t);
            }
            Value::Record(fields) => {
                fields.iter().for_each(|(_, x)| self.value(x));
                if let Some((_, _, env)) = self.records.and_then(|r| r.get(&(Rc::as_ptr(v) as *const u8 as usize))) {
                    self.scope(env);
                }
            }
            Value::Variant { fields, .. } => fields.iter().for_each(|x| self.value(x)),
            Value::Closure { env, applied, .. } => {
                self.scope(env);
                applied.iter().for_each(|x| self.value(x));
            }
            Value::Clauses(f, applied) => {
                self.function(f);
                applied.iter().for_each(|x| self.value(x));
            }
            Value::Native(n, applied) => {
                match &n.kind {
                    NativeKind::Constructor { logic: Some(f), .. } => self.value(f),
                    NativeKind::Contract { target, from, to } => [target, from, to].into_iter().for_each(|x| self.value(x)),
                    _ => {}
                }
                applied.iter().for_each(|x| self.value(x));
            }
            Value::Thunk(cell, written) => {
                match cell.try_borrow().as_deref() {
                    Ok(Thunk::Pending(_, env)) => self.scope(env),
                    Ok(Thunk::Tail(x) | Thunk::Done(x)) => self.value(x),
                    _ => {}
                }
                if let Some(w) = written {
                    self.scope(&w.env);
                }
                if let (Some((_, thunks, _)), Ok(mut x)) = (&mut self.emptied, cell.try_borrow_mut()) {
                    thunks.push(std::mem::replace(&mut *x, Thunk::Busy));
                }
            }
            Value::Map(pairs) => pairs.iter().for_each(|(k, x)| {
                self.value(k);
                self.value(x);
            }),
            Value::Pending(p) => self.meet(Rc::as_ptr(p) as usize, Rc::strong_count(p), || Node::Undecided(p.clone())),
            Value::Mutable(cell) => {
                if let Ok(x) = cell.try_borrow() {
                    self.value(&x);
                }
                if let (Some((_, _, cells)), Ok(mut x)) = (&mut self.emptied, cell.try_borrow_mut()) {
                    cells.push(std::mem::replace(&mut *x, crate::value::nil()));
                }
            }
            _ => {}
        }
    }
    // The references a node has, its parts' among them.
    fn expand(&mut self, node: Node) {
        let start = self.edges.len();
        match &node {
            Node::Scope(env) => {
                if let Some(p) = &env.parent {
                    self.scope(p);
                }
                if let Ok(vars) = env.vars.try_borrow() {
                    vars.values().for_each(|x| self.value(x));
                }
                if let (Some((scopes, _, _)), Ok(mut vars)) = (&mut self.emptied, env.vars.try_borrow_mut()) {
                    scopes.push(std::mem::take(&mut *vars));
                }
            }
            Node::Value(v) => self.value_parts(v),
            Node::Function(f) => {
                self.scope(&f.env);
                if let Some(x) = &f.fallback {
                    self.value(x);
                }
            }
            Node::Undecided(p) => match &**p {
                Pending::Return(x) | Pending::Throw(x) => self.value(x),
                Pending::Bind(m, f) => {
                    self.value(m);
                    self.value(f);
                }
                Pending::Call(f, args, _) => {
                    self.function(f);
                    args.iter().for_each(|x| self.value(x));
                }
            },
        }
        let mut parts = 0;
        while let Some(v) = self.parts.pop() {
            parts += 1;
            self.value_parts(&v);
        }
        self.ranges.push((start, self.edges.len()));
        self.read.push(self.edges.len() - start + parts);
    }
}

// A parameter's argument, once computed, as its value: what it was written
// as, and the scope that was in, are a loop's turns before this one, each
// holding the one before it. A list's item is code, and a list's written
// expression may tell the type of its items while they are not known.
fn settled(v: &V) -> Option<V> {
    let Value::Thunk(cell, Some(w)) = &**v else { return None };
    if w.item.get() {
        return None;
    }
    let cell = cell.try_borrow().ok()?;
    let Thunk::Done(x) = &*cell else { return None };
    if let Expr::Var(n) = &*w.expr {
        return w.env.get(n).filter(|x| !Rc::ptr_eq(x, v));
    }
    let known = |x: &V| match &**x {
        Value::Thunk(cell, _) => matches!(cell.try_borrow().as_deref(), Ok(Thunk::Done(_))),
        _ => true,
    };
    match &**x {
        Value::Thunk(..) | Value::Nil => None,
        Value::Cons(h, _) => known(h).then(|| x.clone()),
        _ => Some(x.clone()),
    }
}

// shorten: whether a parameter may lose what it was written as (a static
// run reads it).
pub fn collect(shorten: bool, records: &mut Records) {
    DUE.set(false);
    records.retain(|_, (r, _, _)| r.strong_count() > 0);
    let made: Vec<Env> = MADE.with_borrow(|made| made.scopes.iter().filter_map(Weak::upgrade).collect());
    if shorten {
        // (Each value met with what it comes to: a chain is followed once.)
        let mut ends: HashMap<usize, (V, V)> = HashMap::new();
        for s in made.iter().filter(|s| s.parameters) {
            let values: Vec<V> = match s.vars.try_borrow() {
                Ok(vars) => vars.values().cloned().collect(),
                Err(_) => continue,
            };
            let shorter: Vec<V> = values.iter().map(|v| {
                let (mut met, mut at) = (vec![], v.clone());
                let end = loop {
                    if let Some((_, end)) = ends.get(&(Rc::as_ptr(&at) as usize)) {
                        break end.clone();
                    }
                    met.push(at.clone());
                    match settled(&at) {
                        Some(x) => at = x,
                        None => break at,
                    }
                };
                for x in met {
                    ends.insert(Rc::as_ptr(&x) as usize, (x, end.clone()));
                }
                end
            }).collect();
            if let Ok(mut vars) = s.vars.try_borrow_mut() {
                vars.values_mut().zip(shorter).for_each(|(v, x)| *v = x);
            }
        }
    }
    let mut g = Graph { records: Some(records), ..Graph::default() };
    for s in made {
        // (Less the one held here.)
        let count = Rc::strong_count(&s) - 1;
        if count > 0 {
            g.at.insert(Rc::as_ptr(&s) as usize, g.nodes.len());
            g.nodes.push(Node::Scope(s));
            g.held.push(count);
        }
    }
    let mut n = 0;
    while n < g.nodes.len() {
        let node = g.nodes[n].clone();
        g.expand(node);
        n += 1;
    }
    let mut live: Vec<bool> = g.held.iter().map(|held| *held > 0).collect();
    let mut todo: Vec<usize> = (0..live.len()).filter(|n| live[*n]).collect();
    while let Some(n) = todo.pop() {
        let (from, to) = g.ranges[n];
        for &m in &g.edges[from..to] {
            if !std::mem::replace(&mut live[m], true) {
                todo.push(m);
            }
        }
    }
    // (As many as was read of what stays: reading
    // that again costs no more than making those scopes did.)
    let stays: usize = (0..live.len()).filter(|n| live[*n]).map(|n| g.read[n]).sum();
    g.emptied = Some(Default::default());
    for n in 0..live.len() {
        if !live[n] {
            let node = g.nodes[n].clone();
            g.expand(node);
        }
    }
    let emptied = g.emptied.take();
    drop(g);
    drop(emptied);
    after(stays);
}
