// A function's type as typeOf describes it: a
// bounded inference over how it is written, for display, which evaluates
// nothing. A type variable keeps its identity, so links between parameters
// and results show (x, y -> x is a -> b -> a).
use crate::ast::*;
use crate::engine::Engine;
use crate::numbers;
use crate::value::*;
use std::collections::HashMap;
use std::rc::Rc;


#[derive(Clone)]
enum S {
    Var(Option<usize>),
    Name(Rc<str>, Vec<usize>),
    Arrow(usize, usize),
    // items: a list of exactly these ([Int,String]); endless: of infinitely
    // many elements ([Int..]); otherwise any number of element.
    List { element: usize, items: Option<Vec<usize>>, endless: bool },
    Union(Vec<usize>),
    // A type constructor not known yet applied to types: map's f a.
    Apply(usize, Vec<usize>),
}

type Locals = HashMap<Rc<str>, usize>;

struct D<'a> {
    engine: &'a mut Engine,
    s: Vec<S>,
    budget: i32,
    active: HashMap<usize, usize>,
}

pub fn describe(engine: &mut Engine, v: &V, element: bool) -> String {
    let mut d = D { engine, s: vec![], budget: 1024, active: HashMap::new() };
    let mut shape = d.inspect(v);
    if element {
        let t = d.resolve(shape);
        shape = match d.s[t].clone() {
            S::List { .. } => d.element_of(t),
            _ => d.fresh(),
        };
    }
    let mut names: HashMap<usize, String> = HashMap::new();
    let mut heads = 0;
    let mut seen = vec![];
    d.find_heads(shape, &mut names, &mut heads, &mut seen);
    let mut count = 0;
    d.show(shape, 0, &mut names, &mut count)
}

fn letter(n: usize) -> String {
    let mut s = ((b'a' + (n % 26) as u8) as char).to_string();
    if n >= 26 {
        s.push_str(&(n / 26).to_string());
    }
    s
}

// A type variable's key among the names in scope, no name being so spelled.
const TYPE: &str = "type ";

impl<'a> D<'a> {
    fn add(&mut self, s: S) -> usize {
        self.s.push(s);
        self.s.len() - 1
    }
    fn fresh(&mut self) -> usize {
        self.add(S::Var(None))
    }
    // A type of this name given these arguments, a list's being a list.
    fn named(&mut self, name: &str, args: Vec<usize>) -> usize {
        if name == "List" && args.len() == 1 {
            return self.list(args[0]);
        }
        self.add(S::Name(name.into(), args))
    }
    fn arrow(&mut self, from: usize, to: usize) -> usize {
        self.add(S::Arrow(from, to))
    }
    fn list(&mut self, element: usize) -> usize {
        self.add(S::List { element, items: None, endless: false })
    }
    fn sequence(&mut self, items: Vec<usize>) -> usize {
        let element = self.fresh();
        self.add(S::List { element, items: Some(items), endless: false })
    }
    fn endless(&mut self, element: usize) -> usize {
        self.add(S::List { element, items: None, endless: true })
    }
    fn ranged(&mut self, element: usize, bounded: bool) -> usize {
        if bounded { self.list(element) } else { self.endless(element) }
    }
    fn join(&mut self, ts: Vec<usize>) -> usize {
        let mut acc = self.fresh();
        for t in ts {
            acc = self.unify(acc, t);
        }
        acc
    }
    // A list's element: one type every item has, where any number is taken.
    fn element_of(&mut self, t: usize) -> usize {
        match self.s[t].clone() {
            S::List { items: Some(items), .. } => self.join(items),
            S::List { element, .. } => element,
            _ => t,
        }
    }
    // A known constructor applied to its first parameters: List x, Result x e.
    fn applied(&mut self, name: &Rc<str>, head_args: &[usize], args: &[usize]) -> usize {
        let all = args.iter().chain(head_args).cloned().collect();
        self.named(name, all)
    }
    fn resolve(&self, mut t: usize) -> usize {
        while let S::Var(Some(l)) = self.s[t] {
            t = l;
        }
        t
    }
    fn occurs(&self, v: usize, t: usize) -> bool {
        let t = self.resolve(t);
        if v == t {
            return true;
        }
        match &self.s[t] {
            S::Arrow(a, b) => self.occurs(v, *a) || self.occurs(v, *b),
            S::List { items: Some(items), .. } => items.iter().any(|a| self.occurs(v, *a)),
            S::List { element, .. } => self.occurs(v, *element),
            S::Name(_, args) => args.iter().any(|a| self.occurs(v, *a)),
            S::Union(cs) => cs.iter().any(|a| self.occurs(v, *a)),
            S::Apply(h, args) => self.occurs(v, *h) || args.iter().any(|a| self.occurs(v, *a)),
            S::Var(_) => false,
        }
    }
    fn unify(&mut self, a: usize, b: usize) -> usize {
        let (a, b) = (self.resolve(a), self.resolve(b));
        if a == b {
            return a;
        }
        if let S::Var(_) = self.s[a] {
            // (APN permits self-application: no infinite type graph.)
            if !self.occurs(a, b) {
                self.s[a] = S::Var(Some(b));
            }
            return a;
        }
        if let S::Var(_) = self.s[b] {
            return self.unify(b, a);
        }
        // f x against a known type maps its first parameter: List x, Option
        // x, Result x e (f is then Result _ e).
        if !matches!(self.s[a], S::Apply(..)) && matches!(self.s[b], S::Apply(..)) {
            return self.unify(b, a);
        }
        if let S::Apply(head, args) = self.s[a].clone() {
            let n = args.len();
            match self.s[b].clone() {
                S::Apply(h2, args2) if args2.len() == n => {
                    self.unify(head, h2);
                    for (x, y) in args.iter().zip(&args2) {
                        self.unify(*x, *y);
                    }
                    return a;
                }
                S::List { .. } if n == 1 => {
                    let l = self.named("List", vec![]);
                    self.unify(head, l);
                    let e = self.element_of(b);
                    self.unify(args[0], e);
                    return b;
                }
                S::Name(name, bargs) if bargs.len() >= n => {
                    let rest = self.add(S::Name(name.clone(), bargs[n..].to_vec()));
                    self.unify(head, rest);
                    for (x, y) in args.iter().zip(&bargs) {
                        self.unify(*x, *y);
                    }
                    return b;
                }
                _ => {}
            }
            let h = self.resolve(head);
            if let S::Name(name, hargs) = self.s[h].clone() {
                let made = self.applied(&name, &hargs, &args);
                return self.unify(made, b);
            }
            return self.add(S::Union(vec![a, b]));
        }
        // A union takes each choice once: one of the same shape unifies with it.
        if matches!(self.s[a], S::Union(_)) || matches!(self.s[b], S::Union(_)) {
            let mut choices = match self.s[a].clone() {
                S::Union(cs) => cs,
                _ => vec![a],
            };
            let others = match self.s[b].clone() {
                S::Union(cs) => cs,
                _ => vec![b],
            };
            for choice in others {
                let c = self.resolve(choice);
                let same = (0..choices.len()).find(|i| {
                    let y = self.resolve(choices[*i]);
                    match (self.s[y].clone(), self.s[c].clone()) {
                        (S::Name(n, xs), S::Name(m, ys)) => n == m && xs.len() == ys.len(),
                        (S::Name(n, xs), S::List { .. }) | (S::List { .. }, S::Name(n, xs)) => self.counted(&n, &xs),
                        (S::Name(..), _) | (_, S::Name(..)) => false,
                        (p, q) => std::mem::discriminant(&p) == std::mem::discriminant(&q),
                    }
                });
                match same {
                    Some(i) => choices[i] = self.unify(choices[i], c),
                    None => choices.push(c),
                }
            }
            return if choices.len() == 1 { choices[0] } else { self.widened(a, b, choices) };
        }
        match (self.s[a].clone(), self.s[b].clone()) {
            (S::Arrow(f1, t1), S::Arrow(f2, t2)) => {
                let f = self.unify(f1, f2);
                let t = self.unify(t1, t2);
                self.arrow(f, t)
            }
            (S::List { element: e1, items: i1, endless: x1 }, S::List { element: e2, items: i2, endless: x2 }) => {
                if let (Some(i1), Some(i2)) = (&i1, &i2) {
                    if i1.len() == i2.len() {
                        let items = i1.iter().zip(i2).map(|(x, y)| self.unify(*x, *y)).collect();
                        return self.sequence(items);
                    }
                }
                if x1 && x2 {
                    let e = self.unify(e1, e2);
                    return self.endless(e);
                }
                let (p, q) = (self.element_of(a), self.element_of(b));
                let e = self.unify(p, q);
                self.list(e)
            }
            (S::Name(n, xs), S::List { .. }) if self.counted(&n, &xs) => {
                let e = self.element_of(b);
                self.unify(xs[1], e);
                a
            }
            (S::List { .. }, S::Name(m, ys)) if self.counted(&m, &ys) => {
                let e = self.element_of(a);
                self.unify(ys[1], e);
                b
            }
            (S::Name(n, xs), S::Name(m, ys)) if n == m && xs.len() == ys.len() => {
                let args = xs.iter().zip(&ys).map(|(x, y)| self.unify(*x, *y)).collect();
                self.add(S::Name(n, args))
            }
            _ => self.widened(a, b, vec![a, b]),
        }
    }
    // A list's type by its length: a Vect n a is a list of a.
    fn counted(&mut self, name: &str, args: &[usize]) -> bool {
        if args.len() != 2 {
            return false;
        }
        let Some(v) = self.engine.program.get(name) else { return false };
        self.engine.force(&v).is_ok_and(|v| matches!(&*v, Value::Type(t) if t.counts.is_some()))
    }
    // Two types met as one: their union, which each now is, so what was
    // bound to either takes it (g 1 then g "a" give g's parameter Int |
    // String). Its choices are copies, so it holds no link to itself.
    fn widened(&mut self, a: usize, b: usize, choices: Vec<usize>) -> usize {
        let copies: Vec<usize> = choices.iter().map(|c| if *c == a || *c == b { self.add(self.s[*c].clone()) } else { *c }).collect();
        let u = self.add(S::Union(copies));
        // (One the union holds deeper stays itself: no infinite type.)
        for t in [a, b] {
            if !self.occurs(t, u) {
                self.s[t] = S::Var(Some(u));
            }
        }
        u
    }
    // x :: xs onto a list of known items is one item longer; onto any other
    // list a different element makes a mixed list, as in a literal.
    fn cons(&mut self, head: usize, tail: usize) -> usize {
        let t = self.resolve(tail);
        match self.s[t].clone() {
            S::List { element, endless: true, .. } => {
                let e = self.unify(head, element);
                self.endless(e)
            }
            S::List { items: Some(items), .. } => {
                let mut all = vec![head];
                all.extend(items);
                self.sequence(all)
            }
            _ => {
                let l = self.list(head);
                self.unify(l, tail)
            }
        }
    }

    // A written type: a lowercase name not given is a type variable, the
    // same wherever it appears; a lambda is the function type it spells out.
    fn declared(&mut self, e: &E, parameters: &mut Locals) -> usize {
        match &**e {
            Expr::Block { stmts, .. } if stmts.len() == 1 => self.declared(&stmts[0], parameters),
            Expr::Var(n) => {
                if !parameters.contains_key(n) && lower(n) {
                    let v = self.fresh();
                    parameters.insert(n.clone(), v);
                }
                match parameters.get(n) {
                    Some(v) => *v,
                    None => self.named(n, vec![]),
                }
            }
            Expr::Int(n) => self.named(&n.to_string(), vec![]),
            Expr::List { v, .. } if v.is_empty() => self.named("[]", vec![]),
            Expr::List { v, .. } => {
                let items = v.iter().map(|x| self.declared(x, parameters)).collect();
                self.sequence(items)
            }
            Expr::Lambda { params, body } => {
                let inputs: Vec<usize> = params.iter().map(|n| self.declared(&var(n), parameters)).collect();
                let mut to = self.declared(body, parameters);
                for from in inputs.into_iter().rev() {
                    to = self.arrow(from, to);
                }
                to
            }
            Expr::PatternLambda { params, body, .. } => {
                let inputs: Vec<usize> = params.iter().map(|p| self.written(p, parameters)).collect();
                let mut to = self.declared(body, parameters);
                for from in inputs.into_iter().rev() {
                    to = self.arrow(from, to);
                }
                to
            }
            Expr::App { f, a, .. } => {
                let g = self.declared(f, parameters);
                let r = self.resolve(g);
                match self.s[r].clone() {
                    S::Var(_) => {
                        let x = self.declared(a, parameters);
                        self.add(S::Apply(g, vec![x]))
                    }
                    S::Apply(h, mut args) => {
                        args.push(self.declared(a, parameters));
                        self.add(S::Apply(h, args))
                    }
                    S::Name(n, mut args) => {
                        args.push(self.declared(a, parameters));
                        self.named(&n, args)
                    }
                    _ => self.fresh(),
                }
            }
            _ => self.fresh(),
        }
    }
    // What a typed pattern writes, its type variables the ones the function's
    // other types name (List a -> a), each a Type where the body reads it.
    fn with_types(&mut self, locals: &mut Locals, read: impl FnOnce(&mut Self, &mut Locals) -> usize) -> usize {
        let mut types: Locals = locals.iter().filter_map(|(n, t)| n.strip_prefix(TYPE).map(|n| (n.into(), *t))).collect();
        let r = read(self, &mut types);
        for (n, t) in types {
            if !locals.contains_key(&n) {
                let held = self.named("Type", vec![]);
                locals.insert(n.clone(), held);
            }
            locals.insert(format!("{TYPE}{n}").into(), t);
        }
        r
    }
    // A pattern of a written function type, read as the type it names.
    fn written(&mut self, p: &Pattern, parameters: &mut Locals) -> usize {
        match p {
            Pattern::Var(n) => self.declared(&var(n), parameters),
            Pattern::Constr { tag, args, .. } => {
                let xs = args.iter().map(|a| self.written(a, parameters)).collect();
                self.named(tag, xs)
            }
            Pattern::List(ps) => {
                let xs = ps.iter().map(|a| self.written(a, parameters)).collect();
                self.sequence(xs)
            }
            // ((f a) e), or (f a e): f a's type applied to e as well.
            Pattern::Schema { type_, value, .. } => {
                let t = self.declared(type_, parameters);
                if let (S::Apply(h, args), Pattern::Var(_)) = (self.s[t].clone(), &**value) {
                    let mut args = args;
                    args.push(self.written(value, parameters));
                    return self.add(S::Apply(h, args));
                }
                if matches!(&**type_, Expr::Var(n) if lower(n)) {
                    let x = self.written(value, parameters);
                    return self.add(S::Apply(t, vec![x]));
                }
                t
            }
            Pattern::TypeBind { name, .. } => self.declared(&var(name), parameters),
            Pattern::Int(n) => self.named(&n.to_string(), vec![]),
            _ => self.fresh(),
        }
    }
    fn constructor(&mut self, family: &Rc<Family>, tag: &str) -> (usize, Vec<usize>) {
        let args: Vec<usize> = family.def.parameters.iter().map(|_| self.fresh()).collect();
        let mut parameters: Locals = family.def.parameters.iter().cloned().zip(args.iter().cloned()).collect();
        let result = self.named(&family.name, args);
        let fields = family.def.variants.iter().find(|v| &*v.tag == tag).map(|v| v.fields.clone()).unwrap_or_default();
        let fields = fields.iter().map(|e| self.declared(e, &mut parameters)).collect();
        (result, fields)
    }
    fn pattern(&mut self, p: &Pattern, env: &Env, locals: &mut Locals, expected: Option<usize>) -> usize {
        let expected = expected.unwrap_or_else(|| self.fresh());
        let result = match p {
            Pattern::As { left, right } => {
                self.pattern(left, env, locals, Some(expected));
                self.pattern(right, env, locals, Some(expected));
                return expected;
            }
            Pattern::Var(n) => {
                if let Some(t) = locals.get(n).cloned() {
                    self.unify(expected, t);
                }
                locals.insert(n.clone(), expected);
                return expected;
            }
            Pattern::Wildcard => return expected,
            Pattern::Int(_) | Pattern::Range { .. } => self.named("Int", vec![]),
            Pattern::Bool(_) => self.named("Bool", vec![]),
            Pattern::Str(_) => self.named("String", vec![]),
            Pattern::Char(_) => self.named("Char", vec![]),
            Pattern::Float(_) => self.named("Float", vec![]),
            Pattern::Schema { type_, value, .. } => {
                // Headed by a free name and given a value (t1 1 t2), it takes a
                // type apart: a Type. Given types (f a) x is a value of one.
                let mut head = type_.clone();
                let mut literal = false;
                while let Expr::App { f, a, .. } = &*head.clone() {
                    literal |= matches!(&**a, Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Char(_));
                    head = f.clone();
                }
                match &*head {
                    Expr::Var(n) if literal && lower(n) && env.get(n).is_none() => {
                        let t = self.named("Type", vec![]);
                        locals.insert(n.clone(), t);
                        let mut e = type_.clone();
                        while let Expr::App { f, a, .. } = &*e.clone() {
                            if let Expr::Var(m) = &**a {
                                self.pattern(&Pattern::Var(m.clone()), env, locals, None);
                            }
                            e = f.clone();
                        }
                        self.pattern(value, env, locals, None);
                        self.named("Type", vec![])
                    }
                    // (A function computes it, sel flag: whatever the value is.)
                    Expr::Var(n) if lower(n) && env.get(n).is_some_and(|v| held_type(&v).is_none()) => return self.pattern(value, env, locals, Some(expected)),
                    _ => {
                        let r = self.with_types(locals, |d, types| d.declared(type_, types));
                        self.pattern(value, env, locals, Some(r));
                        r
                    }
                }
            }
            // ((x : Option a), a type given arguments.)
            Pattern::Constr { tag, args, typed: true, .. } if args.len() > 1 => {
                let (types, value) = args.split_at(args.len() - 1);
                let r = self.with_types(locals, |d, variables| {
                    let xs = types.iter().map(|t| d.written(t, variables)).collect();
                    d.named(tag, xs)
                });
                self.pattern(&value[0], env, locals, Some(r));
                r
            }
            Pattern::Constr { tag, args, typed, .. } => {
                let family = env.get(tag).and_then(|v| family_of(&v));
                match family {
                    Some(f) => {
                        let (r, fields) = self.constructor(&f, tag);
                        for (i, a) in args.iter().enumerate() {
                            let x = fields.get(i).cloned();
                            self.pattern(a, env, locals, x);
                        }
                        r
                    }
                    // Headed by a free name (t1 1 t2) or by a type (Vect n a),
                    // it takes a type apart: a Type, its parts the type's
                    // arguments (a list family's count an Int).
                    None if !typed && !args.is_empty() && (lower(tag) && env.get(tag).is_none() || env.get(tag).is_some_and(|v| matches!(&*v, Value::Type(_)))) => {
                        let counts = env.get(tag).is_some_and(|v| matches!(&*v, Value::Type(t) if t.counts.is_some()));
                        if lower(tag) {
                            let t = self.named("Type", vec![]);
                            locals.insert(tag.clone(), t);
                        }
                        for (i, a) in args.iter().enumerate() {
                            let part = if lower(tag) { None } else if counts && i == 0 { Some(self.named("Int", vec![])) } else { Some(self.named("Type", vec![])) };
                            self.pattern(a, env, locals, part);
                        }
                        self.named("Type", vec![])
                    }
                    None => {
                        // A typed pattern binds a value of its type ((x : UInt8)
                        // a UInt8); a lowercase name holds a type as it is (t = Int).
                        let name = env.get(tag).and_then(|v| held_type(&v)).unwrap_or_else(|| tag.clone());
                        let r = self.named(&name, vec![]);
                        for a in args {
                            self.pattern(a, env, locals, Some(r));
                        }
                        r
                    }
                }
            }
            Pattern::TypeBind { name, value } => {
                // (A name bound to a type is that type: (x : t) after t = Int.)
                if let Some(held) = env.get(name).and_then(|v| held_type(&v)) {
                    let r = self.named(&held, vec![]);
                    self.pattern(value, env, locals, Some(r));
                    return r;
                }
                let t = self.with_types(locals, |d, types| d.declared(&var(name), types));
                self.unify(t, expected);
                return self.pattern(value, env, locals, Some(expected));
            }
            Pattern::List(ps) => {
                let items = ps.iter().map(|x| self.pattern(x, env, locals, None)).collect();
                self.sequence(items)
            }
            Pattern::Cons { head, tail, op: None } => {
                let element = self.fresh();
                let r = self.list(element);
                self.pattern(head, env, locals, Some(element));
                self.pattern(tail, env, locals, Some(r));
                r
            }
            Pattern::Cons { .. } => self.fresh(),
            Pattern::RecPat(v) => {
                for (_, name) in v {
                    let t = self.fresh();
                    locals.insert(name.clone(), t);
                }
                self.named("Record", vec![])
            }
            Pattern::Guarded { value, .. } => return self.pattern(value, env, locals, Some(expected)),
        };
        self.unify(expected, result)
    }
    // A function's clauses: one whose body matches its parameters
    // (x -> y -> [x, y] ~ alternatives) is the alternatives as clauses.
    fn clauses(&mut self, written: &[(Vec<Pattern>, E)], env: &Env, applied: &[V]) -> usize {
        // (What ~ names is read, as any use reads it first.)
        let matcher = env.get("~").and_then(|m| self.engine.force(&m).ok());
        let builtin = matcher.is_some_and(|m| matches!(&*m, Value::Native(Native { kind: NativeKind::Named(n), .. }, a) if &**n == "intrinsics.match" && a.is_empty()));
        let mut all = vec![];
        for (written_params, written_body) in written {
            let mut params = written_params.clone();
            let mut body = written_body.clone();
            while let Expr::Lambda { params: more, body: inner } = &*body.clone() {
                params.extend(more.iter().map(|n| Pattern::Var(n.clone())));
                body = inner.clone();
            }
            match matched_clauses(&params, &body, builtin) {
                Some(cs) => all.extend(cs),
                None => all.push((written_params.clone(), written_body.clone())),
            }
        }
        let shapes = all.iter().map(|(p, b)| self.function(p, b, env, applied, &HashMap::new())).collect();
        self.join(shapes)
    }
    fn function(&mut self, params: &[Pattern], body: &E, env: &Env, applied: &[V], outer: &Locals) -> usize {
        let mut locals = outer.clone();
        // Parameters shadow captured names; repeated names share a type.
        let mut bindings: Locals = outer.iter().filter(|(n, _)| n.starts_with(TYPE)).map(|(n, t)| (n.clone(), *t)).collect();
        let mut inputs = vec![];
        for (i, p) in params.iter().enumerate() {
            let given = applied.get(i).map(|a| self.inspect(a));
            inputs.push(self.pattern(p, env, &mut bindings, given));
        }
        locals.extend(bindings);
        let mut result = self.expr(body, env, &locals);
        for i in (applied.len()..inputs.len()).rev() {
            result = self.arrow(inputs[i], result);
        }
        if params.is_empty() {
            let unit = self.named("[]", vec![]);
            return self.arrow(unit, result);
        }
        result
    }
    fn apply(&mut self, f: usize, argument: usize) -> usize {
        let f = self.resolve(f);
        match self.s[f].clone() {
            S::Arrow(from, to) => {
                self.unify(from, argument);
                to
            }
            S::Var(_) => {
                let result = self.fresh();
                let a = self.arrow(argument, result);
                self.unify(f, a);
                result
            }
            _ => self.fresh(),
        }
    }
    // An operator given its operands, a op b or (op) a b.
    fn operator(&mut self, op: &str, left: &E, right: &E, env: &Env, locals: &Locals) -> usize {
        if ["==", "!=", "<", ">", "<=", ">=", "&&", "||"].contains(&op) {
            return self.named("Bool", vec![]);
        }
        let l = self.expr(left, env, locals);
        let r = self.expr(right, env, locals);
        match op {
            "::" => return self.cons(l, r),
            "$" => return self.apply(l, r),
            "\\" => {
                let input = self.fresh();
                let inner = self.apply(r, input);
                let out = self.apply(l, inner);
                return self.arrow(input, out);
            }
            _ => {}
        }
        // The monad operators have one type, whatever instances they have.
        if [">>=", ">>", "<*>", "<$>", "=<<"].contains(&op) {
            if let Some(m) = env.get(op) {
                let f = self.inspect(&m);
                let g = self.apply(f, l);
                return self.apply(g, r);
            }
        }
        let (a, b) = (self.resolve(l), self.resolve(r));
        if ["+", "-", "*"].contains(&op) {
            if let (S::Name(x, xa), S::Name(y, ya)) = (self.s[a].clone(), self.s[b].clone()) {
                if xa.is_empty() && ya.is_empty() && numbers::numeric_type_name(&x) && numbers::numeric_type_name(&y) {
                    if x == y {
                        return a;
                    }
                    // (An integer literal takes the other operand's type: k + 1.)
                    if matches!(&**right, Expr::Int(_)) {
                        return a;
                    }
                    if matches!(&**left, Expr::Int(_)) {
                        return b;
                    }
                }
            }
        }
        // The remaining overloaded operators have no single sound static rule.
        self.fresh()
    }
    fn expr(&mut self, e: &E, env: &Env, locals: &Locals) -> usize {
        self.budget -= 1;
        if self.budget < 0 {
            return self.fresh();
        }
        match &**e {
            Expr::Unop { op, e: x } => {
                let name = if *op == UnOp::Not { "not" } else { "negate" };
                self.expr(&app(var(name), x.clone()), env, locals)
            }
            Expr::Ternary { cond, then, els } => {
                self.expr(cond, env, locals);
                let (a, b) = (self.expr(then, env, locals), self.expr(els, env, locals));
                self.unify(a, b)
            }
            Expr::RecordAccess { rec, field, scoped: false, .. } => self.expr(&app(rec.clone(), rc(Expr::Str(field.clone()))), env, locals),
            Expr::Binop { op, l, r, reassociate: false } => self.operator(op, l, r, env, locals),
            Expr::Pipe { x, f } => self.operator("$", f, x, env, locals),
            Expr::Range { lo, hi, .. } => {
                let l = self.expr(lo, env, locals);
                self.ranged(l, hi.is_some())
            }
            Expr::Record { items: None, declared: None, .. } => self.fresh(),
            Expr::Record { .. } => self.named("Record", vec![]),
            Expr::Numeric(n) => self.named(numbers::numeric_type(n, None), vec![]),
            Expr::Int(_) => self.named("Int", vec![]),
            Expr::Float(_) => self.named("Float", vec![]),
            Expr::Bool(_) => self.named("Bool", vec![]),
            Expr::Str(_) => self.named("String", vec![]),
            Expr::Char(_) => self.named("Char", vec![]),
            Expr::Var(n) => match locals.get(n) {
                Some(t) => *t,
                None => match env.get(n) {
                    Some(v) => self.inspect(&v),
                    None => self.fresh(),
                },
            },
            Expr::List { v, .. } => {
                let items = v.iter().map(|x| self.expr(x, env, locals)).collect();
                self.sequence(items)
            }
            Expr::Lambda { params, body } => {
                let ps: Vec<Pattern> = params.iter().map(|n| Pattern::Var(n.clone())).collect();
                self.function(&ps, body, env, &[], locals)
            }
            Expr::PatternLambda { params, body, .. } => self.function(params, body, env, &[], locals),
            Expr::App { f, a, .. } => {
                // A match on a Bool (c ? a : b written as truthy c [True = a,
                // False = b]): its alternatives share one type.
                if let Expr::Record { v, .. } = &**a {
                    let yes = v.iter().find(|(k, _)| &**k == "True");
                    let no = v.iter().find(|(k, _)| &**k == "False");
                    let head_ok = matches!(&**f, Expr::Bool(_)) || matches!(&**f, Expr::App { f: g, .. } if matches!(&**g, Expr::Var(n) if &**n == "truthy"));
                    if let (Some((_, y)), Some((_, n)), true, 2) = (yes, no, head_ok, v.len()) {
                        let value = match &**f {
                            Expr::App { a: c, .. } => c.clone(),
                            _ => f.clone(),
                        };
                        self.expr(&value, env, locals);
                        let (p, q) = (self.expr(y, env, locals), self.expr(n, env, locals));
                        return self.unify(p, q);
                    }
                }
                if let Expr::App { f: g, a: l, .. } = &**f {
                    if let Expr::Var(op) = &**g {
                        if is_operator_name(op) && !locals.contains_key(op) {
                            return self.operator(op, l, a, env, locals);
                        }
                    }
                }
                // A range written as its function (enumFrom a).
                let mut args = vec![];
                let mut head = e.clone();
                while let Expr::App { f, a, .. } = &*head.clone() {
                    args.insert(0, a.clone());
                    head = f.clone();
                }
                if let Expr::Var(n) = &*head {
                    let arity = match &**n {
                        "enumFrom" => 1,
                        "enumFromThen" | "enumFromTo" => 2,
                        "enumFromThenTo" => 3,
                        _ => 0,
                    };
                    if arity > 0 && arity == args.len() {
                        let l = self.expr(&args[0], env, locals);
                        return self.ranged(l, n.ends_with("To"));
                    }
                }
                if let Expr::Var(n) = &**f {
                    if !locals.contains_key(n) {
                        if let Some(v) = env.get(n) {
                            if let Value::Type(t) = &*settled(&v) {
                                return self.named(&t.name, vec![]);
                            }
                        }
                    }
                }
                // (value : List a) is of the type written, its value's code
                // telling only what it reads.
                if let Expr::App { ascribed: true, .. } = &**e {
                    let written = crate::parser::bare_type(f);
                    let mut head = written.clone();
                    while let Expr::App { f, .. } = &*head.clone() {
                        head = crate::parser::bare_type(f);
                    }
                    let names_type = match &*head {
                        Expr::List { v, .. } => v.iter().all(|x| matches!(&**x, Expr::Var(_))),
                        Expr::Var(n) => locals.contains_key(&*format!("{TYPE}{n}")) || !lower(n) && !Rc::ptr_eq(&head, &written),
                        _ => false,
                    };
                    if names_type {
                        self.expr(a, env, locals);
                        return self.with_types(&mut locals.clone(), |d, types| d.declared(&written, types));
                    }
                }
                let (g, x) = (self.expr(f, env, locals), self.expr(a, env, locals));
                self.apply(g, x)
            }
            Expr::Block { stmts, .. } => {
                let mut scope = locals.clone();
                let mut result = self.named("[]", vec![]);
                for (n, s) in stmts.iter().enumerate() {
                    match &**s {
                        // (x <- m, then the rest, is m >>= x -> the rest.)
                        Expr::PatDef { pattern, value, eager: true, update: None } if n + 1 < stmts.len() => {
                            let rest = Rc::new(Expr::Block { stmts: stmts[n + 1..].to_vec(), style: '{' });
                            let then = Rc::new(Expr::PatternLambda { params: vec![pattern.clone()], body: rest, guard: None });
                            return self.operator(">>=", value, &then, env, &scope);
                        }
                        Expr::StmDef { name, clauses, .. } => {
                            // (A new name is in scope in its own definition: x = f x.)
                            let own = (!scope.contains_key(name)).then(|| self.fresh());
                            if let Some(own) = own {
                                scope.insert(name.clone(), own);
                            }
                            let shapes: Vec<usize> = clauses.iter().map(|c| if c.params.is_empty() { self.expr(&c.body, env, &scope) } else { self.function(&c.params, &c.body, env, &[], &scope) }).collect();
                            let mut t = self.join(shapes);
                            if let Some(own) = own {
                                t = self.unify(own, t);
                            }
                            scope.insert(name.clone(), t);
                            result = self.named("[]", vec![]);
                        }
                        Expr::PatDef { pattern, value, .. } => {
                            let mut bindings = Locals::new();
                            let v = self.expr(value, env, &scope);
                            self.pattern(pattern, env, &mut bindings, Some(v));
                            scope.extend(bindings);
                            result = self.named("[]", vec![]);
                        }
                        _ => result = self.expr(s, env, &scope),
                    }
                }
                result
            }
            _ => self.fresh(),
        }
    }
    fn inspect(&mut self, v: &V) -> usize {
        self.budget -= 1;
        if self.budget < 0 {
            return self.fresh();
        }
        let key = Rc::as_ptr(v) as *const u8 as usize;
        if let Some(t) = self.active.get(&key) {
            return *t;
        }
        let pending = self.fresh();
        self.active.insert(key, pending);
        let result = self.inspect_value(v);
        self.unify(pending, result);
        self.active.remove(&key);
        result
    }
    fn inspect_value(&mut self, v: &V) -> usize {
        match &**v {
            Value::Num(n, t) => self.named(numbers::numeric_type(n, t.as_deref()), vec![]),
            Value::Type(_) => self.named("Type", vec![]),
            Value::Pointer(_) => self.named("Pointer", vec![]),
            Value::Thunk(cell, _) => {
                let state = match &*cell.borrow() {
                    Thunk::Done(x) => Ok(x.clone()),
                    Thunk::Pending(e, env) => Err(Some((e.clone(), env.clone()))),
                    _ => Err(None),
                };
                match state {
                    Ok(x) => self.inspect(&x),
                    Err(Some((e, env))) => self.expr(&e, &env, &HashMap::new()),
                    Err(None) => self.fresh(),
                }
            }
            Value::Nil => self.sequence(vec![]),
            Value::Cons(h, t) => {
                // (A list that is its own tail, xs = 1 :: xs, is endless.)
                let head = self.inspect(h);
                let tail = self.inspect(t);
                let own = self.active.get(&(Rc::as_ptr(v) as *const u8 as usize)).cloned();
                if Some(tail) == own { self.endless(head) } else { self.cons(head, tail) }
            }
            Value::Closure { params, at, body, env, .. } => {
                let ps: Vec<Pattern> = params[*at..].iter().map(|n| Pattern::Var(n.clone())).collect();
                self.clauses(&[(ps, body.clone())], env, &[])
            }
            Value::Clauses(cf, applied) => {
                let written: Vec<(Vec<Pattern>, E)> = cf.clauses.iter().map(|c| (c.params.clone(), c.body.clone())).collect();
                self.clauses(&written, &cf.env, applied)
            }
            Value::Native(n, applied) => {
                let mut result = match &n.kind {
                    NativeKind::Constructor { tag, family: Some(f), .. } => {
                        let (r, fields) = self.constructor(f, tag);
                        fields.into_iter().rev().fold(r, |to, from| self.arrow(from, to))
                    }
                    NativeKind::Contract { from, to, .. } => {
                        let (a, b) = (crate::show::render(self.engine, from, false).unwrap_or_default(), crate::show::render(self.engine, to, false).unwrap_or_default());
                        let (a, b) = (self.named(&a, vec![]), self.named(&b, vec![]));
                        self.arrow(a, b)
                    }
                    NativeKind::Named(name) => self.native(name, n.arity),
                    NativeKind::Constructor { .. } => self.fresh(),
                    NativeKind::Host { .. } | NativeKind::Tree(..) => self.fresh(),
                    // (A C function: its parameter and result types.)
                    NativeKind::Foreign(foreign) => {
                        let crate::value::Foreign { parameters, result, action, .. } = &**foreign;
                        let r = self.named(result, vec![]);
                        let r = if *action { self.named("IO", vec![r]) } else { r };
                        parameters.iter().rev().fold(r, |to, p| {
                            let from = self.named(p, vec![]);
                            self.arrow(from, to)
                        })
                    }
                };
                for arg in applied {
                    let x = self.inspect(arg);
                    result = self.apply(result, x);
                }
                if n.arity == 0 {
                    let unit = self.named("[]", vec![]);
                    return self.arrow(unit, result);
                }
                result
            }
            Value::Variant { tag, family: Some(f), .. } => self.constructor(f, tag).0,
            Value::Variant { .. } => self.named("Variant", vec![]),
            Value::Bool(_) => self.named("Bool", vec![]),
            Value::Str(..) => self.named("String", vec![]),
            Value::Char(_) => self.named("Char", vec![]),
            Value::Record(_) => self.named("Record", vec![]),
            Value::Mutable(_) => self.named("Mutable", vec![]),
            Value::Map(_) => self.named("HashMap", vec![]),
            Value::Io(_) => self.named("IO", vec![]),
            // (An undecided value is in whatever monad its context names.)
            Value::Pending(_) => self.fresh(),
            Value::Range(lo, ..) => {
                let t = self.named(numbers::numeric_type(lo, None), vec![]);
                self.endless(t)
            }
        }
    }
    // A native's type: the few it shows as intrinsics (map and >>= over any
    // functor, length of anything) are written here; the others are the
    // checker's signature (its first case), else a function of fresh types.
    fn native(&mut self, name: &str, arity: usize) -> usize {
        let shown_apart = ["map", "intrinsics.bind", "intrinsics.ap", "length"].contains(&name);
        if let Some(text) = crate::engine::typed::shown_signature(name).filter(|_| !shown_apart) {
            let parsed = self.engine.signatures.entry(text).or_insert_with(|| match crate::parser::parse(text).ok()?.statements.first() {
                Some(TopLevel::Expr(e)) => Some(e.clone()),
                _ => None,
            });
            if let Some(e) = parsed.clone() {
                return self.declared(&e, &mut HashMap::new());
            }
        }
        let (a, b, f) = (self.fresh(), self.fresh(), self.fresh());
        let held = |d: &mut Self, x: usize| d.add(S::Apply(f, vec![x]));
        match name {
            "map" => {
                let (ab, ha, hb) = (self.arrow(a, b), held(self, a), held(self, b));
                let rest = self.arrow(ha, hb);
                self.arrow(ab, rest)
            }
            "intrinsics.bind" => {
                let (ha, hb, hb2) = (held(self, a), held(self, b), held(self, b));
                let k = self.arrow(a, hb);
                let rest = self.arrow(k, hb2);
                self.arrow(ha, rest)
            }
            "intrinsics.ap" => {
                let ab = self.arrow(a, b);
                let (hab, ha, hb) = (held(self, ab), held(self, a), held(self, b));
                let rest = self.arrow(ha, hb);
                self.arrow(hab, rest)
            }
            "length" => {
                let int = self.named("Int", vec![]);
                self.arrow(a, int)
            }
            _ => {
                let mut result = self.fresh();
                for _ in 0..arity {
                    let input = self.fresh();
                    result = self.arrow(input, result);
                }
                result
            }
        }
    }

    // A variable applied to types (map's f a) is named f, g, ...; the others
    // a, b, ... in order, skipping those names.
    fn find_heads(&self, t: usize, names: &mut HashMap<usize, String>, heads: &mut usize, seen: &mut Vec<usize>) {
        let t = self.resolve(t);
        if seen.contains(&t) {
            return;
        }
        seen.push(t);
        match &self.s[t] {
            S::Apply(h, args) => {
                let head = self.resolve(*h);
                if matches!(self.s[head], S::Var(_)) && !names.contains_key(&head) {
                    names.insert(head, letter(5 + *heads));
                    *heads += 1;
                }
                self.find_heads(*h, names, heads, seen);
                for a in args {
                    self.find_heads(*a, names, heads, seen);
                }
            }
            S::Arrow(a, b) => {
                self.find_heads(*a, names, heads, seen);
                self.find_heads(*b, names, heads, seen);
            }
            S::List { items: Some(items), .. } => items.iter().for_each(|x| self.find_heads(*x, names, heads, seen)),
            S::List { element, .. } => self.find_heads(*element, names, heads, seen),
            S::Name(_, args) => args.iter().for_each(|x| self.find_heads(*x, names, heads, seen)),
            S::Union(cs) => cs.iter().for_each(|x| self.find_heads(*x, names, heads, seen)),
            S::Var(_) => {}
        }
    }
    fn show(&mut self, t: usize, precedence: u8, names: &mut HashMap<usize, String>, count: &mut usize) -> String {
        let t = self.resolve(t);
        match self.s[t].clone() {
            S::Var(_) => {
                if !names.contains_key(&t) {
                    let taken: Vec<String> = names.values().cloned().collect();
                    while taken.contains(&letter(*count)) {
                        *count += 1;
                    }
                    names.insert(t, letter(*count));
                    *count += 1;
                }
                names[&t].clone()
            }
            // [Int,Float] is a positional type; a list of any length is List Int.
            S::List { items: Some(items), .. } => {
                let texts: Vec<String> = items.iter().map(|x| self.show(*x, 0, names, count)).collect();
                format!("[{}]", crate::show::items_text(&texts))
            }
            S::List { element, endless: true, .. } => {
                let inner = self.show(element, 0, names, count);
                let e = self.resolve(element);
                if matches!(self.s[e], S::Union(_)) { format!("[({inner})..]") } else { format!("[{inner}..]") }
            }
            S::List { element, .. } => {
                let text = format!("List {}", self.show(element, 2, names, count));
                if precedence > 1 { format!("({text})") } else { text }
            }
            S::Name(n, args) => {
                let mut text = n.to_string();
                for a in &args {
                    text.push(' ');
                    text.push_str(&self.show(*a, 2, names, count));
                }
                if !args.is_empty() && precedence > 1 { format!("({text})") } else { text }
            }
            S::Arrow(a, b) => {
                let text = format!("{} -> {}", self.show(a, 1, names, count), self.show(b, 0, names, count));
                if precedence > 0 { format!("({text})") } else { text }
            }
            S::Apply(h, args) => {
                let head = self.resolve(h);
                if let S::Name(n, hargs) = self.s[head].clone() {
                    let made = self.applied(&n, &hargs, &args);
                    return self.show(made, precedence, names, count);
                }
                let parts: Vec<String> = args.iter().map(|x| self.show(*x, 2, names, count)).collect();
                let text = format!("{} {}", self.show(head, 2, names, count), parts.join(" "));
                if precedence > 1 { format!("({text})") } else { text }
            }
            S::Union(cs) => {
                let mut texts: Vec<String> = vec![];
                for c in cs {
                    let r = self.resolve(c);
                    let parts = match self.s[r].clone() {
                        S::Union(inner) => inner.iter().map(|x| self.show(*x, 0, names, count)).collect(),
                        _ => vec![self.show(c, 0, names, count)],
                    };
                    for p in parts {
                        if !texts.contains(&p) {
                            texts.push(p);
                        }
                    }
                }
                let text = texts.join(" | ");
                if precedence > 1 { format!("({text})") } else { text }
            }
        }
    }
}

// A value as it stands, through thunks already evaluated (none is run).
fn settled(v: &V) -> V {
    let mut v = v.clone();
    loop {
        let next = match &*v {
            Value::Thunk(cell, _) => match &*cell.borrow() {
                Thunk::Done(x) => Some(x.clone()),
                _ => None,
            },
            _ => None,
        };
        match next {
            Some(x) => v = x,
            None => return v,
        }
    }
}
fn family_of(v: &V) -> Option<Rc<Family>> {
    match &*settled(v) {
        Value::Native(Native { kind: NativeKind::Constructor { family, .. }, .. }, _) => family.clone(),
        Value::Variant { family, .. } => family.clone(),
        Value::Type(t) => t.family.clone(),
        _ => None,
    }
}
// The name of the type a binding holds, as far as known without running it:
// its value, or the type its definition names (t = Int is Int).
fn held_type(v: &V) -> Option<Rc<str>> {
    match &**v {
        Value::Thunk(cell, _) => match &*cell.borrow() {
            Thunk::Done(x) => held_type(x),
            Thunk::Pending(e, _) => match &**e {
                Expr::Var(n) if upper(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        },
        Value::Type(t) if !lower(&t.name) => Some(t.name.clone()),
        _ => None,
    }
}
fn is_operator_name(n: &str) -> bool {
    crate::parser::is_operator_name(n)
}

// A function whose body matches its parameters in order (x -> x ~
// alternatives, or [x, y] ~ ... for two) is the function of the
// alternatives as clauses. Not when an alternative is guarded or reads a
// parameter, nor when two have equivalent patterns.
fn matched_clauses(params: &[Pattern], body: &E, builtin: bool) -> Option<Vec<(Vec<Pattern>, E)>> {
    let names: Vec<Rc<str>> = params.iter().map(|p| match p {
        Pattern::Var(n) => Some(n.clone()),
        _ => None,
    }).collect::<Option<_>>()?;
    if names.is_empty() || (1..names.len()).any(|i| names[..i].contains(&names[i])) || !builtin {
        return None;
    }
    let mut body = body.clone();
    while let Expr::Block { stmts, .. } = &*body.clone() {
        if stmts.len() != 1 {
            break;
        }
        body = stmts[0].clone();
    }
    let (value, alternatives) = match &*body {
        Expr::Binop { op, l, r, .. } if &**op == "~" => (l.clone(), r.clone()),
        Expr::App { f, a, .. } => match &**f {
            Expr::App { f: g, a: v, .. } if matches!(&**g, Expr::Var(n) if &**n == "~") => (v.clone(), a.clone()),
            _ => return None,
        },
        _ => return None,
    };
    let Expr::List { v: alts, .. } = &*alternatives else { return None };
    if alts.is_empty() {
        return None;
    }
    let parameter = |e: &E, n: usize| matches!(&**e, Expr::Var(m) if *m == names[n]);
    let whole = names.len() == 1 && parameter(&value, 0);
    let listed = matches!(&*value, Expr::List { v, .. } if v.len() == names.len() && v.iter().enumerate().all(|(n, x)| parameter(x, n)));
    if !whole && !listed {
        return None;
    }
    let mut clauses = vec![];
    for x in alts {
        let (p, b) = match &**x {
            Expr::PatternLambda { params, body, guard: None } if params.len() == 1 => (params[0].clone(), body.clone()),
            Expr::Lambda { params, body } if params.len() == 1 => (if &*params[0] == "_" { Pattern::Wildcard } else { Pattern::Var(params[0].clone()) }, body.clone()),
            _ => return None,
        };
        let bound = pattern_names(&p);
        let read: Vec<&Rc<str>> = names.iter().filter(|n| !bound.contains(n)).collect();
        if mentions(&b, &read) {
            return None;
        }
        if names.len() == 1 {
            clauses.push((vec![p], b));
        } else if let Pattern::List(ps) = &p {
            if ps.len() != names.len() {
                return None;
            }
            clauses.push((ps.clone(), b));
        } else {
            return None;
        }
    }
    let keys: Vec<String> = clauses.iter().map(|(p, b)| crate::engine::clause_key(&"".into(), &Clause { params: p.clone(), body: b.clone(), guard: None })).collect();
    if (1..keys.len()).any(|i| keys[..i].contains(&keys[i])) {
        return None;
    }
    Some(clauses)
}
fn mentions(e: &E, names: &[&Rc<str>]) -> bool {
    match &**e {
        Expr::Var(n) => names.contains(&n),
        _ => children(e).iter().any(|c| mentions(c, names)),
    }
}

// The head of the type a function gives after n arguments (Option for
// return = Some, Parser for return x = Parser ...), as described.
pub fn result_head(engine: &mut Engine, v: &V, n: usize) -> Option<Rc<str>> {
    let mut d = D { engine, s: vec![], budget: 1024, active: HashMap::new() };
    let mut t = d.inspect(v);
    for _ in 0..n {
        let r = d.resolve(t);
        match d.s[r] {
            S::Arrow(_, to) => t = to,
            _ => return None,
        }
    }
    let r = d.resolve(t);
    match &d.s[r] {
        S::Name(name, _) => Some(name.clone()),
        S::List { .. } => Some("List".into()),
        S::Apply(h, _) => match &d.s[d.resolve(*h)] {
            S::Name(name, _) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

// The head of the type an expression is inferred to have (Result for
// c ? return x : Err e), as described, evaluating nothing.
pub fn expr_head(engine: &mut Engine, e: &E, env: &Env) -> Option<Rc<str>> {
    head_of(engine, e, env, false)
}
// The same, the names a function takes being of any type.
pub fn written_head(engine: &mut Engine, e: &E, env: &Env) -> Option<Rc<str>> {
    head_of(engine, e, env, true)
}
fn head_of(engine: &mut Engine, e: &E, env: &Env, open: bool) -> Option<Rc<str>> {
    let mut d = D { engine, s: vec![], budget: 1024, active: HashMap::new() };
    let mut locals = HashMap::new();
    let mut at = Some(env.clone()).filter(|_| open);
    while let Some(scope) = at {
        if scope.parameters {
            for n in scope.vars.borrow().keys() {
                let t = d.fresh();
                locals.entry(n.clone()).or_insert(t);
            }
        }
        at = scope.parent.clone();
    }
    let t = d.expr(e, env, &locals);
    let r = d.resolve(t);
    match &d.s[r] {
        S::Name(name, _) => Some(name.clone()),
        S::List { .. } => Some("List".into()),
        S::Apply(h, _) => match &d.s[d.resolve(*h)] {
            S::Name(name, _) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

// The type of the items of the list an expression makes, when it is one
// named type (String for map (x -> "s") [1]), else None.
pub fn expr_item_type(engine: &mut Engine, e: &E, env: &Env) -> Option<Rc<str>> {
    let mut d = D { engine, s: vec![], budget: 1024, active: HashMap::new() };
    let t = d.expr(e, env, &HashMap::new());
    let r = d.resolve(t);
    let element = match d.s[r].clone() {
        S::List { element, items: None, .. } => element,
        // (Items written: of one named type, as [UserId 1]'s are.)
        S::List { items: Some(items), .. } => {
            let names: Vec<Option<Rc<str>>> = items.iter().map(|x| {
                let x = d.resolve(*x);
                match &d.s[x] {
                    S::Name(name, _) => Some(name.clone()),
                    _ => None,
                }
            }).collect();
            return match names.first() {
                Some(Some(first)) if names.iter().all(|n| n.as_ref() == Some(first)) => Some(first.clone()),
                _ => None,
            };
        }
        // (map's f b, f read as List.)
        S::Apply(h, args) if args.len() == 1 => {
            let h = d.resolve(h);
            match &d.s[h] {
                S::Name(name, _) if &**name == "List" => args[0],
                S::List { .. } => args[0],
                _ => return None,
            }
        }
        _ => return None,
    };
    let element = d.resolve(element);
    match &d.s[element] {
        S::Name(name, _) => Some(name.clone()),
        S::List { .. } => Some("List".into()),
        _ => None,
    }
}

// A value as it stands, through thunks already evaluated.
pub fn settled_value(v: &V) -> V {
    settled(v)
}
