// A parsed program as canonical JSON (keys sorted, false and absent fields
// left out, numbers as text): `apn --ast FILE` prints it, to compare the
// parser with the TypeScript one's (`tests/corpus/ast.ts` prints that one's).
use crate::ast::*;
use crate::json::quote;
use crate::numbers::{js_number, number_text};
use crate::parser::Program;

struct Obj(Vec<(String, String)>);
impl Obj {
    fn new(tag_key: &str, tag: &str) -> Obj {
        Obj(vec![(tag_key.into(), quote(tag))])
    }
    fn f(mut self, k: &str, v: String) -> Obj {
        self.0.push((k.into(), v));
        self
    }
    fn opt(self, k: &str, v: Option<String>) -> Obj {
        match v {
            Some(v) => self.f(k, v),
            None => self,
        }
    }
    fn flag(self, k: &str, v: bool) -> Obj {
        if v { self.f(k, "true".into()) } else { self }
    }
    fn done(mut self) -> String {
        self.0.sort_by(|a, b| a.0.cmp(&b.0));
        format!("{{{}}}", self.0.iter().map(|(k, v)| format!("{}:{}", quote(k), v)).collect::<Vec<_>>().join(","))
    }
}
fn arr(v: Vec<String>) -> String {
    format!("[{}]", v.join(","))
}
fn s(v: &str) -> String {
    quote(v)
}

thread_local! {
    // Whether a group of one expression prints as the expression (see plain_program).
    static PLAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Whether an expression carries where it was written ($start and $end).
    static PLACED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
// A program's tree with each expression's place, as the linter reads it.
pub fn placed_program(p: &Program) -> String {
    PLACED.with(|f| f.set(true));
    let out = program(p);
    PLACED.with(|f| f.set(false));
    out
}
// A program's tree with each group of one expression, (e), read as e: two
// spellings that differ only in such parentheses print the same.
pub fn plain_program(p: &Program) -> String {
    PLAIN.with(|f| f.set(true));
    let out = program(p);
    PLAIN.with(|f| f.set(false));
    out
}

pub fn expr(e: &Expr) -> String {
    let shown = unplaced(e);
    if !PLACED.with(|f| f.get()) {
        return shown;
    }
    // (Only an expression's own place: a group's is its own parentheses'.)
    let own = if let Expr::Block { stmts, .. } = e { if stmts.len() == 1 { None } else { crate::ast::own_location(e) } } else { crate::ast::own_location(e) };
    match own {
        Some((start, end)) if shown.ends_with('}') => format!("{},\"$start\":{start},\"$end\":{end}}}", &shown[..shown.len() - 1]),
        _ => shown,
    }
}
fn unplaced(e: &Expr) -> String {
    if let Expr::Block { stmts, style: '(' } = e {
        if stmts.len() == 1 && PLAIN.with(|f| f.get()) && !matches!(&*stmts[0], Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::TypeDef(_)) {
            return expr(&stmts[0]);
        }
    }
    match e {
        Expr::Range { lo, second, hi } => Obj::new("t", "range").f("lo", expr(lo)).opt("second", second.as_ref().map(|x| expr(x))).opt("hi", hi.as_ref().map(|x| expr(x))).done(),
        Expr::Numeric(n) => Obj::new("t", "numeric").f("v", s(&number_text(n, false))).done(),
        Expr::Int(v) => Obj::new("t", "int").f("v", s(&v.to_string())).done(),
        Expr::Float(v) => Obj::new("t", "float").f("v", s(&js_number(*v))).done(),
        Expr::Bool(v) => Obj::new("t", "bool").f("v", v.to_string()).done(),
        Expr::Str(v) => Obj::new("t", "string").f("v", s(v)).done(),
        Expr::Char(c) => Obj::new("t", "char").f("v", s(&c.to_string())).done(),
        Expr::Placeholder => Obj::new("t", "placeholder").done(),
        Expr::Var(n) => Obj::new("t", "var").f("name", s(n)).done(),
        Expr::Binop { op, l, r, reassociate } => Obj::new("t", "binop").f("op", s(op)).f("l", expr(l)).f("r", expr(r)).flag("reassociate", *reassociate).done(),
        Expr::Unop { op, e } => Obj::new("t", "unop").f("op", s(if *op == UnOp::Neg { "neg" } else { "not" })).f("e", expr(e)).done(),
        Expr::App { f, a, ascribed, types, field } => Obj::new("t", "app").f("f", expr(f)).f("a", expr(a)).flag("ascribed", *ascribed).flag("types", *types).flag("field", *field).done(),
        Expr::PatternLambda { params, body, guard } => Obj::new("t", "patternLambda").f("params", arr(params.iter().map(pattern).collect())).f("body", expr(body)).opt("guard", guard.as_ref().map(|g| expr(g))).done(),
        Expr::Lambda { params, body } => Obj::new("t", "lambda").f("params", arr(params.iter().map(|p| s(p)).collect())).f("body", expr(body)).done(),
        Expr::Ternary { cond, then, els } => Obj::new("t", "ternary").f("cond", expr(cond)).f("then", expr(then)).f("els", expr(els)).done(),
        Expr::List { v, types } => Obj::new("t", "list").f("v", arr(v.iter().map(|x| expr(x)).collect())).flag("types", *types).done(),
        Expr::Record { v, items, declared } => Obj::new("t", "record")
            .f("v", arr(v.iter().map(|(k, x)| arr(vec![s(k), expr(x)])).collect()))
            .opt("items", items.as_ref().map(|i| arr(i.iter().map(|x| expr(x)).collect())))
            .opt("declared", declared.as_ref().map(|d| arr(d.iter().map(|x| s(x)).collect())))
            .done(),
        // (A scoped access's field is its argument's spelling, which a plain
        // tree leaves out.)
        Expr::RecordAccess { rec, field, argument, scoped } => Obj::new("t", "recordAccess").f("rec", expr(rec)).f("field", if *scoped && PLAIN.with(|f| f.get()) { s("") } else { s(field) }).opt("argument", argument.as_ref().map(|x| expr(x))).flag("scoped", *scoped).done(),
        Expr::Pluck { rec, entries, values, quoted } => Obj::new("t", "pluck")
            .f("rec", expr(rec))
            .f("entries", arr(entries.iter().map(|x| match x {
                Entry::Key(k) => s(k),
                Entry::Renamed(a, b) => arr(vec![s(a), s(b)]),
            }).collect()))
            .opt("values", values.as_ref().map(|x| expr(x)))
            .flag("quoted", *quoted)
            .done(),
        Expr::SetItem { rec, index, value } => Obj::new("t", "setItem").f("rec", expr(rec)).f("index", expr(index)).f("value", expr(value)).done(),
        Expr::SetFields { rec, entries, value, path, aliases } => Obj::new("t", "setFields")
            .f("rec", expr(rec))
            .f("entries", arr(entries.iter().map(|x| s(x)).collect()))
            .f("value", expr(value))
            .opt("path", path.as_ref().map(|p| arr(p.iter().map(|x| s(x)).collect())))
            .opt("aliases", aliases.as_ref().map(|p| arr(p.iter().map(|x| s(x)).collect())))
            .done(),
        Expr::Pipe { x, f } => Obj::new("t", "pipe").f("x", expr(x)).f("f", expr(f)).done(),
        Expr::Block { stmts, style } => Obj::new("t", "block").f("stmts", arr(stmts.iter().map(|x| expr(x)).collect())).f("style", s(&style.to_string())).done(),
        Expr::StmDef { name, clauses, .. } => Obj::new("t", "stmDef").f("name", s(name)).f("clauses", arr(clauses.iter().map(clause).collect())).done(),
        Expr::TypeDef(d) => Obj::new("t", "typeDef").f("def", data(d)).done(),
        Expr::PatDef { pattern: p, value, eager, update: u } => Obj::new("t", "patDef").f("pattern", pattern(p)).f("value", expr(value)).flag("eager", *eager).opt("update", u.as_ref().map(update)).done(),
    }
}
fn update(u: &Update) -> String {
    let mut o = Obj(vec![("name".into(), s(&u.name)), ("value".into(), expr(&u.value))]);
    if let Some(e) = &u.error {
        o = o.f("error", s(e));
    }
    o.done()
}
fn clause(c: &Clause) -> String {
    Obj(vec![("params".into(), arr(c.params.iter().map(pattern).collect())), ("body".into(), expr(&c.body))]).opt("guard", c.guard.as_ref().map(|g| expr(g))).done()
}
pub fn pattern(p: &Pattern) -> String {
    match p {
        Pattern::As { left, right } => Obj::new("p", "as").f("left", pattern(left)).f("right", pattern(right)).done(),
        Pattern::Schema { type_, value, .. } => Obj::new("p", "schema").f("type", expr(type_)).f("value", pattern(value)).done(),
        Pattern::Wildcard => Obj::new("p", "wildcard").done(),
        Pattern::Var(n) => Obj::new("p", "var").f("name", s(n)).done(),
        Pattern::Int(v) => Obj::new("p", "int").f("v", s(&v.to_string())).done(),
        Pattern::Bool(v) => Obj::new("p", "bool").f("v", v.to_string()).done(),
        Pattern::Str(v) => Obj::new("p", "string").f("v", s(v)).done(),
        Pattern::Char(c) => Obj::new("p", "char").f("v", s(&c.to_string())).done(),
        Pattern::Float(v) => Obj::new("p", "float").f("v", s(&js_number(*v))).done(),
        Pattern::List(v) => Obj::new("p", "list").f("v", arr(v.iter().map(pattern).collect())).done(),
        Pattern::Cons { head, tail, op } => Obj::new("p", "cons").f("head", pattern(head)).f("tail", pattern(tail)).opt("op", op.as_ref().map(|o| s(o))).done(),
        Pattern::TypeBind { name, value } => Obj::new("p", "typeBind").f("name", s(name)).f("value", pattern(value)).done(),
        Pattern::Constr { tag, args, typed, head } => Obj::new("p", "constr").f("tag", s(tag)).f("args", arr(args.iter().map(pattern).collect())).flag("typed", *typed).flag("head", *head).done(),
        Pattern::RecPat(v) => Obj::new("p", "recPat").f("v", arr(v.iter().map(|(a, b)| arr(vec![s(a), s(b)])).collect())).done(),
        Pattern::Guarded { value, guard } => Obj::new("p", "guarded").f("value", pattern(value)).f("guard", expr(guard)).done(),
        Pattern::Range { lo, hi } => Obj::new("p", "range").f("lo", s(&lo.to_string())).f("hi", s(&hi.to_string())).done(),
    }
}
fn data(d: &DataDef) -> String {
    let mut o = Obj(vec![("name".into(), s(&d.name))]);
    if !d.parameters.is_empty() {
        o = o.f("parameters", arr(d.parameters.iter().map(|p| s(p)).collect()));
    }
    o.f("variants", arr(d.variants.iter().map(|v| {
        let mut o = Obj(vec![("tag".into(), s(&v.tag)), ("arity".into(), s(&v.arity.to_string()))]);
        if !v.fields.is_empty() {
            o = o.f("fields", arr(v.fields.iter().map(|x| expr(x)).collect()));
        }
        o.opt("result", v.result.as_ref().map(|x| expr(x)))
            .opt("logic", v.logic.as_ref().map(|l| Obj(vec![
                ("clauses".into(), arr(l.clauses.iter().map(clause).collect())),
                ("owner".into(), Obj::new("t", "var").f("name", s(&l.owner)).done()),
            ]).done()))
            .done()
    }).collect())).flag("extends", d.extends).done()
}
pub fn program(p: &Program) -> String {
    arr(p.statements.iter().map(|t| match t {
        TopLevel::Def { name, clauses } => Obj::new("t", "def").f("name", s(name)).f("clauses", arr(clauses.iter().map(clause).collect())).done(),
        TopLevel::Expr(e) => Obj::new("t", "expr").f("value", expr(e)).done(),
        TopLevel::Type(d) => Obj::new("t", "type").f("def", data(d)).done(),
        TopLevel::PatDef { pattern: p, value, eager, update: u } => Obj::new("t", "patDef").f("pattern", pattern(p)).f("value", expr(value)).flag("eager", *eager).opt("update", u.as_ref().map(update)).done(),
    }).collect())
}
