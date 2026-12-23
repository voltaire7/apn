// Proofs of the indices a function's clauses claim for indexed families
// (app (VNil : Vec n a) (ys : Vec m a) = ys : Vec (n + m) a). Indices are
// affine sums over naturals: Z, S k, literals, +, and * by a literal. A
// constructor pattern refines its parameter's index (VNil makes n 0; VCons x r
// makes n one more than r's), and a number is its own index: f 0 = [] claims
// Vect n for n = 0, f (n - 1) makes n - 1 items. A recursive call whose arguments shrink is
// assumed to meet the claim of the clause it takes, one case per clause
// (induction); a name for a constructor or for a function that claims nothing
// is what it is bound to. A claim that differs from its body's index by a constant in a
// case that can happen is wrong: the static run reports it at the definition.
// Anything else is left to the claim's own check. Never evaluates APN.
use super::*;
use crate::ast::{Clause, DataDef, Pattern};
use std::collections::BTreeMap;

// c + Σ coefficient·variable, over the integers (variables stand for naturals).
#[derive(Clone, PartialEq, Debug)]
struct Affine {
    c: i128,
    v: BTreeMap<String, i128>,
}
fn constant(c: i128) -> Affine {
    Affine { c, v: BTreeMap::new() }
}
fn variable(name: &str) -> Affine {
    Affine { c: 0, v: BTreeMap::from([(name.to_string(), 1)]) }
}
fn plus(a: &Affine, b: &Affine, scale: i128) -> Affine {
    let mut v = a.v.clone();
    for (name, k) in &b.v {
        let sum = v.get(name).copied().unwrap_or(0) + scale * k;
        if sum != 0 {
            v.insert(name.clone(), sum);
        } else {
            v.remove(name);
        }
    }
    Affine { c: a.c + scale * b.c, v }
}
fn times(a: &Affine, k: i128) -> Affine {
    plus(&constant(0), a, k)
}

fn unwrap(e: &E) -> E {
    match &**e {
        Expr::Block { stmts, .. } if stmts.len() == 1 && !matches!(&*stmts[0], Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::TypeDef(_)) => unwrap(&stmts[0]),
        _ => e.clone(),
    }
}
fn var_expr(name: &str) -> E {
    Rc::new(Expr::Var(name.into()))
}
// An application's head and arguments (f $ x applies f too; x :: xs and a
// written list apply Cons, [] is Nil).
fn spine(e: &E) -> (E, Vec<E>) {
    let e = unwrap(e);
    match &*e {
        Expr::Pipe { x, f } => {
            let (head, mut args) = spine(f);
            args.push(x.clone());
            return (head, args);
        }
        Expr::Binop { op, l, r, .. } if &**op == "::" => return (var_expr("Cons"), vec![l.clone(), r.clone()]),
        Expr::List { v, types: false } if v.is_empty() => return (var_expr("Nil"), vec![]),
        Expr::List { v, types: false } => {
            let rest = Rc::new(Expr::List { v: v[1..].to_vec(), types: false });
            return (var_expr("Cons"), vec![v[0].clone(), rest]);
        }
        Expr::Binop { op, l, r, reassociate: false } => return (var_expr(op), vec![l.clone(), r.clone()]),
        _ => {}
    }
    let mut args = vec![];
    let mut e = e;
    while let Expr::App { f, a, ascribed: false, .. } = &*e.clone() {
        args.insert(0, a.clone());
        e = unwrap(f);
    }
    (e, args)
}
// A claim: the body ascribed, T x, read as the family applied to its
// arguments and the body.
fn claim_spine(e: &E) -> (E, Vec<E>) {
    let e = unwrap(e);
    match &*e {
        Expr::App { f, a, ascribed: true, .. } => {
            let (head, mut args) = spine(f);
            args.push(a.clone());
            (head, args)
        }
        _ => spine(&e),
    }
}
pub(super) fn lower(e: &E) -> Option<Rc<str>> {
    match &*unwrap(e) {
        Expr::Var(n) if n.starts_with(char::is_lowercase) => Some(n.clone()),
        _ => None,
    }
}
fn head_name(e: &E) -> Option<Rc<str>> {
    match &*unwrap(e) {
        Expr::Var(n) => Some(n.clone()),
        _ => None,
    }
}

// A typed pattern (p : T): T's name, its arguments as expressions, and p.
pub(super) fn typed_pattern(p: &Pattern) -> Option<(Rc<str>, Vec<E>, Pattern)> {
    match p {
        Pattern::TypeBind { value, .. } => typed_pattern(value),
        Pattern::Schema { type_, value, .. } => {
            let (head, args) = spine(type_);
            Some((head_name(&head)?, args, (**value).clone()))
        }
        // (Vec n a p: a type whose arguments are patterns themselves.)
        Pattern::Constr { tag, args, typed: true, .. } => {
            let (value, given) = args.split_last()?;
            Some((tag.clone(), given.iter().map(written_argument).collect(), value.clone()))
        }
        _ => None,
    }
}
// A type's argument written as a pattern, as the expression it reads as.
fn written_argument(p: &Pattern) -> E {
    match p {
        Pattern::Var(n) => Rc::new(Expr::Var(n.clone())),
        Pattern::Int(n) => Rc::new(Expr::Int(n.clone())),
        Pattern::Constr { tag, args, .. } => args.iter().fold(var_expr(tag), |f, a| Rc::new(Expr::App { f, a: written_argument(a), ascribed: false, types: false, field: false })),
        _ => Rc::new(Expr::Placeholder),
    }
}
// The clauses a definition is, however it is written: f = p -> e is f p = e,
// and f x = x ~ [q -> a, r -> b] : T a clause for each alternative.
fn written_clauses(clauses: &[Clause]) -> Vec<Clause> {
    let mut out = vec![];
    for c in clauses {
        let mut c = c.clone();
        while let (Expr::PatternLambda { params, body, guard: None }, None) = (&*unwrap(&c.body), &c.guard) {
            c.params.extend(params.iter().cloned());
            c.body = body.clone();
        }
        match alternatives(&c) {
            Some(each) => out.extend(each),
            None => out.push(c),
        }
    }
    out
}
fn alternatives(c: &Clause) -> Option<Vec<Clause>> {
    let claim = unwrap(&c.body);
    let Expr::App { f, a, ascribed: true, types, field } = &*claim else { return None };
    let matched = unwrap(a);
    let Expr::Binop { op, l, r, .. } = &*matched else { return None };
    if &**op != "~" {
        return None;
    }
    let name = head_name(l)?;
    let Expr::List { v, .. } = &*unwrap(r) else { return None };
    v.iter().map(|alternative| {
        let Expr::PatternLambda { params, body, guard } = &**alternative else { return None };
        let [pattern] = params.as_slice() else { return None };
        let mut found = 0;
        let params = c.params.iter().map(|p| narrowed(p, &name, pattern, &mut found)).collect();
        let made = Rc::new(Expr::App { f: f.clone(), a: body.clone(), ascribed: true, types: *types, field: *field });
        if let Some((start, end, text)) = crate::ast::location(body) {
            crate::ast::record_location(&made, start, end, &text);
        }
        (found == 1).then(|| Clause { params, body: made, guard: c.guard.clone().or(guard.clone()) })
    }).collect()
}
// Code, and a pattern, with the names of constructors as the constructors are
// named (c x r is Cons x r after c = (::)).
fn named(e: &E, names: &HashMap<Rc<str>, Rc<str>>) -> E {
    let e = crate::ast::map_children(e, &mut |c| named(c, names));
    match &*e {
        Expr::Binop { op, l, r, reassociate: false } if names.contains_key(op) => {
            let given = |f: E, a: &E| -> E { Rc::new(Expr::App { f, a: a.clone(), ascribed: false, types: false, field: false }) };
            given(given(var_expr(&names[op]), l), r)
        }
        _ => e,
    }
}
fn named_pattern(p: &Pattern, names: &HashMap<Rc<str>, Rc<str>>) -> Pattern {
    let within = |p: &Pattern| Box::new(named_pattern(p, names));
    match p {
        Pattern::Constr { tag, args, typed, head } => Pattern::Constr {
            tag: names.get(tag).unwrap_or(tag).clone(),
            args: args.iter().map(|a| named_pattern(a, names)).collect(),
            typed: *typed,
            head: *head,
        },
        Pattern::Cons { head, tail, op: Some(op) } if names.contains_key(op) => {
            Pattern::Constr { tag: names[op].clone(), args: vec![*within(head), *within(tail)], typed: false, head: false }
        }
        Pattern::Cons { head, tail, op } => Pattern::Cons { head: within(head), tail: within(tail), op: op.clone() },
        Pattern::As { left, right } => Pattern::As { left: within(left), right: within(right) },
        Pattern::TypeBind { name, value } => Pattern::TypeBind { name: name.clone(), value: within(value) },
        Pattern::Schema { type_, value, written_first } => Pattern::Schema { type_: type_.clone(), value: within(value), written_first: *written_first },
        _ => p.clone(),
    }
}
fn pattern_tags(p: &Pattern, out: &mut Vec<Rc<str>>) {
    match p {
        Pattern::Constr { tag, args, .. } => {
            out.push(tag.clone());
            args.iter().for_each(|a| pattern_tags(a, out));
        }
        Pattern::Cons { head, tail, op } => {
            out.extend(op.clone());
            pattern_tags(head, out);
            pattern_tags(tail, out);
        }
        Pattern::As { left, right } => {
            pattern_tags(left, out);
            pattern_tags(right, out);
        }
        Pattern::TypeBind { value, .. } | Pattern::Schema { value, .. } => pattern_tags(value, out),
        _ => {}
    }
}
// What a clause gives: the value its claim is made of, or all of its body.
fn given_body(c: &Clause) -> E {
    match &*unwrap(&c.body) {
        Expr::App { a, ascribed: true, .. } => a.clone(),
        _ => c.body.clone(),
    }
}
// The names a clause's body reads from outside it, as call_heads finds them.
fn outer_heads(c: &Clause) -> Vec<Rc<str>> {
    let bound: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
    let mut heads = vec![];
    call_heads(&given_body(c), &mut heads);
    heads.retain(|h| !bound.contains(h));
    heads
}
// A parameter whose value a match takes apart: name, then the pattern.
fn narrowed(p: &Pattern, name: &Rc<str>, to: &Pattern, found: &mut usize) -> Pattern {
    match p {
        Pattern::Var(n) if n == name => {
            *found += 1;
            Pattern::As { left: Box::new(p.clone()), right: Box::new(to.clone()) }
        }
        Pattern::Schema { type_, value, written_first } => Pattern::Schema { type_: type_.clone(), value: Box::new(narrowed(value, name, to, found)), written_first: *written_first },
        Pattern::Constr { tag, args, typed: true, head } if !args.is_empty() => {
            let mut args = args.clone();
            let last = args.pop().unwrap();
            args.push(narrowed(&last, name, to, found));
            Pattern::Constr { tag: tag.clone(), args, typed: true, head: *head }
        }
        _ => p.clone(),
    }
}

// What a clause knows: its typed patterns' index names, the family and index
// of each value it binds, and the equations its patterns made, solved.
#[derive(Clone)]
struct World {
    solved: HashMap<String, Affine>,
    names: HashMap<Rc<str>, Affine>,
    values: HashMap<Rc<str>, (Rc<str>, Vec<Option<Affine>>)>,
    order: Vec<String>,
    shown: HashMap<String, String>,
    impossible: bool,
    constrained: bool,
    cases: Vec<String>,
    assumed: Vec<usize>,
    certain: bool,
    serial: Rc<std::cell::Cell<usize>>,
}
impl World {
    fn new() -> World {
        World { solved: HashMap::new(), names: HashMap::new(), values: HashMap::new(), order: vec![], shown: HashMap::new(), impossible: false, constrained: false, cases: vec![], assumed: vec![], certain: true, serial: Rc::new(std::cell::Cell::new(0)) }
    }
    fn fresh(&mut self, name: &str) -> Affine {
        let n = self.serial.get();
        self.serial.set(n + 1);
        let id = format!("{name}#{n}");
        let mut shown = name.to_string();
        while self.shown.values().any(|s| *s == shown) {
            shown.push('\'');
        }
        self.order.push(id.clone());
        self.shown.insert(id.clone(), shown);
        variable(&id)
    }
    fn normal(&self, a: &Affine) -> Affine {
        let mut out = constant(a.c);
        for (name, k) in &a.v {
            let x = match self.solved.get(name) {
                Some(s) => self.normal(s),
                None => variable(name),
            };
            out = plus(&out, &x, *k);
        }
        out
    }
    fn equate(&mut self, a: &Affine, b: &Affine) {
        let d = self.normal(&plus(a, b, -1));
        if d.v.is_empty() {
            if d.c != 0 {
                self.impossible = true;
            }
            return;
        }
        // (Solved for the oldest variable of coefficient ±1: n = k + 1 for
        // Cons x r keeps r's k, so the claim reads in the parts' indices.)
        let pick = self.order.iter().find(|name| matches!(d.v.get(*name), Some(1) | Some(-1))).cloned();
        let Some(pick) = pick else {
            self.constrained = true;
            return;
        };
        let k = d.v[&pick];
        let rest = plus(&d, &variable(&pick), -k);
        self.solved.insert(pick, times(&rest, -k));
        // (A natural is never negative.)
        for name in self.order.clone() {
            let value = self.normal(&variable(&name));
            if value.c < 0 && value.v.values().all(|c| *c <= 0) {
                self.impossible = true;
            }
        }
    }
    fn text(&self, a: &Affine) -> String {
        let n = self.normal(a);
        let mut parts: Vec<String> = vec![];
        for name in &self.order {
            let Some(&k) = n.v.get(name) else { continue };
            let shown = &self.shown[name];
            let term = if k == 1 || k == -1 { shown.clone() } else { format!("{} * {shown}", k.abs()) };
            parts.push(if !parts.is_empty() { format!("{}{term}", if k < 0 { "- " } else { "+ " }) } else if k < 0 { format!("-{term}") } else { term });
        }
        if n.c != 0 || parts.is_empty() {
            parts.push(if parts.is_empty() { n.c.to_string() } else { format!("{} {}", if n.c < 0 { "-" } else { "+" }, n.c.abs()) });
        }
        parts.join(" ")
    }
}

type Index = Vec<Option<Affine>>;
struct Outcome {
    world: World,
    family: Rc<str>,
    index: Index,
}
struct Claim {
    family: Rc<str>,
    args: Vec<E>,
    body: E,
}
// A wrong claim, and the expression it is at.
struct ClaimFailure {
    message: String,
    at: E,
}

// The family of numbers, each its own index.
const NUMBER: &str = "#";
type Parts = HashMap<Rc<str>, (usize, bool)>;

struct Prover<'a> {
    name: Rc<str>,
    clauses: &'a [Clause],
    families: HashMap<Rc<str>, DataDef>,
    positions: HashMap<Rc<str>, Vec<usize>>,
    // The functions called, by name: those whose claims are proven, and those
    // that claim nothing, each call of which is its body.
    callees: &'a HashMap<Rc<str>, Vec<Clause>>,
    // Every mention of the function in its clauses is a call.
    direct: bool,
    // Z and S are the natural numbers' constructors here, not a program's own.
    naturals: bool,
}

impl<'a> Prover<'a> {
    fn family_of(&self, tag: &str) -> Option<Rc<str>> {
        let mut names: Vec<&Rc<str>> = self.families.keys().collect();
        names.sort();
        names.into_iter().find(|f| self.families[*f].variants.iter().any(|v| &*v.tag == tag)).cloned()
    }
    fn claim_of(&self, c: &Clause) -> Option<Claim> {
        let (head, args) = claim_spine(&c.body);
        let family = head_name(&head)?;
        if args.len() != self.families.get(&family)?.parameters.len() + 1 {
            return None;
        }
        Some(Claim { family, args: args[..args.len() - 1].to_vec(), body: args[args.len() - 1].clone() })
    }
    // The index an expression names: n (a typed pattern's name), Z, S
    // e, literals, +, and * by a literal.
    fn affine(&self, e: &E, env: &mut dyn FnMut(&str) -> Option<Affine>) -> Option<Affine> {
        let e = unwrap(e);
        match &*e {
            Expr::Int(n) => n.to_i64().filter(|n| *n >= 0).map(|n| constant(n as i128)),
            Expr::Var(n) if self.naturals && &**n == "Z" => Some(constant(0)),
            Expr::Var(n) => env(n),
            Expr::App { f, a, ascribed: false, .. } if self.naturals && head_name(f).as_deref() == Some("S") => self.affine(a, env).map(|x| plus(&x, &constant(1), 1)),
            Expr::Binop { op, l, r, .. } if matches!(&**op, "+" | "-" | "*") => {
                let l = self.affine(l, env)?;
                let r = self.affine(r, env)?;
                if &**op != "*" {
                    Some(plus(&l, &r, if &**op == "+" { 1 } else { -1 }))
                } else if l.v.is_empty() {
                    Some(times(&r, l.c))
                } else if r.v.is_empty() {
                    Some(times(&l, r.c))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    // A constructor's index from its fields' indices (Cons x r: S of r's).
    fn constructed(&self, w: &mut World, family: &Rc<str>, tag: &str, fields: &[Option<Index>]) -> Index {
        let def = &self.families[family];
        let Some(variant) = def.variants.iter().find(|v| &*v.tag == tag) else { return vec![] };
        let positions = self.positions[family].clone();
        let mut env: HashMap<Rc<str>, Affine> = HashMap::new();
        for (n, spec) in variant.fields.iter().enumerate() {
            let (head, args) = spine(spec);
            if head_name(&head).as_ref() != Some(&def.name) {
                continue;
            }
            for &i in &positions {
                let (Some(arg), Some(Some(index))) = (args.get(i), fields.get(n).map(|f| f.as_ref().and_then(|f| f.get(i).cloned().flatten()))) else { continue };
                if let Some(name) = lower(arg) {
                    env.entry(name).or_insert(index);
                }
            }
        }
        let result: Vec<E> = match &variant.result {
            Some(r) => spine(r).1,
            None => def.parameters.iter().map(|p| var_expr(p)).collect(),
        };
        positions.iter().map(|&i| {
            let arg = result.get(i)?;
            self.affine(arg, &mut |name| match env.get(name) {
                Some(x) => Some(x.clone()),
                None if name.starts_with(char::is_lowercase) => Some(w.fresh(name)),
                None => None,
            })
        }).collect()
    }
    // A parameter pattern bound, given the family and index its value has;
    // depth > 0 marks a part of the argument (r in Cons x r).
    #[allow(clippy::too_many_arguments)]
    fn bind(&self, w: &mut World, parts: &mut Parts, p: &Pattern, at: usize, depth: usize, family: Option<&Rc<str>>, index: Option<&Index>) {
        let meet = |w: &mut World, mine: &Index| {
            if let Some(index) = index {
                for (i, x) in mine.iter().enumerate() {
                    match (x, index.get(i).cloned().flatten()) {
                        (Some(x), Some(y)) => w.equate(x, &y),
                        (None, None) => {}
                        _ => w.constrained = true,
                    }
                }
            }
        };
        match p {
            Pattern::Var(n) => {
                if let Some(f) = family {
                    let index = index.cloned().unwrap_or_else(|| self.positions[f].iter().map(|_| None).collect());
                    if let (NUMBER, Some(Some(x))) = (&**f, index.first()) {
                        match w.names.get(n).cloned() {
                            Some(y) => w.equate(x, &y),
                            None => { w.names.insert(n.clone(), x.clone()); }
                        }
                    }
                    w.values.insert(n.clone(), (f.clone(), index));
                }
                parts.insert(n.clone(), (at, depth > 0));
            }
            Pattern::Int(k) if family.is_some_and(|f| &**f == NUMBER) => match (k.to_i64(), index.and_then(|x| x.first().cloned().flatten())) {
                (Some(k), Some(x)) => w.equate(&x, &constant(k as i128)),
                _ => w.certain = false,
            },
            Pattern::Wildcard => {}
            Pattern::As { left, right } => {
                self.bind(w, parts, left, at, depth, family, index);
                self.bind(w, parts, right, at, depth, family, index);
            }
            Pattern::TypeBind { .. } | Pattern::Schema { .. } | Pattern::Constr { typed: true, .. } => {
                let read = typed_pattern(p);
                let Some((own, args, value)) = read.clone().filter(|(own, args, _)| self.families.get(own).is_some_and(|d| d.parameters.len() == args.len())) else {
                    // (A type that is no indexed family: x : Int says nothing
                    // of an index, a type variable's value keeps its own.)
                    if let Pattern::TypeBind { value, .. } = p {
                        self.bind(w, parts, value, at, depth, family, index);
                        return;
                    }
                    if let (Some((_, _, value)), Some(NUMBER)) = (&read, family.map(|f| &**f)) {
                        self.bind(w, parts, value, at, depth, family, index);
                        return;
                    }
                    w.certain = false;
                    if let Some((_, _, value)) = read {
                        self.bind(w, parts, &value, at, depth, None, None);
                    }
                    return;
                };
                let positions = self.positions[&own].clone();
                let mut mine: Index = vec![];
                for (k, &i) in positions.iter().enumerate() {
                    let given = index.and_then(|x| x.get(k).cloned().flatten());
                    let x = match args.get(i) {
                        None => Some(given.unwrap_or_else(|| w.fresh("i"))),
                        Some(arg) if matches!(&*unwrap(arg), Expr::Placeholder) => Some(given.unwrap_or_else(|| w.fresh("i"))),
                        Some(arg) => match lower(arg).filter(|n| !w.names.contains_key(n)) {
                            Some(n) => {
                                let x = given.unwrap_or_else(|| w.fresh(&n));
                                w.names.insert(n, x.clone());
                                Some(x)
                            }
                            None => {
                                let names = w.names.clone();
                                self.affine(arg, &mut |n| names.get(n).cloned())
                            }
                        },
                    };
                    mine.push(x);
                }
                meet(w, &mine);
                self.bind(w, parts, &value, at, depth, Some(&own), Some(&mine));
            }
            Pattern::Constr { tag, args, .. } => self.bind_constructor(w, parts, tag, args, at, depth, family, index, &meet),
            Pattern::List(ps) if ps.is_empty() => self.bind_constructor(w, parts, "Nil", &[], at, depth, family, index, &meet),
            Pattern::Cons { head, tail, op: None } => {
                let args = [(**head).clone(), (**tail).clone()];
                self.bind_constructor(w, parts, "Cons", &args, at, depth, family, index, &meet)
            }
            _ => w.certain = false,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn bind_constructor(&self, w: &mut World, parts: &mut Parts, tag: &str, args: &[Pattern], at: usize, depth: usize, family: Option<&Rc<str>>, _index: Option<&Index>, meet: &dyn Fn(&mut World, &Index)) {
        let Some(own) = self.family_of(tag).filter(|own| family.is_none_or(|f| f == own)) else {
            w.certain = false;
            return;
        };
        let def = &self.families[&own];
        let variant = def.variants.iter().find(|v| &*v.tag == tag).cloned().unwrap();
        let positions = self.positions[&own].clone();
        let fields: Vec<Option<Index>> = variant.fields.iter().map(|spec| {
            let (head, sargs) = spine(spec);
            if head_name(&head).as_ref() != Some(&def.name) {
                return None;
            }
            Some(positions.iter().map(|&i| Some(w.fresh(sargs.get(i).and_then(lower).as_deref().unwrap_or("i")))).collect())
        }).collect();
        let mine = self.constructed(w, &own, tag, &fields);
        meet(w, &mine);
        for (n, arg) in args.iter().enumerate() {
            let f = fields.get(n).cloned().flatten();
            self.bind(w, parts, arg, at, depth + 1, f.as_ref().map(|_| &own), f.as_ref());
        }
    }
    fn begin(&self, c: &Clause, world: World, given: Option<&[Option<(Rc<str>, Index)>]>) -> (World, Parts) {
        let mut w = world;
        let mut parts = HashMap::new();
        for (n, p) in c.params.iter().enumerate() {
            // (One a number may be: its name's index is the number.)
            let plain = self.plain(p);
            let arg = given.and_then(|g| g.get(n).cloned().flatten()).filter(|a| plain || &*a.0 != NUMBER).or_else(|| {
                let shown = pattern_names(p).first().cloned().unwrap_or_else(|| "i".into());
                plain.then(|| (NUMBER.into(), vec![Some(w.fresh(&shown))]))
            });
            self.bind(&mut w, &mut parts, p, n, 0, arg.as_ref().map(|a| &a.0), arg.as_ref().map(|a| &a.1));
        }
        if c.guard.is_some() {
            w.certain = false;
        }
        (w, parts)
    }
    // A pattern that says nothing of its value but that it is a number: n, 0,
    // (n : Int).
    fn plain(&self, p: &Pattern) -> bool {
        match p {
            Pattern::Var(_) | Pattern::Int(_) => true,
            Pattern::As { left, right } => self.plain(left) && self.plain(right),
            _ => typed_pattern(p).is_some_and(|(own, _, value)| !self.families.contains_key(&own) && self.plain(&value)),
        }
    }
    fn number_at(p: &Pattern) -> Option<BigInt> {
        match p {
            Pattern::Int(k) => Some(k.clone()),
            Pattern::As { left, right } => Self::number_at(left).or_else(|| Self::number_at(right)),
            _ => Self::number_at(&typed_pattern(p)?.2),
        }
    }
    fn tag_at(p: &Pattern) -> Option<Rc<str>> {
        if let Some((_, _, value)) = typed_pattern(p) {
            return Self::tag_at(&value);
        }
        match p {
            Pattern::Constr { tag, .. } => Some(tag.clone()),
            Pattern::List(ps) if ps.is_empty() => Some("Nil".into()),
            Pattern::Cons { op: None, .. } => Some("Cons".into()),
            Pattern::As { left, right } => Self::tag_at(left).or_else(|| Self::tag_at(right)),
            _ => None,
        }
    }
    // A clause can be chosen for some arguments: simple patterns, no guard,
    // and each earlier clause differs from it in a constructor somewhere, or
    // takes one number alone.
    fn reachable(&self, fs: &[Clause], j: usize) -> bool {
        self.begin(&fs[j], World::new(), None).0.certain
            && fs[..j].iter().all(|earlier| earlier.params.iter().enumerate().any(|(n, p)| {
                let Some(q) = fs[j].params.get(n) else { return false };
                let number = Self::number_at(p);
                number.is_some() && number != Self::number_at(q) || matches!((Self::tag_at(p), Self::tag_at(q)), (Some(a), Some(b)) if a != b)
            }))
    }
    // The claim every clause makes of its parameters' indices, keyed
    // parameter:position, if they all make the same.
    fn uniform(&self, fs: &[Clause]) -> Option<(Rc<str>, Vec<Affine>)> {
        let mut found: Option<(Rc<str>, Vec<Affine>)> = None;
        for c in fs {
            let claim = self.claim_of(c)?;
            let mut keys: HashMap<Rc<str>, Affine> = HashMap::new();
            for (n, p) in c.params.iter().enumerate() {
                if self.plain(p) {
                    for name in pattern_names(p) {
                        keys.entry(name).or_insert_with(|| variable(&format!("{n}:0")));
                    }
                }
                let Some((h, args, _)) = typed_pattern(p).filter(|t| self.families.contains_key(&t.0)) else { continue };
                for (at, &i) in self.positions[&h].iter().enumerate() {
                    if let Some(name) = args.get(i).and_then(lower) {
                        keys.entry(name).or_insert_with(|| variable(&format!("{n}:{at}")));
                    }
                }
            }
            let index: Option<Vec<Affine>> = self.positions[&claim.family].iter().map(|&i| self.affine(claim.args.get(i)?, &mut |n| keys.get(n).cloned())).collect();
            let mine = (claim.family.clone(), index?);
            if found.as_ref().is_some_and(|f| *f != mine) {
                return None;
            }
            found = Some(mine);
        }
        found
    }
    // The worlds an expression's value can be in, each with its index; None
    // when the index is not known.
    fn outcomes(&self, e: &E, w: World, depth: usize) -> Option<Vec<Outcome>> {
        let e = unwrap(e);
        if depth > 32 {
            return None;
        }
        if let Expr::Var(n) = &*e {
            if let Some((family, index)) = w.values.get(n).cloned() {
                return Some(vec![Outcome { world: w, family, index }]);
            }
        }
        let names = w.names.clone();
        if let Some(x) = self.affine(&e, &mut |n| names.get(n).cloned()) {
            return Some(vec![Outcome { world: w, family: NUMBER.into(), index: vec![Some(x)] }]);
        }
        // (A condition's value: any of its branches'.)
        if let Expr::Ternary { then, els, .. } = &*e {
            let mut all = vec![];
            for branch in [then, els] {
                all.extend(self.outcomes(branch, w.clone(), depth + 1)?);
            }
            return Some(all);
        }
        // (A claim inside the body is checked where it runs: its index is the
        // claim's.)
        let (chead, cargs) = claim_spine(&e);
        if let Some(family) = head_name(&chead).filter(|h| self.families.contains_key(h)) {
            if cargs.len() == self.families[&family].parameters.len() + 1 {
                let names = w.names.clone();
                let index = self.positions[&family].iter().map(|&i| self.affine(cargs.get(i)?, &mut |n| names.get(n).cloned())).collect();
                return Some(vec![Outcome { world: w, family, index }]);
            }
        }
        let (head, args) = spine(&e);
        let head = head_name(&head)?;
        if let Some(tagged) = self.family_of(&head) {
            let variant = self.families[&tagged].variants.iter().find(|v| v.tag == head).cloned()?;
            if args.len() != variant.arity {
                return None;
            }
            let mut worlds: Vec<(World, Vec<Option<Index>>)> = vec![(w, vec![])];
            for (n, spec) in variant.fields.iter().enumerate() {
                let (field_head, _) = spine(spec);
                let mut next = vec![];
                for (world, fields) in worlds {
                    if head_name(&field_head).as_ref() != Some(&self.families[&tagged].name) {
                        let mut f = fields.clone();
                        f.push(None);
                        next.push((world, f));
                        continue;
                    }
                    for o in self.outcomes(&args[n], world.clone(), depth + 1)? {
                        if o.family != tagged {
                            return None;
                        }
                        let mut f = fields.clone();
                        f.push(Some(o.index));
                        next.push((o.world, f));
                    }
                }
                if next.len() > 64 {
                    return None;
                }
                worlds = next;
            }
            return Some(worlds.into_iter().map(|(mut world, fields)| {
                let index = self.constructed(&mut world, &tagged, &head, &fields);
                Outcome { world, family: tagged.clone(), index }
            }).collect());
        }
        // (A call: one world per clause it can take, with that clause's
        // claim.)
        let recursive = head == self.name;
        let callee: &[Clause] = if recursive {
            if !self.direct {
                return None;
            }
            self.clauses
        } else {
            self.callees.get(&head)?
        };
        if callee.is_empty() || args.len() != callee[0].params.len() {
            return None;
        }
        let mut base = w;
        let mut given: Vec<Option<(Rc<str>, Index)>> = vec![];
        for a in &args {
            let o = self.outcomes(a, base.clone(), depth + 1);
            match o {
                Some(mut o) if o.len() == 1 => {
                    let o = o.pop().unwrap();
                    base = o.world;
                    given.push(Some((o.family, o.index)));
                }
                _ => given.push(None),
            }
        }
        // (Clauses that all claim the same of their parameters' indices need
        // no cases.)
        if let Some((family, same)) = self.uniform(callee) {
            let index: Option<Vec<Affine>> = same.iter().map(|a| {
                let mut out = constant(a.c);
                for (key, k) in &a.v {
                    let (n, at) = key.split_once(':')?;
                    let x = given.get(n.parse::<usize>().ok()?)?.as_ref()?.1.get(at.parse::<usize>().ok()?)?.clone()?;
                    out = plus(&out, &x, *k);
                }
                Some(out)
            }).collect();
            if let Some(index) = index {
                if recursive {
                    base.assumed.extend(0..self.clauses.len());
                }
                return Some(vec![Outcome { world: base, family, index: index.into_iter().map(Some).collect() }]);
            }
        }
        let mut result = vec![];
        for (j, c) in callee.iter().enumerate() {
            let claim = self.claim_of(c);
            if claim.is_none() && recursive {
                return None;
            }
            // (The callee's names are its own.)
            let mut world = base.clone();
            let (names, values) = (std::mem::take(&mut world.names), std::mem::take(&mut world.values));
            let (mut world, _) = self.begin(c, world, Some(&given));
            if world.impossible {
                continue;
            }
            for (n, p) in c.params.iter().enumerate() {
                if let (Some(tag), Expr::Var(arg)) = (Self::tag_at(p), &*unwrap(&args[n])) {
                    world.cases.push(format!("{arg} is {tag}"));
                }
            }
            if !self.reachable(callee, j) {
                world.certain = false;
            }
            if recursive {
                world.assumed.push(j);
            }
            let gives = match claim {
                Some(claim) => {
                    let own = world.names.clone();
                    let index = self.positions[&claim.family].iter().map(|&i| self.affine(claim.args.get(i)?, &mut |n| own.get(n).cloned())).collect();
                    vec![Outcome { world, family: claim.family, index }]
                }
                None => self.outcomes(&c.body, world, depth + 1)?,
            };
            result.extend(gives.into_iter().map(|mut o| {
                o.world.names = names.clone();
                o.world.values = values.clone();
                o
            }));
        }
        Some(result)
    }
}

// Recursive calls of name, and whether every mention of it is one of arity
// arguments.
fn scan(e: &E, name: &str, arity: usize, parts: &Parts, calls: &mut Vec<(Vec<E>, Parts)>, direct: &mut bool) {
    match &**e {
        Expr::App { .. } | Expr::Pipe { .. } => {
            let (head, args) = spine(e);
            if head_name(&head).as_deref() == Some(name) {
                if args.len() == arity {
                    calls.push((args.clone(), parts.clone()));
                } else {
                    *direct = false;
                }
                for a in &args {
                    scan(a, name, arity, parts, calls, direct);
                }
                return;
            }
            if let Expr::App { f, a, .. } = &**e {
                scan(f, name, arity, parts, calls, direct);
                scan(a, name, arity, parts, calls, direct);
            } else if let Expr::Pipe { x, f } = &**e {
                scan(x, name, arity, parts, calls, direct);
                scan(f, name, arity, parts, calls, direct);
            }
        }
        Expr::Var(n) if &**n == name => *direct = false,
        Expr::Binop { l, r, .. } => {
            scan(l, name, arity, parts, calls, direct);
            scan(r, name, arity, parts, calls, direct);
        }
        Expr::Unop { e, .. } => scan(e, name, arity, parts, calls, direct),
        Expr::Ternary { cond, then, els } => {
            for x in [cond, then, els] {
                scan(x, name, arity, parts, calls, direct);
            }
        }
        Expr::List { v, .. } | Expr::Block { stmts: v, .. } => {
            for x in v {
                scan(x, name, arity, parts, calls, direct);
            }
        }
        // (Anything else may mention it in a way not followed.)
        Expr::Lambda { .. } | Expr::PatternLambda { .. } | Expr::Record { .. } | Expr::StmDef { .. } | Expr::PatDef { .. } => {
            if crate::printer::source(e).split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == name) {
                *direct = false;
            }
        }
        _ => {}
    }
}

// The names an expression applies, as deep as the proof follows it.
fn call_heads(e: &E, out: &mut Vec<Rc<str>>) {
    let e = unwrap(e);
    if let Expr::Ternary { then, els, .. } = &*e {
        call_heads(then, out);
        call_heads(els, out);
        return;
    }
    let (head, args) = spine(&e);
    out.extend(head_name(&head));
    for a in &args {
        call_heads(a, out);
    }
}

fn text(e: &E) -> String {
    let e = unwrap(e);
    match &*e {
        Expr::Int(n) => n.to_string(),
        Expr::Var(n) => n.to_string(),
        Expr::Placeholder => "_".into(),
        Expr::Binop { op, l, r, .. } => format!("{} {op} {}", text(l), text(r)),
        Expr::App { f, a, .. } => format!("{} {}", text(f), wrap(&text(a))),
        _ => "…".into(),
    }
}
fn wrap(s: &str) -> String {
    if s.contains(' ') { format!("({s})") } else { s.to_string() }
}

// A family of lists known by its length alone (Vect), as it is declared:
// T n a = Nil -> T 0 a | Cons a (T k a) -> T (k + step) a.
fn counted(name: &Rc<str>, step: usize) -> DataDef {
    let apply = |f: E, a: E| -> E { Rc::new(Expr::App { f, a, ascribed: false, types: false, field: false }) };
    let made = |n: E| apply(apply(var_expr(name), n), var_expr("a"));
    let longer = Rc::new(Expr::Binop { op: "+".into(), l: var_expr("k"), r: Rc::new(Expr::Int(BigInt::from_i64(step as i64))), reassociate: false });
    let variant = |tag: &str, fields: Vec<E>, result: E| crate::ast::Variant { tag: tag.into(), arity: fields.len(), fields, result: Some(result), logic: None };
    DataDef {
        name: name.clone(),
        parameters: vec!["n".into(), "a".into()],
        variants: vec![variant("Nil", vec![], made(Rc::new(Expr::Int(BigInt::from_i64(0))))), variant("Cons", vec![var_expr("a"), made(var_expr("k"))], made(longer))],
        extends: false,
    }
}

impl Engine {
    // The families a function's clauses name (in their claims and typed
    // parameters) that have constructors stating their indices, by name.
    fn indexed_families(&mut self, clauses: &[Clause], env: &Env) -> HashMap<Rc<str>, DataDef> {
        let mut heads: Vec<Rc<str>> = vec![];
        for c in clauses {
            if let Some(h) = head_name(&claim_spine(&c.body).0) {
                heads.push(h);
            }
            heads.extend(c.params.iter().filter_map(|p| typed_pattern(p).map(|t| t.0)));
        }
        let mut out = HashMap::new();
        for h in heads {
            let Some(v) = env.get(&h) else { continue };
            let Ok(t) = self.force(&v) else { continue };
            if let Value::Type(t) = &*t {
                let def = match &t.family {
                    Some(f) => Some(f.def.clone()),
                    None => t.counts.map(|step| counted(&h, step)),
                };
                if let Some(def) = def.filter(|d| d.variants.iter().any(|v| v.result.is_some())) {
                    out.insert(h.clone(), def);
                }
            }
        }
        out
    }

    // What a name is bound to, within a few steps: a constructor or a function
    // under another name.
    fn bound_to(&mut self, name: &Rc<str>, env: &Env) -> Option<V> {
        let v = env.get(name)?;
        self.with_steps(typed::LOOK_STEPS, |e| e.look(&v)).ok()
    }
    fn prelude_naturals(&mut self, env: &Env) -> bool {
        matches!(self.bound_to(&"Z".into(), env).as_deref(), Some(Value::Num(Numeric::Int(k), _)) if k.is_zero())
            && matches!(self.bound_to(&"S".into(), env).as_deref(), Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, a)) if a.is_empty() && &**n == "intrinsics.successor")
    }
    // The clauses a function is, as written_clauses gives them, each
    // constructor under its own name.
    fn canonical(&mut self, clauses: &[Clause], env: &Env) -> Vec<Clause> {
        let clauses = written_clauses(clauses);
        let mut met = vec![];
        for c in &clauses {
            met.extend(outer_heads(c));
            c.params.iter().for_each(|p| pattern_tags(p, &mut met));
        }
        met.sort();
        met.dedup();
        let mut names: HashMap<Rc<str>, Rc<str>> = HashMap::new();
        for n in met {
            let tag: Rc<str> = match self.bound_to(&n, env).as_deref() {
                Some(Value::Native(Native { kind: NativeKind::Constructor { tag, .. }, .. }, a)) if a.is_empty() => tag.clone(),
                Some(Value::Native(Native { kind: NativeKind::Named(k), .. }, a)) if a.is_empty() && &**k == "intrinsics.cons" => "Cons".into(),
                Some(Value::Variant { tag, fields, .. }) if fields.is_empty() => tag.clone(),
                Some(Value::Nil) => "Nil".into(),
                _ => continue,
            };
            if tag != n {
                names.insert(n, tag);
            }
        }
        if names.is_empty() {
            return clauses;
        }
        clauses.into_iter().map(|c| {
            let mut free = names.clone();
            c.params.iter().flat_map(pattern_names).for_each(|n| { free.remove(&n); });
            Clause {
                params: c.params.iter().map(|p| named_pattern(p, &names)).collect(),
                body: named(&crate::ast::rename_free(&c.body, &free), &free),
                guard: c.guard,
            }
        }).collect()
    }

    // The functions the clauses call that a proof reads: those whose own
    // claims are proven, and those that claim nothing, read as their bodies.
    fn callees(&mut self, clauses: &[Clause], env: &Env, busy: &mut Vec<Rc<str>>) -> HashMap<Rc<str>, Vec<Clause>> {
        let mut out = HashMap::new();
        for h in clauses.iter().flat_map(outer_heads) {
            self.callee(&h, env, busy, &mut out);
        }
        out
    }
    fn callee(&mut self, h: &Rc<str>, env: &Env, busy: &mut Vec<Rc<str>>, out: &mut HashMap<Rc<str>, Vec<Clause>>) {
        if out.contains_key(h) || busy.contains(h) {
            return;
        }
        let Some(v) = self.bound_to(h, env) else { return };
        let Value::Clauses(f, applied) = &*v else { return };
        if !applied.is_empty() || f.fallback.is_some() {
            return;
        }
        let clauses = self.canonical(&f.clauses, &f.env);
        let families = self.indexed_families(&clauses, &f.env);
        let claims = clauses.iter().any(|c| head_name(&claim_spine(&c.body).0).is_some_and(|t| families.contains_key(&t)));
        if claims {
            if self.index_claims(h, &f.clauses, &f.env, busy).1 {
                out.insert(h.clone(), clauses);
            }
            return;
        }
        // (Each name its body reads is what it is to the caller, or the proof
        // would read another; one being proven proves nothing here.)
        busy.push(h.clone());
        let read = clauses.iter().flat_map(outer_heads).all(|n| {
            if busy.contains(&n) {
                return false;
            }
            if let (Some(a), Some(b)) = (f.env.get(&n), env.get(&n)) {
                if Rc::ptr_eq(&a, &b) {
                    self.callee(&n, env, busy, out);
                    return true;
                }
            }
            matches!(&*n, "Cons" | "Nil")
        });
        busy.pop();
        if read {
            out.insert(h.clone(), clauses);
        }
    }

    // A wrong claim of a function just defined, whether or not anything calls
    // it: a type error where the claim is written.
    pub(super) fn check_claims(&mut self, name: &Rc<str>, f: &V) -> Result<()> {
        let Value::Clauses(f, _) = &**f else { return Ok(()) };
        if self.checking.is_none() || f.fallback.is_some() {
            return Ok(());
        }
        match self.index_claims(name, &f.clauses, &f.env, &mut vec![]).0 {
            Some(wrong) => Err(placed(mistyped(wrong.message), &wrong.at)),
            None => Ok(()),
        }
    }

    // The first wrong claim a function's clauses make, and whether every
    // clause's claim was proven (a later function may then use them).
    // busy: the functions being proven, which prove nothing for each other.
    fn index_claims(&mut self, name: &Rc<str>, clauses: &[Clause], env: &Env, busy: &mut Vec<Rc<str>>) -> (Option<ClaimFailure>, bool) {
        let written = written_clauses(clauses);
        let clauses = &self.canonical(clauses, env)[..];
        let families = self.indexed_families(clauses, env);
        if families.is_empty() {
            return (None, false);
        }
        // (The index positions of each family: where a constructor's result is
        // computed, Z or S k, not a parameter passed through.)
        let mut positions = HashMap::new();
        for (f, def) in &families {
            let mut at: Vec<usize> = vec![];
            for v in &def.variants {
                if let Some(r) = &v.result {
                    for (n, arg) in spine(r).1.iter().enumerate() {
                        if lower(arg).is_none() && !at.contains(&n) {
                            at.push(n);
                        }
                    }
                }
            }
            at.sort();
            positions.insert(f.clone(), at);
        }
        let mut families = families;
        families.insert(NUMBER.into(), DataDef { name: NUMBER.into(), parameters: vec!["n".into()], variants: vec![], extends: false });
        positions.insert(NUMBER.into(), vec![0]);
        let arity = clauses.first().map_or(0, |c| c.params.len());
        if arity == 0 || clauses.iter().any(|c| c.params.len() != arity) {
            return (None, false);
        }
        // (:: a program defines for itself makes no list; a parameter named as
        // the function is another value.)
        let own = clauses.iter().any(|c| c.params.iter().any(|p| pattern_names(p).contains(name)));
        if own || !matches!(self.prelude_cons(env), Ok(true)) {
            return (None, false);
        }
        let nothing = HashMap::new();
        let mut prover = Prover { name: name.clone(), clauses, families, positions, callees: &nothing, direct: false, naturals: self.prelude_naturals(env) };
        if !clauses.iter().any(|c| prover.claim_of(c).is_some()) {
            return (None, false);
        }
        busy.push(name.clone());
        let callees = self.callees(clauses, env, busy);
        busy.pop();
        prover.callees = &callees;
        let mut calls = vec![];
        let mut direct = true;
        for c in clauses {
            let parts = prover.begin(c, World::new(), None).1;
            scan(&c.body, name, arity, &parts, &mut calls, &mut direct);
        }
        prover.direct = direct;
        let shrinks = |e: &E, parts: &Parts, n: usize| match &*unwrap(e) {
            Expr::Var(a) => parts.get(a) == Some(&(n, true)),
            Expr::Binop { op, l, r, .. } if &**op == "-" => matches!((&*unwrap(l), &*unwrap(r)), (Expr::Var(a), Expr::Int(k)) if parts.get(a).is_some_and(|p| p.0 == n) && k.to_i64().is_some_and(|k| k > 0)),
            _ => false,
        };
        // (A claim is proven where one argument shrinks in every recursive
        // call; a wrong one is wrong however it recurs.)
        let mut all = (0..arity).any(|n| calls.iter().all(|(args, parts)| shrinks(&args[n], parts, n)));
        let mut errors: Vec<(usize, Vec<usize>, ClaimFailure)> = vec![];
        for (n, c) in clauses.iter().enumerate() {
            let Some(claim) = prover.claim_of(c) else {
                all = false;
                continue;
            };
            let (world, _) = prover.begin(c, World::new(), None);
            if world.impossible {
                continue;
            }
            let names = world.names.clone();
            let claimed: Index = prover.positions[&claim.family].iter().map(|&i| prover.affine(claim.args.get(i)?, &mut |n| names.get(n).cloned())).collect();
            let Some(found) = prover.outcomes(&claim.body, world, 0) else {
                all = false;
                continue;
            };
            for o in found {
                if o.world.impossible {
                    continue;
                }
                if o.family != claim.family {
                    all = false;
                    continue;
                }
                for (i, &at) in prover.positions[&claim.family].clone().iter().enumerate() {
                    let (Some(want), Some(have)) = (claimed.get(i).cloned().flatten(), o.index.get(i).cloned().flatten()) else {
                        all = false;
                        continue;
                    };
                    let d = o.world.normal(&plus(&want, &have, -1));
                    if d.v.is_empty() && d.c == 0 {
                        continue;
                    }
                    all = false;
                    if !d.v.is_empty() || !o.world.certain || o.world.constrained || !prover.reachable(clauses, n) {
                        continue;
                    }
                    let when = if o.world.cases.is_empty() { String::new() } else { format!("when {}, ", o.world.cases.join(" and ")) };
                    let source = claim.args.get(at).map(text).unwrap_or_default();
                    let (want, have) = (o.world.text(&want), o.world.text(&have));
                    // (2 is 2 would say nothing.)
                    let differs = if want == source { format!("the body's index is {have}, not {want}") } else { format!("{source} is {want} but the body's index is {have}") };
                    let shown: Vec<String> = claim.args.iter().map(|a| wrap(&text(a))).collect();
                    errors.push((n, o.world.assumed.clone(), ClaimFailure {
                        message: format!("the claim {} {} does not hold: {when}{differs}", claim.family, shown.join(" ")),
                        at: written[n].body.clone(),
                    }));
                }
            }
        }
        // (A wrong claim can make a clause that assumes it look wrong: the one
        // reported assumed only claims with no error of their own.)
        let wrong: Vec<usize> = errors.iter().map(|e| e.0).collect();
        let pick = errors.iter().position(|e| e.1.iter().all(|j| !wrong.contains(j))).or(if errors.is_empty() { None } else { Some(0) });
        match pick {
            Some(k) => (Some(errors.swap_remove(k).2), false),
            None => (None, all),
        }
    }
}
