// Frees the scopes nothing reaches but themselves. Values are counted (Rc),
// so a cycle through a scope (a block's names, whose code holds the block's
// scope; a local function naming itself) would never be freed. Now and then
// the references among the scopes left are counted: a scope held from
// anywhere else, or reached from one that is, stays; the others are emptied
// (a scope's names, a thunk's value, a cell's), which frees them.
//
// What it cannot look into (an action, a value still to be computed by the
// host) counts as somewhere else, so it frees too little, never too much.
//
// While a program runs, a collection also cuts what a loop's state would
// hold of the turns before it: how a parameter or a field was written, once
// it is computed or only names another value; and the code of a record that
// is held by another record's code alone, where it is read as its fields.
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
    // The records met whose code is kept: the node, the record, and the
    // code's scope, held only while the record is reached by itself.
    codes: Vec<(usize, usize, usize)>,
    // While the program runs: what a value that names another comes to, and
    // whether a record's field is its own (no clause extends get).
    ends: Option<HashMap<usize, Weak<Value>>>,
    // The values met settling, held while what held them changes.
    met: Vec<V>,
    selects: bool,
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
                fields.iter().for_each(|(_, x)| self.field(x));
                let key = Rc::as_ptr(v) as *const u8 as usize;
                if let Some((_, _, env)) = self.records.and_then(|r| r.get(&key)) {
                    self.scope(env);
                    if self.ends.is_some() {
                        let scope = self.edges.pop().unwrap();
                        self.codes.push((self.ranges.len(), key, scope));
                    }
                }
            }
            Value::Variant { fields, .. } => fields.iter().for_each(|x| self.field(x)),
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
                if let Some(env) = written.as_ref().and_then(|w| w.env()) {
                    self.scope(&env);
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

fn computed(v: &V) -> V {
    let mut v = v.clone();
    loop {
        let next = match &*v {
            Value::Thunk(cell, _) => match cell.try_borrow().as_deref() {
                Ok(Thunk::Done(x)) => x.clone(),
                _ => return v.clone(),
            },
            _ => return v.clone(),
        };
        v = next;
    }
}
// What a name is, or a computed record's field.
fn named(e: &E, env: &Env, selects: bool) -> Option<V> {
    match &**e {
        Expr::Var(n) => env.get(n),
        Expr::RecordAccess { rec, field, scoped: false, .. } if selects => match &*computed(&named(rec, env, selects)?) {
            Value::Record(fields) => fields.iter().find(|(k, _)| k == field).map(|(_, x)| x.clone()),
            _ => None,
        },
        _ => None,
    }
}
// An argument as the value it names, or once computed as its value: what it
// was written as, and the scope that was in, are a loop's turns before this
// one, each holding the one before it. A list's item is code, and a list's
// written expression may tell the type of its items while they are not known.
fn settled(v: &V, selects: bool) -> Option<V> {
    let Value::Thunk(cell, Some(w)) = &**v else { return None };
    if w.item.get() {
        return None;
    }
    let cell = cell.try_borrow().ok()?;
    if !matches!(&*cell, Thunk::Done(_) | Thunk::Pending(..)) {
        return None;
    }
    if let Some(x) = w.env().and_then(|env| named(&w.expr, &env, selects)) {
        return (!Rc::ptr_eq(&x, v)).then_some(x);
    }
    let Thunk::Done(x) = &*cell else { return None };
    match &**x {
        Value::Thunk(..) | Value::Nil => None,
        Value::Cons(h, _) => (!matches!(&*computed(h), Value::Thunk(..))).then(|| x.clone()),
        _ => Some(x.clone()),
    }
}
impl Graph<'_> {
    // What a value settles to, each value met with its end: a chain is
    // followed once.
    fn end(&mut self, v: &V) -> V {
        let Some(ends) = &mut self.ends else { return v.clone() };
        let (first, mut at) = (self.met.len(), v.clone());
        let end = loop {
            if let Some(end) = ends.get(&(Rc::as_ptr(&at) as *const u8 as usize)).and_then(Weak::upgrade) {
                break end;
            }
            self.met.push(at.clone());
            match settled(&at, self.selects) {
                Some(x) => at = x,
                None => break at,
            }
        };
        for x in &self.met[first..] {
            ends.insert(Rc::as_ptr(x) as *const u8 as usize, Rc::downgrade(&end));
        }
        end
    }
    // A record's or a constructed value's field: one that settles to
    // another value is that value, and forgets the scope it was written in.
    fn field(&mut self, v: &V) {
        if let Value::Thunk(cell, Some(w)) = &**v {
            let end = self.end(v);
            // (What is only met here is held by none of it.)
            self.met.clear();
            if !Rc::ptr_eq(&end, v) {
                let mut lost: Vec<Env> = w.forget().into_iter().collect();
                if let Ok(mut cell) = cell.try_borrow_mut() {
                    if let Thunk::Pending(e, env) = &*cell {
                        lost.push(env.clone());
                        *cell = match &*computed(&end) {
                            // (One not computed yet is computed there, once.)
                            Value::Thunk(..) => {
                                let e = match &**e {
                                    Expr::RecordAccess { field, .. } => Rc::new(Expr::Var(field.clone())),
                                    _ => e.clone(),
                                };
                                let here = crate::value::scope(None, false);
                                if let Expr::Var(n) = &*e {
                                    here.set(n, end.clone());
                                }
                                Thunk::Pending(e, here)
                            }
                            _ => Thunk::Done(computed(&end)),
                        };
                    }
                }
                // (Counted already if the value was read before, elsewhere.)
                let read = self.at.get(&(Rc::as_ptr(v) as *const u8 as usize)).is_some_and(|n| *n < self.ranges.len());
                for env in lost.iter().filter(|_| !read) {
                    if let Some(&n) = self.at.get(&(Rc::as_ptr(env) as usize)) {
                        self.held[n] = self.held[n].saturating_sub(1);
                    }
                }
            }
        }
        self.value(v);
    }
}

// running: whether the program runs (a static run reads how values were
// written); selects: whether a record's field is its own.
pub fn collect(running: bool, selects: bool, records: &mut Records) {
    DUE.set(false);
    records.retain(|_, (r, _, _)| r.strong_count() > 0);
    let made: Vec<Env> = MADE.with_borrow(|made| made.scopes.iter().filter_map(Weak::upgrade).collect());
    let mut g = Graph { records: Some(records), ends: running.then(HashMap::new), selects, ..Graph::default() };
    if running {
        for s in made.iter().filter(|s| s.parameters) {
            let values: Vec<V> = match s.vars.try_borrow() {
                Ok(vars) => vars.values().cloned().collect(),
                Err(_) => continue,
            };
            let shorter: Vec<V> = values.iter().map(|v| g.end(v)).collect();
            if let Ok(mut vars) = s.vars.try_borrow_mut() {
                vars.values_mut().zip(shorter).for_each(|(v, x)| *v = x);
            }
        }
        // (Or what was met would count as in use.)
        g.met.clear();
        g.ends = Some(HashMap::new());
    }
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
    let mut live = vec![false; g.nodes.len()];
    let reach = |from: Vec<usize>, live: &mut Vec<bool>| {
        let mut todo = from;
        while let Some(n) = todo.pop() {
            if !std::mem::replace(&mut live[n], true) {
                let (from, to) = g.ranges[n];
                todo.extend(&g.edges[from..to]);
            }
        }
    };
    reach((0..g.nodes.len()).filter(|n| g.held[*n] > 0).collect(), &mut live);
    let (kept, lost): (Vec<_>, Vec<_>) = g.codes.iter().partition(|(n, _, _)| live[*n]);
    reach(kept.iter().map(|(_, _, scope)| *scope).collect(), &mut live);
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
    lost.iter().for_each(|(_, record, _)| drop(records.remove(record)));
    after(stays);
}

#[cfg(test)]
mod tests {
    use super::*;
    // A loop holds its state, not the states before it, whatever the state
    // is made of: the scopes there are at once stay near those a collection
    // waits for.
    #[test]
    fn a_loops_state_is_all_it_holds() {
        let shapes = [
            "go n s = (n == 0) | (s.count < 0) ? s.count : go (n - 1) [count = s.count + 1]\ngo 60000 [count = 0]",
            // (A field passed on, never read.)
            "go n s = (n == 0) | (s.count < 0) ? s.name : go (n - 1) [count = s.count + 1, name = s.name]\ngo 60000 [count = 0, name = \"a\"]",
            "go n s = (n == 0) | (s.at.x < 0) ? s.at.x : go (n - 1) [at = [x = s.at.x + 1]]\ngo 60000 [at = [x = 0]]",
            "next s = [[..] = s, count = s.count + 1]\ngo n s = (n == 0) | (s.count < 0) ? s.count : go (n - 1) (next s)\ngo 60000 [count = 0, k = 1]",
            "go n s = n == 0 ? s.count : {\n    c = s.count + 1\n    c < 0 ? c : go (n - 1) [count = c]\n}\ngo 60000 [count = 0]",
            "P (x : Int) (y : Int) = _\ngo n (P x y) = (n == 0) | (x < 0) ? x : go (n - 1) (P (x + 1) y)\ngo 60000 (P 0 0)",
            "go n acc x = (n == 0) | (acc < 0) ? acc + x : go (n - 1) (acc + n) x\ngo 60000 0 5",
        ];
        let runs = shapes.map(|source| {
            std::thread::Builder::new().stack_size(crate::STACK).spawn(move || {
                let made = crate::engine::Engine::with_prelude(false, true).unwrap().run(source);
                assert!(made.is_ok(), "{source}: {}", made.err().unwrap().message);
                (source, MADE.with_borrow(|made| made.scopes.len()))
            }).unwrap()
        });
        for run in runs {
            let (source, most) = run.join().unwrap();
            assert!(most < 2 * FEWEST, "{most} scopes at once: {source}");
        }
    }
}
