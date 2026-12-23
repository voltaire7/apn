// The translation of a function to its tree of S and K (docs/lambda.md, "The
// translation"), which the tree runner (apn --sk) applies in place of the
// closure. A body is translated through the core: applications, the names a
// lambda binds, conditions, clauses and matches (by the pattern table), values
// defined in a block, and any part that mentions none of the bound names, a
// leaf the host evaluates in the function's scope. What is code where it is
// written (a list, a record, a function) is the host's quote, given the bound
// names it mentions. A body with another form around a bound name (a block with
// an action) has no tree here, and runs as a closure.

use crate::ast::*;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Clone)]
pub enum Tree {
    S,
    K,
    Name(Rc<str>),
    Leaf(E),
    App(Rc<Tree>, Rc<Tree>),
    // What the run decides of an expression's value (an undecided return's
    // monad) and the code it keeps of it, a function of the names given and
    // then the tree's value: Haskell's elaboration.
    Elaborate(E, Rc<[Rc<str>]>),
    // Code as it is written, a function of the names given.
    Quote(E, Rc<[Rc<str>]>),
    // What the tree takes from the run.
    Run(Rc<Given>),
}
impl Tree {
    // How many arguments the function a leaf is takes.
    pub fn arity(&self) -> usize {
        match self {
            Tree::S => 3,
            Tree::K => 2,
            Tree::Elaborate(_, names) => names.len() + 1,
            Tree::Quote(_, names) => names.len(),
            Tree::Run(given) => match &**given {
                Given::Fits(_, before) | Given::Binds(_, before, _) => before.len() + 1,
                Given::Tries { clauses, .. } => clauses[0].params.len() + clauses.len(),
                Given::Fix(n) => n + 1,
                Given::Condition(_) => 3,
            },
            Tree::Name(_) | Tree::Leaf(_) | Tree::App(..) => 0,
        }
    }
}

// The functions a tree takes from the run.
pub enum Given {
    // Whether a value fits a pattern, given the names bound before it that it
    // mentions and then the value.
    Fits(Pattern, Vec<Rc<str>>),
    // What a name the pattern binds is bound to, given the same.
    Binds(Pattern, Vec<Rc<str>>, Rc<str>),
    // The clauses tried in the run's order, given the arguments and then the
    // clauses, each a function of the clauses after it.
    Tries { clauses: Vec<Clause>, failure: String, shape: Shaped },
    // The fixed point of n values, each a function of all of them, given to a
    // function of all of them: a cycle the run ties.
    Fix(usize),
    // A condition and what follows from it, true and false: a pattern's test
    // or a guard, or a conditional as a program writes it (its own truthy).
    Condition(bool),
}
// What the clauses are where they were last tried (see Shape).
pub type Shaped = std::cell::RefCell<Option<(std::rc::Weak<crate::value::Scope>, Rc<crate::value::Shape>)>>;

// What a translation asks of the run.
pub trait Host {
    // Whether a run reads what is written (see Elaborate): with none, a
    // function in another is its tree.
    fn runs(&self) -> bool;
    // The names a pattern binds, given those bound before it that it mentions.
    fn binds(&mut self, p: &Pattern, before: &[Rc<str>]) -> Vec<Rc<str>>;
    // The match e writes in place (the prelude's ~ given written
    // alternatives): its value and its alternatives as clauses.
    fn written_match(&mut self, e: &E) -> Option<(E, Vec<Clause>)>;
    // Whether a name is bound where the function was written.
    fn visible(&self, name: &str) -> bool;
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

fn run(given: Given) -> Tree {
    Tree::Run(Rc::new(given))
}
fn tapp(f: Tree, a: Tree) -> Tree {
    Tree::App(Rc::new(f), Rc::new(a))
}

// A function's clauses as a tree (lambda.md, "Patterns"): one lambda over a
// fresh name per parameter, whose body gives the arguments and the clauses
// (see attempt) to the run's order of trying them. (A name written twice, or
// the function's own, is no name to bind but a value to equal: it has no tree.)
pub fn clauses_tree(name: &str, clauses: &[Clause], arity: usize, host: &mut dyn Host) -> Option<Tree> {
    clauses_code(clauses, arity, name, &format!("no clause of '{name}' matches the given arguments"), &HashSet::new(), host)
}

// The core form an expression's sugar expands to, if it has one.
fn core_of(e: &E) -> Option<E> {
    Some(match &**e {
        Expr::Unop { op, e: x } => app(var(if *op == UnOp::Not { "not" } else { "negate" }), x.clone()),
        Expr::Binop { op, l, r, reassociate: false } => app(app(var(op), l.clone()), r.clone()),
        Expr::Pipe { x, f } => app(app(var("$"), f.clone()), x.clone()),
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

// ⟦e⟧, the names in bound being those the lambdas around it bind.
fn translate(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    // ((e) is e.)
    if let Expr::Block { stmts, style: '(' } = &**e {
        if stmts.len() == 1 && !is_definition(&stmts[0]) {
            return translate(&stmts[0], bound, host);
        }
    }
    if !mentions(e, bound) {
        return Some(Tree::Leaf(e.clone()));
    }
    let mut core = e.clone();
    while let Some(x) = core_of(&core) {
        core = x;
    }
    let tree = match &*core {
        Expr::Var(n) => Tree::Name(n.clone()),
        // (A value given a type is ascribed, not applied: x : T.)
        Expr::App { f, a, ascribed: false, types: false, .. } => match host.written_match(&core) {
            Some((value, alternatives)) => {
                let f = clauses_code(&alternatives, 1, "", "non-exhaustive match: no alternative fits this value", bound, host)?;
                tapp(f, translate(&value, bound, host)?)
            }
            None => {
                let f = if Rc::ptr_eq(&core, e) { translate(f, bound, host)? } else { unwritten(f, bound, host)? };
                tapp(f, argument(a, bound, host)?)
            }
        },
        Expr::Ternary { cond, then, els } => {
            let choice = run(Given::Condition(true));
            [cond, then, els].into_iter().try_fold(choice, |t, x| Some(tapp(t, translate(x, bound, host)?)))?
        }
        // (e.x: the field of a name, given e.)
        Expr::RecordAccess { rec, field, argument: None, scoped: false } => {
            let record = fresh("$r");
            let read = rc(Expr::RecordAccess { rec: var(&record), field: field.clone(), argument: None, scoped: false });
            tapp(Tree::Quote(read, [record].into()), translate(rec, bound, host)?)
        }
        Expr::Block { .. } => return block_tree(&core, bound, host),
        Expr::List { types: false, .. } | Expr::Record { .. } | Expr::PatternLambda { .. } => return Some(quoted(e, bound)),
        Expr::Lambda { params, body } => {
            if !host.runs() {
                return lambda_tree(params, body, bound, host);
            }
            return Some(quoted(e, bound));
        }
        _ => return None,
    };
    Some(if host.runs() { tapp(given(e, bound, Tree::Elaborate), tree) } else { tree })
}

// The function sugar applies, x + y's (+) x: it has no code of its own.
fn unwritten(f: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    match &**f {
        Expr::App { f: g, a, .. } if mentions(f, bound) => Some(tapp(unwritten(g, bound, host)?, argument(a, bound, host)?)),
        _ => translate(f, bound, host),
    }
}
// An argument: a name is its value, read as the name it was written as.
fn argument(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    if matches!(&**e, Expr::Var(_)) && host.runs() {
        return Some(quoted(e, bound));
    }
    translate(e, bound, host)
}
// e as written, given the bound names it mentions.
fn quoted(e: &E, bound: &HashSet<Rc<str>>) -> Tree {
    if mentions(e, bound) { given(e, bound, Tree::Quote) } else { Tree::Leaf(e.clone()) }
}
fn given(e: &E, bound: &HashSet<Rc<str>>, f: impl Fn(E, Rc<[Rc<str>]>) -> Tree) -> Tree {
    let mut names: Vec<Rc<str>> = bound.iter().filter(|n| mentions(e, &HashSet::from([(*n).clone()]))).cloned().collect();
    names.sort();
    names.iter().fold(f(e.clone(), names.clone().into()), |t, n| tapp(t, Tree::Name(n.clone())))
}

fn lambda_tree(params: &[Rc<str>], body: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    let inner = bound.iter().chain(params).cloned().collect();
    let body = translate(body, &inner, host)?;
    Some(params.iter().rev().fold(body, |t, x| abstract_name(x, t)))
}

fn clauses_code(clauses: &[Clause], arity: usize, name: &str, failure: &str, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    for c in clauses {
        let names: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
        if names.iter().enumerate().any(|(n, x)| &**x == name || names[..n].contains(x)) {
            return None;
        }
    }
    // (One clause of names is the lambda itself: only a pattern is tested.)
    if let [Clause { params, body, guard: None }] = clauses {
        let names: Option<Vec<Rc<str>>> = params.iter().map(|p| if let Pattern::Var(n) = p { Some(n.clone()) } else { None }).collect();
        if let Some(names) = names {
            return lambda_tree(&names, body, bound, host);
        }
    }
    let values: Vec<Rc<str>> = (0..arity).map(|_| fresh("$v")).collect();
    let tries = run(Given::Tries { clauses: clauses.to_vec(), failure: failure.to_string(), shape: Default::default() });
    let given = values.iter().fold(tries, |t, v| tapp(t, Tree::Name(v.clone())));
    let tree = clauses.iter().try_fold(given, |t, c| Some(tapp(t, attempt(c, &values, bound, host)?)))?;
    Some(values.iter().rev().fold(tree, |t, v| abstract_name(v, t)))
}

// A clause given next, the clauses after it: each pattern on its value in
// turn, then its guard, then its body. A name is bound, _ takes anything, and
// any other pattern is the run's test of it, binding its names from the value
// (and the names bound before it that it mentions).
fn attempt(clause: &Clause, values: &[Rc<str>], bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    let next = fresh("$next");
    let mut bound = bound.clone();
    // Each step wraps what follows it.
    enum Step {
        Bind(Rc<str>, Rc<str>),
        Test { p: Pattern, names: Vec<Rc<str>>, before: Vec<Rc<str>>, value: Rc<str> },
    }
    let mut steps = vec![];
    for (p, value) in clause.params.iter().zip(values) {
        match p {
            Pattern::Var(n) => {
                bound.insert(n.clone());
                steps.push(Step::Bind(n.clone(), value.clone()));
            }
            Pattern::Wildcard => {}
            _ => {
                let own = pattern_names(p);
                let before: Vec<Rc<str>> = bound.iter().filter(|x| !own.contains(x) && pattern_mentions(p, &HashSet::from([(*x).clone()]))).cloned().collect();
                let names = host.binds(p, &before);
                bound.extend(names.iter().cloned());
                steps.push(Step::Test { p: p.clone(), names, before, value: value.clone() });
            }
        }
    }
    let body = translate(&clause.body, &bound, host)?;
    let body = match &clause.guard {
        Some(g) => {
            let g = translate(g, &bound, host)?;
            tested(g, body, &next)
        }
        None => body,
    };
    let tree = steps.into_iter().rev().fold(body, |within, step| match step {
        Step::Bind(n, value) => tapp(abstract_name(&n, within), Tree::Name(value)),
        Step::Test { p, names, before, value } => {
            let call = |f: Given| before.iter().chain([&value]).fold(run(f), |t, x| tapp(t, Tree::Name(x.clone())));
            let then = names.into_iter().rev().fold(within, |inner, x| {
                tapp(abstract_name(&x, inner), call(Given::Binds(p.clone(), before.clone(), x.clone())))
            });
            tested(call(Given::Fits(p.clone(), before.clone())), then, &next)
        }
    });
    Some(abstract_name(&next, tree))
}
// What follows where a test holds, else the clauses after it.
fn tested(test: Tree, then: Tree, next: &Rc<str>) -> Tree {
    [test, then, Tree::Name(next.clone())].into_iter().fold(run(Given::Condition(false)), tapp)
}

// A block of definitions and then its value as lambdas (lambda.md,
// "Bindings"): its names are bound for the whole block, so each definition and
// the value are lambdas over all of them, given one fixed point:
// { a = ea; b = eb; body } is fix (a, b -> ea) (a, b -> eb) (a, b -> body). A
// function defined there is code, as a lambda is. A block with anything else
// (an action, a pattern binding, a type), or that defines again a name bound
// outside it (a new version of it), has none here.
fn block_tree(e: &E, bound: &HashSet<Rc<str>>, host: &mut dyn Host) -> Option<Tree> {
    let Expr::Block { stmts, style } = &**e else { return None };
    let (body, defs) = stmts.split_last()?;
    if is_definition(body) || defs.is_empty() {
        return None;
    }
    // (A function's clauses join, wherever in the block they are written.)
    let mut names: Vec<Rc<str>> = vec![];
    let mut written: Vec<Vec<E>> = vec![];
    let mut valued = vec![];
    for d in defs {
        let Expr::StmDef { name, clauses, .. } = &**d else { return None };
        let value = matches!(clauses.as_slice(), [c] if c.params.is_empty() && c.guard.is_none());
        // (own = [1,2] and own 0 = 5 are a list and its update.)
        match names.iter().position(|n| n == name) {
            Some(i) if value || valued[i] => return None,
            Some(i) => written[i].push(d.clone()),
            None if bound.contains(name) || host.visible(name) => return None,
            None => {
                names.push(name.clone());
                written.push(vec![d.clone()]);
                valued.push(value);
            }
        }
    }
    let inner: HashSet<Rc<str>> = bound.iter().chain(&names).cloned().collect();
    let mut tree = run(Given::Fix(names.len()));
    for ((name, defs), valued) in names.iter().zip(written).zip(valued) {
        let value = match &*defs[0] {
            Expr::StmDef { clauses, .. } if valued => translate(&clauses[0].body, &inner, host)?,
            _ => {
                let others = inner.iter().filter(|n| *n != name).cloned().collect();
                let stmts = defs.iter().cloned().chain(std::iter::once(var(name))).collect();
                quoted(&rc(Expr::Block { stmts, style: *style }), &others)
            }
        };
        tree = tapp(tree, names.iter().rev().fold(value, |t, x| abstract_name(x, t)));
    }
    let body = translate(body, &inner, host)?;
    Some(tapp(tree, names.iter().rev().fold(body, |t, x| abstract_name(x, t))))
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
        Tree::Elaborate(..) => "elaborate".to_string(),
        Tree::Run(given) => match &**given {
            Given::Fits(p, _) => format!("(fits {})", crate::printer::pattern_source(p)),
            Given::Binds(p, _, n) => format!("({n} of {})", crate::printer::pattern_source(p)),
            Given::Tries { .. } => "tries".to_string(),
            Given::Fix(_) => "fix".to_string(),
            Given::Condition(_) => "if".to_string(),
        },
        Tree::Quote(e, _) => format!("{{{}}}", crate::printer::source(e)),
    };
    if argument && s.contains(' ') { format!("({s})") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    // A tree read without the run (lambda.md's table): no pattern is tested.
    struct Unhosted;
    impl Host for Unhosted {
        fn runs(&self) -> bool {
            false
        }
        fn binds(&mut self, _: &Pattern, _: &[Rc<str>]) -> Vec<Rc<str>> {
            panic!("a pattern's names are the run's")
        }
        fn written_match(&mut self, _: &E) -> Option<(E, Vec<Clause>)> {
            None
        }
        fn visible(&self, _: &str) -> bool {
            false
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
