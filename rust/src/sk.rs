// The translation of a function to its tree of S and K (docs/lambda.md, "The
// translation"), which the tree runner (apn --sk) applies in place of the
// closure. A body is translated through the core: applications, the names a
// lambda binds, lambdas, written lists, clauses and matches (by the pattern
// table), and any part that mentions none of those names, a leaf the host
// evaluates in the function's scope. A body with another form around a bound
// name (a block with an action) has no tree here, and runs as a closure.

use crate::ast::*;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Tree {
    S,
    K,
    Name(Rc<str>),
    Leaf(E),
    App(Rc<Tree>, Rc<Tree>),
    // What the run decides of an expression's value (an undecided return's
    // monad), as a function applied to the tree's: Haskell's elaboration.
    Elaborate(E),
}

// What the tree takes from the run, each a name in the leaves' scope (no
// program can write one).
pub trait Host {
    // Whether the run may decide something of e's value (see Elaborate).
    fn elaborates(&mut self, e: &E) -> bool;
    // The run's test of one pattern, given the values of the names bound
    // before it that it mentions and then the value: whether the value fits
    // it, the names it binds there, and the name of each one's value.
    fn test(&mut self, p: &Pattern, before: &[Rc<str>]) -> (Rc<str>, Vec<(Rc<str>, Rc<str>)>);
    // The match e writes in place (the prelude's ~ given written
    // alternatives): its value and its alternatives as clauses.
    fn written_match(&mut self, e: &E) -> Option<(E, Vec<Clause>)>;
    // The run's order of trying clauses, given the arguments and then the
    // clauses, each a function of the clauses after it.
    fn tries(&mut self, clauses: &[Clause], failure: &str) -> Rc<str>;
    // Whether a name is bound where the function was written.
    fn visible(&self, name: &str) -> bool;
    // The fixed point (fix f is f (fix f)), a cycle the host ties.
    fn fix(&mut self) -> Rc<str>;
    // What a form means, whatever a program calls :: or truthy, or makes get.
    fn own(&mut self, form: Own) -> Rc<str>;
}
#[derive(Clone)]
pub enum Own {
    Cons,
    // truthy c [True = a, False = b]
    Truthy,
    // intrinsics.record
    Record,
    // r -> r.name
    Field(Rc<str>),
}

thread_local! {
    static FRESH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
pub fn fresh(prefix: &str) -> Rc<str> {
    let n = FRESH.with(|f| {
        let n = f.get();
        f.set(n + 1);
        n
    });
    format!("{prefix}{n}").into()
}

fn tapp(f: Tree, a: Tree) -> Tree {
    Tree::App(Rc::new(f), Rc::new(a))
}

// A function's clauses as a tree (lambda.md, "Patterns").
pub fn clauses_tree(name: &str, clauses: &[Clause], arity: usize, host: &mut dyn Host) -> Option<Tree> {
    let code = clauses_code(name, clauses, arity, &format!("no clause of '{name}' matches the given arguments"), host)?;
    translate(&code, &HashSet::new(), host, true)
}

// The core form an expression's sugar expands to, if it has one.
fn core_of(e: &E, host: &mut dyn Host) -> Option<E> {
    Some(match &**e {
        Expr::Unop { op, e: x } => app(var(if *op == UnOp::Not { "not" } else { "negate" }), x.clone()),
        Expr::Binop { op, l, r, reassociate: false } => app(app(var(op), l.clone()), r.clone()),
        Expr::Pipe { x, f } => app(app(var("$"), f.clone()), x.clone()),
        Expr::Ternary { cond, then, els } => app(
            app(var(&host.own(Own::Truthy)), cond.clone()),
            rc(Expr::Record { v: vec![("True".into(), then.clone()), ("False".into(), els.clone())], items: None, declared: None }),
        ),
        Expr::Record { v, items: None, declared: None } if !v.iter().any(|(k, _)| &**k == "_") => {
            let pairs = v.iter().map(|(k, x)| list(vec![rc(Expr::Str(k.clone())), x.clone()])).collect();
            app(var(&host.own(Own::Record)), list(pairs))
        }
        Expr::RecordAccess { rec, field: name, argument: None, scoped: false } => app(var(&host.own(Own::Field(name.clone()))), rec.clone()),
        Expr::Range { lo, second, hi } => {
            let name = match (second.is_some(), hi.is_some()) {
                (false, false) => "enumFrom",
                (true, false) => "enumFromThen",
                (false, true) => "enumFromTo",
                (true, true) => "enumFromThenTo",
            };
            [Some(lo.clone()), second.clone(), hi.clone()].into_iter().flatten().fold(var(name), app)
        }
        _ => return None,
    })
}

// Whether e mentions one of names (as a name or an operator).
pub fn mentions(e: &E, names: &HashSet<Rc<str>>) -> bool {
    if names.is_empty() {
        return false;
    }
    match &**e {
        Expr::Var(n) => names.contains(n),
        Expr::Binop { op, l, r, .. } => names.contains(op) || mentions(l, names) || mentions(r, names),
        Expr::StmDef { clauses, .. } => clauses.iter().any(|c| clause_mentions(c, names)),
        Expr::PatternLambda { params, body, guard } => params.iter().any(|p| pattern_mentions(p, names)) || mentions(body, names) || guard.as_ref().is_some_and(|g| mentions(g, names)),
        Expr::PatDef { pattern, .. } if pattern_mentions(pattern, names) => true,
        _ => children(e).iter().any(|c| mentions(c, names)),
    }
}
fn clause_mentions(c: &Clause, names: &HashSet<Rc<str>>) -> bool {
    c.params.iter().any(|p| pattern_mentions(p, names)) || mentions(&c.body, names) || c.guard.as_ref().is_some_and(|g| mentions(g, names))
}
pub fn pattern_mentions(p: &Pattern, names: &HashSet<Rc<str>>) -> bool {
    match p {
        Pattern::Var(n) => names.contains(n),
        Pattern::As { left, right } => pattern_mentions(left, names) || pattern_mentions(right, names),
        Pattern::Schema { type_, value, .. } => mentions(type_, names) || pattern_mentions(value, names),
        Pattern::List(v) => v.iter().any(|q| pattern_mentions(q, names)),
        Pattern::Cons { head, tail, .. } => pattern_mentions(head, names) || pattern_mentions(tail, names),
        Pattern::TypeBind { name, value } => names.contains(name) || pattern_mentions(value, names),
        Pattern::Constr { tag, args, .. } => names.contains(tag) || args.iter().any(|q| pattern_mentions(q, names)),
        Pattern::RecPat(v) => v.iter().any(|(_, b)| names.contains(b)),
        Pattern::Guarded { value, guard } => pattern_mentions(value, names) || mentions(guard, names),
        _ => false,
    }
}

fn is_definition(e: &E) -> bool {
    matches!(&**e, Expr::StmDef { .. } | Expr::TypeDef(_) | Expr::PatDef { .. })
}

// ⟦e⟧, the names in bound being the enclosing lambdas' parameters. (The
// outermost function is translated even though it mentions no bound name.)
fn translate(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host, outermost: bool) -> Option<Tree> {
    let written = e.clone();
    let mut e = e.clone();
    loop {
        // ((e) is e.)
        if let Expr::Block { stmts, style: '(' } = &*e.clone() {
            if stmts.len() == 1 && !is_definition(&stmts[0]) {
                e = stmts[0].clone();
                continue;
            }
        }
        match core_of(&e, host) {
            Some(x) => e = x,
            None => break,
        }
    }
    if !outermost && !mentions(&e, bound) {
        return Some(Tree::Leaf(e));
    }
    let tree = core(&e, bound, host)?;
    Some(if host.elaborates(&written) { tapp(Tree::Elaborate(written), tree) } else { tree })
}
fn core(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    match &**e {
        Expr::Var(n) => Some(Tree::Name(n.clone())),
        Expr::App { f, a, ascribed, types, .. } => {
            // (A value given a type is ascribed, not applied: x : T.)
            if *ascribed || *types {
                return None;
            }
            if let Some((value, alternatives)) = host.written_match(e) {
                let f = clauses_code("", &alternatives, 1, "non-exhaustive match: no alternative fits this value", host)?;
                return translate(&app(f, value), bound, host, false);
            }
            let f = translate(f, bound, host, false)?;
            let a = translate(a, bound, host, false)?;
            Some(tapp(f, a))
        }
        // ([a, b] is a :: b :: [].)
        Expr::List { v, types: false } if !v.is_empty() && !v.iter().any(is_definition) => {
            let cons = var(&host.own(Own::Cons));
            let expansion = v.iter().rev().fold(list(vec![]), |tail, x| app(app(cons.clone(), x.clone()), tail));
            translate(&expansion, bound, host, false)
        }
        Expr::Lambda { params, body } => {
            let mut inner = bound.clone();
            inner.extend(params.iter().cloned());
            let body = translate(body, &inner, host, false)?;
            Some(params.iter().rev().fold(body, |t, x| abstract_name(x, t)))
        }
        Expr::PatternLambda { params, body, guard } => {
            let clause = Clause { params: params.clone(), body: body.clone(), guard: guard.clone() };
            let code = clauses_code("", &[clause], params.len(), "no clause of '<lambda>' matches the given arguments", host)?;
            translate(&code, bound, host, false)
        }
        Expr::Block { .. } => {
            let code = block_code(e, bound, host)?;
            translate(&code, bound, host, false)
        }
        _ => None,
    }
}

fn lambda(params: Vec<Rc<str>>, body: E) -> E {
    rc(Expr::Lambda { params, body })
}

// Clauses as one lambda over a fresh name per parameter, whose body gives the
// arguments and the clauses (see attempt) to the run's order of trying them.
// (A name written twice, or the function's own, is no name to bind but a
// value to equal: it has no tree here.)
fn clauses_code(name: &str, clauses: &[Clause], arity: usize, failure: &str, host: &mut dyn Host) -> Option<E> {
    for c in clauses {
        let names: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
        if names.iter().enumerate().any(|(n, x)| &**x == name || names[..n].contains(x)) {
            return None;
        }
    }
    // (One clause of names is the lambda itself: only a pattern is tested.)
    if let [only] = clauses {
        if only.guard.is_none() && only.params.iter().all(|p| matches!(p, Pattern::Var(_))) {
            let names = only.params.iter().map(|p| match p {
                Pattern::Var(n) => n.clone(),
                _ => unreachable!(),
            });
            return Some(lambda(names.collect(), only.body.clone()));
        }
    }
    let values: Vec<Rc<str>> = (0..arity).map(|_| fresh("$v")).collect();
    let attempts = list(clauses.iter().map(|c| attempt(c, &values, host)).collect());
    let tries = values.iter().map(|v| var(v)).chain(std::iter::once(attempts)).fold(var(&host.tries(clauses, failure)), app);
    Some(lambda(values, tries))
}

// A clause given next, the clauses after it: each pattern on its value in
// turn, then its guard, then its body. A name is bound, _ takes anything, and
// any other pattern is the run's test of it, binding its names from the value
// (and the names before it that it mentions).
fn attempt(clause: &Clause, values: &[Rc<str>], host: &mut dyn Host) -> E {
    let next = fresh("$next");
    let body = match &clause.guard {
        Some(g) => rc(Expr::Ternary { cond: g.clone(), then: clause.body.clone(), els: var(&next) }),
        None => clause.body.clone(),
    };
    let mut bound: Vec<Rc<str>> = vec![];
    // Each step wraps what follows it.
    enum Step {
        Bind(Rc<str>, Rc<str>),
        Test { fits: Rc<str>, names: Vec<(Rc<str>, Rc<str>)>, given: Vec<Rc<str>> },
    }
    let mut steps = vec![];
    for (p, value) in clause.params.iter().zip(values) {
        match p {
            Pattern::Var(n) => {
                bound.push(n.clone());
                steps.push(Step::Bind(n.clone(), value.clone()));
            }
            Pattern::Wildcard => {}
            _ => {
                let before: Vec<Rc<str>> = bound.iter().filter(|x| pattern_mentions(p, &HashSet::from([(*x).clone()]))).cloned().collect();
                let (fits, names) = host.test(p, &before);
                bound.extend(names.iter().map(|(n, _)| n.clone()));
                let mut given = before.clone();
                given.push(value.clone());
                steps.push(Step::Test { fits, names, given });
            }
        }
    }
    let inner = steps.into_iter().rev().fold(body, |within, step| match step {
        Step::Bind(n, value) => app(lambda(vec![n], within), var(&value)),
        Step::Test { fits, names, given } => {
            let call = |f: &Rc<str>| given.iter().fold(var(f), |g, x| app(g, var(x)));
            let then = names.iter().rev().fold(within, |inner, (x, binds)| app(lambda(vec![x.clone()], inner), call(binds)));
            rc(Expr::Ternary { cond: call(&fits), then, els: var(&next) })
        }
    });
    lambda(vec![next], inner)
}

// A block of definitions and then its value as lambdas (lambda.md,
// "Bindings"): its names are bound for the whole block, so each definition and
// the value are lambdas over all of them, given the parts of one fixed point:
// { f = ef; g = eg; body } is
// (t -> (f, g -> body) (t 0) (t 1)) (fix (r -> [(f, g -> ef) (r 0) (r 1), ...])).
// A block with anything else (an action, a pattern binding, a type), or that
// defines again a name bound outside it (a new version of it), has none here.
fn block_code(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<E> {
    let Expr::Block { stmts, .. } = &**e else { return None };
    let (body, defs) = stmts.split_last()?;
    if is_definition(body) || defs.is_empty() || !defs.iter().all(|d| matches!(&**d, Expr::StmDef { .. })) {
        return None;
    }
    // (A function's clauses join, wherever in the block they are written.)
    let mut names: Vec<Rc<str>> = vec![];
    let mut clauses: Vec<Vec<Clause>> = vec![];
    for d in defs {
        let Expr::StmDef { name, clauses: cs, .. } = &**d else { unreachable!() };
        match names.iter().position(|n| n == name) {
            Some(i) => clauses[i].extend(cs.iter().cloned()),
            None => {
                names.push(name.clone());
                clauses.push(cs.clone());
            }
        }
    }
    if names.iter().any(|n| bound.contains(n) || host.visible(n)) {
        return None;
    }
    let mut values = vec![];
    for (name, cs) in names.iter().zip(&clauses) {
        let (first, rest) = cs.split_first()?;
        values.push(if !first.params.is_empty() {
            if !rest.iter().all(|c| c.params.len() == first.params.len()) {
                return None;
            }
            clauses_code(name, cs, first.params.len(), &format!("no clause of '{name}' matches the given arguments"), host)?
        } else {
            if !rest.is_empty() || first.guard.is_some() {
                return None;
            }
            first.body.clone()
        });
    }
    let (t, r) = (fresh("$t"), fresh("$r"));
    let given = |f: E, record: &Rc<str>| (0..names.len()).fold(f, |g, n| app(g, app(var(record), rc(Expr::Int(crate::bigint::BigInt::from_i64(n as i64))))));
    let parts = list(values.into_iter().map(|v| given(lambda(names.clone(), v), &r)).collect());
    let fixed = app(var(&host.fix()), lambda(vec![r.clone()], parts));
    Some(app(lambda(vec![t.clone()], given(lambda(names.clone(), body.clone()), &t)), fixed))
}

// [x] t: x taken out of t by the three rules, tried in order.
fn abstract_name(x: &Rc<str>, t: Tree) -> Tree {
    if matches!(&t, Tree::Name(n) if n == x) {
        return tapp(tapp(Tree::S, Tree::K), Tree::K);
    }
    if !has(&t, x) {
        return tapp(Tree::K, t);
    }
    match t {
        Tree::App(f, a) => tapp(tapp(Tree::S, abstract_name(x, (*f).clone())), abstract_name(x, (*a).clone())),
        t => t,
    }
}
fn has(t: &Tree, x: &str) -> bool {
    match t {
        Tree::Name(n) => &**n == x,
        Tree::App(f, a) => has(f, x) || has(a, x),
        _ => false,
    }
}

// The tree written out (S, K, names, leaves as source), for tracing.
pub fn tree_text(t: &Tree, argument: bool) -> String {
    let s = match t {
        Tree::S => "S".to_string(),
        Tree::K => "K".to_string(),
        Tree::Name(n) => n.to_string(),
        Tree::Leaf(e) => crate::printer::source(e),
        Tree::App(f, a) => format!("{} {}", tree_text(f, false), tree_text(a, true)),
        Tree::Elaborate(_) => "elaborate".to_string(),
    };
    if argument && s.contains(' ') { format!("({s})") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    // A tree read without the run (lambda.md's table): no pattern is tested.
    struct Unhosted;
    impl Host for Unhosted {
        fn elaborates(&mut self, _: &E) -> bool {
            false
        }
        fn test(&mut self, _: &Pattern, _: &[Rc<str>]) -> (Rc<str>, Vec<(Rc<str>, Rc<str>)>) {
            panic!("a pattern's test is the run's")
        }
        fn written_match(&mut self, _: &E) -> Option<(E, Vec<Clause>)> {
            None
        }
        fn tries(&mut self, _: &[Clause], _: &str) -> Rc<str> {
            panic!("a clause's order is the run's")
        }
        fn visible(&self, _: &str) -> bool {
            false
        }
        fn fix(&mut self) -> Rc<str> {
            "fix".into()
        }
        fn own(&mut self, _: Own) -> Rc<str> {
            panic!("a form's meaning is the run's")
        }
    }
    // Each row of lambda.md's table of translations: every form written gives the tree.
    #[test]
    fn trees_of_the_table() {
        let doc = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/lambda.md")).unwrap();
        let table = &doc[doc.find("| Written | Tree |").unwrap()..];
        let table = table.split("\n\n").next().unwrap();
        let mut failures = vec![];
        for row in table.lines().skip(2) {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            let (written, tree) = (cells[1], cells[2].trim_matches('`'));
            for form in written.split('`').skip(1).step_by(2) {
                let program = crate::parser::parse(form).unwrap();
                let TopLevel::Expr(e) = &program.statements[0] else { panic!("{form} is no expression") };
                let Expr::Lambda { params, body } = &**e else { panic!("{form} is no lambda") };
                let clause = Clause { params: params.iter().map(|n| Pattern::Var(n.clone())).collect(), body: body.clone(), guard: None };
                let got = clauses_tree("", &[clause], params.len(), &mut Unhosted).map(|t| tree_text(&t, false)).unwrap_or_default();
                if got != tree {
                    failures.push(format!("{form}: got {got}, not {tree}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
