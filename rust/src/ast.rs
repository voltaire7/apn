// The syntax tree: expressions, patterns and the top level.
use crate::bigint::BigInt;
use crate::numbers::Numeric;
use std::rc::Rc;

pub type E = Rc<Expr>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug)]
pub enum Entry {
    Key(String),
    // (kept, from): a selection's new name for a field.
    Renamed(String, String),
}

#[derive(Clone, Debug)]
pub struct Update {
    pub name: String,
    pub value: E,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Expr {
    // lo, second, hi: [a..], [a,b..c].
    Range { lo: E, second: Option<E>, hi: Option<E> },
    Numeric(Numeric),
    Int(BigInt),
    Float(f64),
    Bool(bool),
    Str(Rc<str>),
    Char(char),
    Placeholder,
    Var(Rc<str>),
    // reassociate: a chain holding an operator of a fixity its file cannot
    // see, regrouped where it runs.
    Binop { op: Rc<str>, l: E, r: E, reassociate: bool },
    Unop { op: UnOp, e: E },
    // ascribed: e : T as the parser expands it; types: | or & where a type is
    // expected; field: v.x given its key.
    App { f: E, a: E, ascribed: bool, types: bool, field: bool },
    PatternLambda { params: Vec<Pattern>, body: E, guard: Option<E> },
    Lambda { params: Vec<Rc<str>>, body: E },
    Ternary { cond: E, then: E, els: E },
    List { v: Vec<E>, types: bool },
    // items: the record's items as written; declared: fields written with their type.
    Record { v: Vec<(Rc<str>, E)>, items: Option<Vec<E>>, declared: Option<Vec<Rc<str>>> },
    RecordAccess { rec: E, field: Rc<str>, argument: Option<E>, scoped: bool },
    Pluck { rec: E, entries: Vec<Entry>, values: Option<E>, quoted: bool },
    SetItem { rec: E, index: E, value: E },
    SetFields { rec: E, entries: Vec<String>, value: E, path: Option<Vec<String>>, aliases: Option<Vec<String>> },
    Pipe { x: E, f: E },
    // style: '(' or '{'.
    Block { stmts: Vec<E>, style: char },
    // declared: a record field written with its type (x : T).
    StmDef { name: Rc<str>, clauses: Vec<Clause>, declared: bool },
    TypeDef(DataDef),
    PatDef { pattern: Pattern, value: E, eager: bool, update: Option<Update> },
}

#[derive(Clone, Debug)]
pub struct Clause {
    pub params: Vec<Pattern>,
    pub body: E,
    pub guard: Option<E>,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    As { left: Box<Pattern>, right: Box<Pattern> },
    // written_first: the old spelling, type before value, at this position.
    Schema { type_: E, value: Box<Pattern>, written_first: Option<usize> },
    Wildcard,
    Var(Rc<str>),
    Int(BigInt),
    Bool(bool),
    Str(Rc<str>),
    Char(char),
    Float(f64),
    List(Vec<Pattern>),
    // op: an infix constructor other than ::.
    Cons { head: Box<Pattern>, tail: Box<Pattern>, op: Option<Rc<str>> },
    TypeBind { name: Rc<str>, value: Box<Pattern> },
    // typed: made from (p : T); head: a lowercase name applied, (sin x).
    Constr { tag: Rc<str>, args: Vec<Pattern>, typed: bool, head: bool },
    RecPat(Vec<(Rc<str>, Rc<str>)>),
    Guarded { value: Box<Pattern>, guard: E },
    Range { lo: BigInt, hi: BigInt },
}

#[derive(Clone, Debug)]
pub struct Logic {
    pub clauses: Vec<Clause>,
    pub owner: Rc<str>,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub tag: Rc<str>,
    pub arity: usize,
    pub fields: Vec<E>,
    pub result: Option<E>,
    pub logic: Option<Logic>,
}

#[derive(Clone, Debug)]
pub struct DataDef {
    pub name: Rc<str>,
    pub parameters: Vec<Rc<str>>,
    pub variants: Vec<Variant>,
    pub extends: bool,
}

#[derive(Clone, Debug)]
pub enum TopLevel {
    Def { name: Rc<str>, clauses: Vec<Clause> },
    Expr(E),
    Type(DataDef),
    PatDef { pattern: Pattern, value: E, eager: bool, update: Option<Update> },
}

pub fn rc(e: Expr) -> E {
    Rc::new(e)
}
pub fn var(name: &str) -> E {
    rc(Expr::Var(name.into()))
}
pub fn app(f: E, a: E) -> E {
    rc(Expr::App { f, a, ascribed: false, types: false, field: false })
}
pub fn binop(op: &str, l: E, r: E) -> E {
    rc(Expr::Binop { op: op.into(), l, r, reassociate: false })
}
pub fn list(v: Vec<E>) -> E {
    rc(Expr::List { v, types: false })
}
pub fn intrinsic(field: &str) -> E {
    rc(Expr::RecordAccess { rec: var("intrinsics"), field: field.into(), argument: None, scoped: false })
}
pub fn upper(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}
pub fn lower(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

// [..] = r opens r: written as this name, which no program can, applied to r.
pub const OPEN: &str = "[..]";
pub fn opening(value: E) -> E {
    app(var(OPEN), value)
}
pub fn is_use(e: &Expr) -> Option<&E> {
    match e {
        Expr::App { f, a, .. } if matches!(&**f, Expr::Var(n) if &**n == OPEN) => Some(a),
        _ => None,
    }
}

// The literal path a call of function is given, written f "path", f $ "path"
// or in parentheses: import "std/text", load "board".
pub fn literal_call<'a>(e: &'a Expr, function: &str) -> Option<&'a str> {
    let (f, a) = match e {
        Expr::App { f, a, .. } => (f, a),
        Expr::Pipe { x, f } => (f, x),
        Expr::Block { stmts, style: '(' } if stmts.len() == 1 => return literal_call(&stmts[0], function),
        _ => return None,
    };
    match (&**f, &**a) {
        (Expr::Var(name), Expr::Str(path)) if &**name == function => Some(path),
        _ => None,
    }
}

// Whether an expression holds _ as a value (a constructor's logic does), not
// as the any a type is given (List _).
pub fn holds_placeholder(e: &Expr) -> bool {
    match e {
        Expr::Placeholder => true,
        Expr::App { a, ascribed: true, .. } => holds_placeholder(a),
        Expr::App { .. } => {
            let mut head = e;
            while let Expr::App { f, .. } = head {
                head = f;
            }
            if matches!(head, Expr::Var(n) if upper(n)) {
                return false;
            }
            children(e).iter().any(|c| holds_placeholder(c))
        }
        _ => children(e).iter().any(|c| holds_placeholder(c)) || clause_bodies(e).iter().any(|c| holds_placeholder(c)),
    }
}

// The expression with each _ replaced (an ascription's type left as it is).
pub fn fill_placeholders(e: &E, by: &E) -> E {
    match &**e {
        Expr::Placeholder => by.clone(),
        Expr::App { f, a, ascribed: true, types, field } => rc(Expr::App { f: f.clone(), a: fill_placeholders(a, by), ascribed: true, types: *types, field: *field }),
        _ => map_children(e, &mut |c| fill_placeholders(c, by)),
    }
}

// An expression's direct subexpressions (patterns' types aside).
pub fn children(e: &Expr) -> Vec<E> {
    match e {
        Expr::Range { lo, second, hi } => [Some(lo.clone()), second.clone(), hi.clone()].into_iter().flatten().collect(),
        Expr::Binop { l, r, .. } => vec![l.clone(), r.clone()],
        Expr::Unop { e, .. } => vec![e.clone()],
        Expr::App { f, a, .. } => vec![f.clone(), a.clone()],
        Expr::PatternLambda { body, guard, .. } => [Some(body.clone()), guard.clone()].into_iter().flatten().collect(),
        Expr::Lambda { body, .. } => vec![body.clone()],
        Expr::Ternary { cond, then, els } => vec![cond.clone(), then.clone(), els.clone()],
        Expr::List { v, .. } => v.clone(),
        Expr::Record { v, items, .. } => match items {
            Some(items) => items.clone(),
            None => v.iter().map(|(_, x)| x.clone()).collect(),
        },
        Expr::RecordAccess { rec, argument, .. } => [Some(rec.clone()), argument.clone()].into_iter().flatten().collect(),
        Expr::Pluck { rec, values, .. } => [Some(rec.clone()), values.clone()].into_iter().flatten().collect(),
        Expr::SetItem { rec, index, value } => vec![rec.clone(), index.clone(), value.clone()],
        Expr::SetFields { rec, value, .. } => vec![rec.clone(), value.clone()],
        Expr::Pipe { x, f } => vec![f.clone(), x.clone()],
        Expr::Block { stmts, .. } => stmts.clone(),
        Expr::PatDef { value, update, .. } => [Some(value.clone()), update.as_ref().map(|u| u.value.clone())].into_iter().flatten().collect(),
        _ => vec![],
    }
}
pub fn clause_bodies(e: &Expr) -> Vec<E> {
    match e {
        Expr::StmDef { clauses, .. } => clauses.iter().flat_map(|c| [Some(c.body.clone()), c.guard.clone()]).flatten().collect(),
        _ => vec![],
    }
}

// The expression with each direct subexpression replaced by f's.
// Where each expression a program wrote is (start and end, as character
// indices, and its source), for a failure to name: weakly, so an
// expression no program holds any more is forgotten.
type Place = (std::rc::Weak<Expr>, usize, usize, Rc<Source>);
// A text the parser read, and the file it is, where a program imports or
// loads it (the program run is the one shown without a name).
pub struct Source {
    pub text: Rc<str>,
    pub file: Option<std::path::PathBuf>,
    // The standard library's: a failure in it is where the program called it.
    pub library: bool,
}
thread_local! {
    static LOCATIONS: std::cell::RefCell<std::collections::HashMap<usize, Place>> = std::cell::RefCell::new(std::collections::HashMap::new());
    // Whether parsing records places (not while the prelude is read).
    pub static RECORDING: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}
pub fn record_location(e: &E, start: usize, end: usize, text: &Rc<Source>) {
    LOCATIONS.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() > 1 << 16 && l.len().is_power_of_two() {
            l.retain(|_, (w, ..)| w.strong_count() > 0);
        }
        l.entry(Rc::as_ptr(e) as usize).or_insert((Rc::downgrade(e), start, end, text.clone()));
    });
}
// Where an expression was written, as the parser recorded it for this node.
pub fn own_location(e: &Expr) -> Option<(usize, usize)> {
    LOCATIONS.with(|l| {
        l.borrow().get(&(e as *const Expr as usize)).filter(|(w, ..)| w.upgrade().is_some_and(|x| std::ptr::eq(&*x, e))).map(|(_, s, t, _)| (*s, *t))
    })
}
// Where an expression was written: its start, end and source (a
// parenthesized one's, where its parentheses are not recorded).
pub fn location(e: &E) -> Option<(usize, usize, Rc<Source>)> {
    if let Expr::Block { stmts, .. } = &**e {
        if let [one] = stmts.as_slice() {
            if let Some(found) = location(one) {
                return Some(found);
            }
        }
    }
    LOCATIONS.with(|l| {
        let l = l.borrow();
        let (w, start, end, text) = l.get(&(Rc::as_ptr(e) as usize))?;
        w.upgrade().filter(|x| Rc::ptr_eq(x, e)).map(|_| (*start, *end, text.clone()))
    })
}

// The place of an expression rebuilt from another (a pass rewriting the
// tree), where the other has one.
fn copy_location(from: &E, to: &E) {
    if let Some((start, end, text)) = LOCATIONS.with(|l| l.borrow().get(&(Rc::as_ptr(from) as usize)).filter(|(w, ..)| w.upgrade().is_some_and(|x| Rc::ptr_eq(&x, from))).map(|(_, s, e, t)| (*s, *e, t.clone()))) {
        record_location(to, start, end, &text);
    }
}

pub fn map_children(e: &E, f: &mut dyn FnMut(&E) -> E) -> E {
    let new = match &**e {
        Expr::Range { lo, second, hi } => Expr::Range { lo: f(lo), second: second.as_ref().map(&mut *f), hi: hi.as_ref().map(&mut *f) },
        Expr::Binop { op, l, r, reassociate } => Expr::Binop { op: op.clone(), l: f(l), r: f(r), reassociate: *reassociate },
        Expr::Unop { op, e } => Expr::Unop { op: *op, e: f(e) },
        Expr::App { f: g, a, ascribed, types, field } => Expr::App { f: f(g), a: f(a), ascribed: *ascribed, types: *types, field: *field },
        Expr::PatternLambda { params, body, guard } => Expr::PatternLambda { params: params.clone(), body: f(body), guard: guard.as_ref().map(&mut *f) },
        Expr::Lambda { params, body } => Expr::Lambda { params: params.clone(), body: f(body) },
        Expr::Ternary { cond, then, els } => Expr::Ternary { cond: f(cond), then: f(then), els: f(els) },
        Expr::List { v, types } => Expr::List { v: v.iter().map(&mut *f).collect(), types: *types },
        Expr::Record { v, items, declared } => Expr::Record {
            v: v.iter().map(|(k, x)| (k.clone(), f(x))).collect(),
            items: items.as_ref().map(|i| i.iter().map(&mut *f).collect()),
            declared: declared.clone(),
        },
        Expr::RecordAccess { rec, field, argument, scoped } => Expr::RecordAccess { rec: f(rec), field: field.clone(), argument: argument.as_ref().map(&mut *f), scoped: *scoped },
        Expr::Pluck { rec, entries, values, quoted } => Expr::Pluck { rec: f(rec), entries: entries.clone(), values: values.as_ref().map(&mut *f), quoted: *quoted },
        Expr::SetItem { rec, index, value } => Expr::SetItem { rec: f(rec), index: f(index), value: f(value) },
        Expr::SetFields { rec, entries, value, path, aliases } => Expr::SetFields { rec: f(rec), entries: entries.clone(), value: f(value), path: path.clone(), aliases: aliases.clone() },
        Expr::Pipe { x, f: g } => Expr::Pipe { x: f(x), f: f(g) },
        Expr::Block { stmts, style } => Expr::Block { stmts: stmts.iter().map(&mut *f).collect(), style: *style },
        Expr::StmDef { name, clauses, declared } => Expr::StmDef {
            name: name.clone(),
            clauses: clauses.iter().map(|c| Clause { params: c.params.clone(), body: f(&c.body), guard: c.guard.as_ref().map(&mut *f) }).collect(),
            declared: *declared,
        },
        Expr::PatDef { pattern, value, eager, update } => Expr::PatDef {
            pattern: pattern.clone(),
            value: f(value),
            eager: *eager,
            update: update.as_ref().map(|u| Update { name: u.name.clone(), value: f(&u.value), error: u.error.clone() }),
        },
        _ => return e.clone(),
    };
    let made = rc(new);
    copy_location(e, &made);
    made
}

// Code with names renamed, as written (no scope is consulted).
pub fn rename_names(e: &E, names: &std::collections::HashMap<Rc<str>, Rc<str>>) -> E {
    match &**e {
        Expr::Var(n) => names.get(n).map(|m| rc(Expr::Var(m.clone()))).unwrap_or_else(|| e.clone()),
        _ => map_children(e, &mut |c| rename_names(c, names)),
    }
}

// Code with the names it reads from outside renamed: a name a lambda, a
// block or a record in it binds is its own there.
pub fn rename_free(e: &E, names: &std::collections::HashMap<Rc<str>, Rc<str>>) -> E {
    let own: Vec<Rc<str>> = match &**e {
        Expr::Var(_) => return rename_names(e, names),
        Expr::Lambda { params, .. } => params.clone(),
        Expr::PatternLambda { params, .. } => params.iter().flat_map(pattern_names).collect(),
        Expr::Block { .. } | Expr::Record { .. } | Expr::List { .. } => children(e).iter().flat_map(|s| match &**s {
            Expr::StmDef { name, .. } => vec![name.clone()],
            Expr::PatDef { pattern, .. } => pattern_names(pattern),
            _ => vec![],
        }).collect(),
        _ => vec![],
    };
    let mut names = names.clone();
    names.retain(|n, _| !own.contains(n));
    map_children(e, &mut |c| rename_free(c, &names))
}

// The names a pattern binds.
pub fn pattern_names(p: &Pattern) -> Vec<Rc<str>> {
    match p {
        Pattern::Var(n) => vec![n.clone()],
        Pattern::As { left, right } => [pattern_names(left), pattern_names(right)].concat(),
        Pattern::TypeBind { name, value } => [vec![name.clone()], pattern_names(value)].concat(),
        Pattern::Schema { value, .. } => pattern_names(value),
        Pattern::List(v) => v.iter().flat_map(pattern_names).collect(),
        Pattern::Cons { head, tail, .. } => [pattern_names(head), pattern_names(tail)].concat(),
        Pattern::Constr { args, .. } => args.iter().flat_map(pattern_names).collect(),
        Pattern::RecPat(v) => v.iter().map(|(_, b)| b.clone()).collect(),
        Pattern::Guarded { value, .. } => pattern_names(value),
        _ => vec![],
    }
}

// A | B and A & B where a type is expected: the union and intersection of types.
pub fn type_operators(e: &E) -> E {
    match &**e {
        Expr::Binop { op, l, r, .. } if &**op == "|" || &**op == "&" => {
            let field = if &**op == "|" { "union" } else { "intersection" };
            rc(Expr::App {
                f: intrinsic(field),
                a: rc(Expr::List { v: vec![type_operators(l), type_operators(r)], types: true }),
                ascribed: false,
                types: true,
                field: false,
            })
        }
        Expr::Block { stmts, style } if stmts.len() == 1 => rc(Expr::Block { stmts: vec![type_operators(&stmts[0])], style: *style }),
        Expr::App { f, a, ascribed, types, field } => rc(Expr::App { f: type_operators(f), a: type_operators(a), ascribed: *ascribed, types: *types, field: *field }),
        _ => e.clone(),
    }
}
