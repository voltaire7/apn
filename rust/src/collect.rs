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
// it is computed or only names another value; and the code of a record, or of
// a list's item, that is held by another's code alone, where it is read as its
// fields or its value.
use crate::ast::{Expr, E};
use crate::value::{ClauseFn, Env, FastMap, NativeKind, Pending, Scope, Thunk, Value, Vars, Written, V};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

// The fewest scopes there are when a collection runs: few enough that reading
// them finds them in the processor's cache, where waiting for more is slower.
const FEWEST: usize = 2_000;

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
    // (A collection makes scopes too: they call for no other.)
    DUE.set(false);
    // (A collection looks at each place there ever was, a small part of what
    // reading a scope takes.)
    MADE.with_borrow(|made| NEXT.set(made.scopes.len() - made.free.len() + FEWEST.max(more).max(made.scopes.len() / 256)));
}

// A value that is also the code it was written as: a record (its key), or a
// list's item that is computed or only names another value.
enum Coded {
    Record(usize),
    Item(Weak<Value>),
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
    at: FastMap<usize, usize>,
    edges: Vec<usize>,
    ranges: Vec<(usize, usize)>,
    // What was read for each node: its references and parts.
    read: Vec<usize>,
    // What only one thing holds is a part of that thing.
    parts: Vec<V>,
    records: Option<&'a Records>,
    // The code met that a value is kept with: the node holding the value,
    // the value, and the code's scope, held only while the value is reached
    // by itself.
    codes: Vec<(usize, Coded, usize)>,
    // Whether how a value was written counts apart, as its code (while the
    // program runs).
    coded: bool,
    // While settling, before anything is counted: what a value that names
    // another comes to, how each such end not computed yet is read, and
    // whether a record's field is its own (no clause extends get).
    settling: bool,
    // (What is met is held: a place stays that value's.)
    ends: FastMap<usize, (V, V)>,
    reads: FastMap<usize, (E, Env)>,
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
    // The scope just met is a value's code's.
    fn code(&mut self, of: Coded) {
        let scope = self.edges.pop().unwrap();
        self.codes.push((self.ranges.len(), of, scope));
    }
    // A list's item that names another value is computed as that one is, and
    // so are the items on the way to it: a chain is followed once.
    fn item(&mut self, v: &V) {
        let (mut passed, mut seen) = (vec![], HashSet::new());
        let mut end = v.clone();
        while let Some(x) = passes(&end, self.selects) {
            // (One that comes to itself never has a value.)
            if !seen.insert(Rc::as_ptr(&end) as *const u8 as usize) {
                return;
            }
            passed.push(end);
            end = self.end(&x);
        }
        passed.iter().for_each(|x| self.computed_as(x, &end));
    }
    // Makes a value not computed yet, which comes to another, computed as
    // that one is: its value, or a name for it, in one scope for all who do.
    fn computed_as(&mut self, v: &V, end: &V) {
        let Value::Thunk(cell, _) = &**v else { return };
        let Ok(mut cell) = cell.try_borrow_mut() else { return };
        let Thunk::Pending(..) = &*cell else { return };
        let known = computed(end);
        *cell = if matches!(&*known, Value::Thunk(..)) {
            let (e, here) = self.reads.entry(Rc::as_ptr(end) as *const u8 as usize).or_insert_with(|| {
                let here = crate::value::scope(None, false);
                here.set("it", end.clone());
                (Rc::new(Expr::Var("it".into())), here)
            });
            Thunk::Pending(e.clone(), here.clone())
        } else {
            Thunk::Done(known)
        };
    }
    fn function(&mut self, f: &Rc<ClauseFn>) {
        self.meet(Rc::as_ptr(f) as usize, Rc::strong_count(f), || Node::Function(f.clone()));
    }
    fn value_parts(&mut self, v: &V) {
        match &**v {
            Value::Cons(h, t) => {
                self.value(h);
                self.field(t);
            }
            Value::Record(fields) => {
                fields.iter().for_each(|(_, x)| self.field(x));
                let key = Rc::as_ptr(v) as *const u8 as usize;
                if let Some((_, _, env)) = self.records.and_then(|r| r.get(&key)) {
                    self.scope(env);
                    if self.coded {
                        self.code(Coded::Record(key));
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
                if self.settling {
                    self.item(v);
                }
                match cell.try_borrow().as_deref() {
                    Ok(Thunk::Pending(_, env)) => self.scope(env),
                    Ok(Thunk::Tail(x)) => self.field(x),
                    Ok(Thunk::As(t, x)) => [t, x].into_iter().for_each(|x| self.value(x)),
                    Ok(Thunk::Done(x)) => self.value(x),
                    _ => {}
                }
                if let Some(env) = written.as_ref().and_then(|w| w.env()) {
                    self.scope(&env);
                    if self.coded && written.as_ref().is_some_and(|w| only_code(w, cell, &env)) {
                        self.code(Coded::Item(Rc::downgrade(v)));
                    }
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
// The value an item not computed yet names.
fn passes(v: &V, selects: bool) -> Option<V> {
    let Value::Thunk(cell, Some(w)) = &**v else { return None };
    match cell.try_borrow().as_deref() {
        Ok(Thunk::Pending(e, env)) if w.item.get() && !matches!(&*w.expr, Expr::PatDef { .. }) => named(e, env, selects),
        _ => None,
    }
}
// Whether a list's item needs the scope it was written in only as code: it is
// computed, or computed as another value is (a binding is run where it is).
fn only_code(w: &Written, cell: &RefCell<Thunk>, env: &Env) -> bool {
    let binds = matches!(&*w.expr, Expr::PatDef { .. }) || crate::engine::item_binds(&w.expr);
    w.item.get() && !binds && cell.try_borrow().is_ok_and(|state| match &*state {
        Thunk::Done(_) => true,
        Thunk::Pending(_, at) => !Rc::ptr_eq(at, env),
        _ => false,
    })
}
// What a literal writes, what a name is, or a computed record's field or list's
// item.
fn named(e: &E, env: &Env, selects: bool) -> Option<V> {
    match &**e {
        Expr::Var(n) => env.get(n),
        Expr::RecordAccess { rec, field, scoped: false, .. } if selects => match &*computed(&named(rec, env, selects)?) {
            Value::Record(fields) => fields.iter().find(|(k, _)| k == field).map(|(_, x)| x.clone()),
            _ => None,
        },
        Expr::App { f, a, types: false, .. } => {
            let Expr::Int(n) = &**a else { return None };
            let mut left = n.to_i64()?;
            let mut list = computed(&named(f, env, selects)?);
            while let Value::Cons(h, t) = &*list {
                if left == 0 {
                    return Some(h.clone());
                }
                left -= 1;
                list = computed(t);
            }
            None
        }
        _ => crate::value::literal_value(e),
    }
}
// An argument as the value it names, or once computed as its value: what it
// was written as, and the scope that was in, are a loop's turns before this
// one, each holding the one before it. A list's item is code, and a list's
// written expression may tell the type of items that have no code (map f xs's).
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
        Value::Cons(h, _) => match &*computed(h) {
            Value::Thunk(cell, _) if !matches!(cell.try_borrow().as_deref(), Ok(Thunk::Pending(..))) => None,
            _ => Some(x.clone()),
        },
        _ => Some(x.clone()),
    }
}
impl Graph<'_> {
    // What a value settles to, each value met with its end: a chain is
    // followed once.
    fn end(&mut self, v: &V) -> V {
        let (mut met, mut at) = (vec![], v.clone());
        let end = loop {
            if let Some((_, end)) = self.ends.get(&(Rc::as_ptr(&at) as *const u8 as usize)) {
                break end.clone();
            }
            met.push(at.clone());
            match settled(&at, self.selects) {
                Some(x) => at = x,
                None => break at,
            }
        };
        for x in met {
            self.ends.insert(Rc::as_ptr(&x) as *const u8 as usize, (x, end.clone()));
        }
        end
    }
    // A record's or a constructed value's field, or a list's tail: one that
    // settles to another value is that value, and forgets the scope it was
    // written in.
    fn field(&mut self, v: &V) {
        if let (true, Value::Thunk(_, Some(w))) = (self.settling, &**v) {
            let end = self.end(v);
            if !Rc::ptr_eq(&end, v) {
                self.computed_as(v, &end);
                w.forget();
            }
        }
        self.value(v);
    }
    // Reads every node, those met reading included.
    fn read_all(&mut self) {
        let mut n = 0;
        while n < self.nodes.len() {
            let node = self.nodes[n].clone();
            self.expand(node);
            n += 1;
        }
    }
}

// running: whether the program runs (a static run reads how values were
// written); selects: whether a record's field is its own.
pub fn collect(running: bool, selects: bool, records: &mut Records) {
    let left = || -> Vec<Env> { MADE.with_borrow(|made| made.scopes.iter().filter_map(Weak::upgrade).collect()) };
    // (All settles, and what that frees is gone, before any is counted.)
    if running {
        let made = left();
        let mut g = Graph { records: Some(records), settling: true, selects, ..Graph::default() };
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
        made.iter().for_each(|s| g.scope(s));
        g.edges.clear();
        g.read_all();
    }
    let mut g = Graph { records: Some(records), coded: running, ..Graph::default() };
    for s in left() {
        g.at.insert(Rc::as_ptr(&s) as usize, g.nodes.len());
        // (Less the one held here.)
        g.held.push(Rc::strong_count(&s) - 1);
        g.nodes.push(Node::Scope(s));
    }
    // (The code of a record that is gone holds nothing in use.)
    for (_, _, env) in records.values().filter(|(r, _, _)| r.strong_count() == 0) {
        g.scope(env);
    }
    g.edges.clear();
    g.read_all();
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
    let (kept, lost): (Vec<_>, Vec<_>) = std::mem::take(&mut g.codes).into_iter().partition(|(n, _, _)| live[*n]);
    reach(kept.iter().map(|(_, _, scope)| *scope).collect(), &mut live);
    // (As many as was read of what stays, settling and counting: reading that
    // again costs no more than making those scopes did.)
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
    // (Freed once all are taken: each holds the one before it.)
    let mut scopes = vec![];
    for (_, code, _) in lost {
        match code {
            Coded::Record(record) => scopes.extend(records.remove(&record).map(|(_, _, env)| env)),
            Coded::Item(item) => {
                if let Some(Value::Thunk(_, Some(w))) = item.upgrade().as_deref() {
                    scopes.extend(w.forget());
                }
            }
        }
    }
    drop(scopes);
    records.retain(|_, (r, _, _)| r.strong_count() > 0);
    after(2 * stays);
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
            "go n s = (n == 0) | (s 0 < 0) ? s : go (n - 1) [s 0 + 1,2]\ngo 60000 [0,0]",
            // (An item passed on, never read: by name, by place.)
            "go n [a,b] = (n == 0) | (b < 0) ? a : go (n - 1) [a,b + 1]\ngo 60000 [1 + 1,0]",
            "c = Mutable 1\ngo n s = (n == 0) | (s 1 < 0) ? s : go (n - 1) [s 0,s 1 + 1]\ngo 60000 [c,0]",
            "go n s = (n == 0) | (s 0 0 < 0) ? s : go (n - 1) [[s 0 0 + 1],s 1]\ngo 60000 [[0],[1]]",
            "go n (x :: xs) = (n == 0) | (x < 0) ? x : go (n - 1) (x + 1 :: xs)\ngo 60000 [0,1]",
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
