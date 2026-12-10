// Source text for an expression, with parentheses only where the parser
// needs them, as `exprToSource` in src/parser.ts writes it (debug, written,
// a function shown as code).
use crate::ast::*;
use crate::numbers::{number_text, Numeric};
use crate::parser::{is_operator_name, prelude_fixities, Assoc, Fixity, DEFAULT_FIXITY};
use crate::show::{char_literal, items_text, key_source, string_literal};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Operand,
    Item,
    Guard,
    Argument,
    Head,
    Selected,
}

#[derive(Clone, Copy)]
struct Place {
    kind: Kind,
    min: i32,
    follows: i32,
}
const END: Place = Place { kind: Kind::Operand, min: 0, follows: -1 };
fn place(kind: Kind, min: i32, follows: i32) -> Place {
    Place { kind, min, follows }
}
const INF: i32 = i32::MAX;
const NEG_INF: i32 = i32::MIN;

fn fixity_of(op: &str) -> Fixity {
    prelude_fixities().get(op).copied().unwrap_or(DEFAULT_FIXITY)
}
fn binding(op: &str) -> i32 {
    let f = fixity_of(op);
    if f.assoc == Assoc::Right { f.prec as i32 } else { f.prec as i32 + 1 }
}
fn is_lambda(e: &Expr) -> bool {
    matches!(e, Expr::Lambda { .. } | Expr::PatternLambda { .. })
}
fn number_operator(e: &Expr) -> Option<&'static str> {
    let Expr::Numeric(n) = e else { return None };
    let text = number_text(n, false);
    if text.contains('/') {
        Some("/")
    } else if text.chars().skip(1).any(|c| c == '+' || c == '-') {
        Some("+")
    } else {
        None
    }
}
fn primary(e: &Expr) -> bool {
    matches!(e, Expr::App { ascribed: true, .. })
        || (!matches!(e, Expr::Binop { .. } | Expr::Pipe { .. } | Expr::Unop { .. } | Expr::App { .. } | Expr::Ternary { .. } | Expr::Lambda { .. } | Expr::PatternLambda { .. })
            && number_operator(e).is_none())
}
fn postfix_head(e: &Expr) -> bool {
    primary(e) && !matches!(e, Expr::Int(_) | Expr::Float(_) | Expr::Numeric(_)) && !matches!(e, Expr::RecordAccess { field, .. } if field.starts_with(|c: char| c.is_ascii_digit()))
}
fn level(e: &Expr) -> i32 {
    if let Expr::Binop { op, .. } = e {
        return fixity_of(op).prec as i32;
    }
    if let Some(op) = number_operator(e) {
        return fixity_of(op).prec as i32;
    }
    match e {
        Expr::Pipe { .. } => fixity_of("$").prec as i32,
        Expr::Ternary { .. } => 1,
        _ => INF,
    }
}
fn is_group(e: &Expr) -> bool {
    matches!(e, Expr::Block { stmts, style: '(' } if stmts.len() == 1 && !matches!(&*stmts[0], Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::SetItem { .. } | Expr::SetFields { .. }))
}
fn ungrouped(e: &E) -> E {
    match &**e {
        Expr::Block { stmts, .. } if is_group(e) => ungrouped(&stmts[0]),
        _ => e.clone(),
    }
}
// An operator section as written ((+ 1), (2 +)).
fn section_source(params: &[std::rc::Rc<str>], body: &Expr, operand: &dyn Fn(&E) -> String) -> Option<String> {
    let (op, l, r) = match body {
        Expr::Binop { op, l, r, .. } => (op.to_string(), l, r),
        Expr::Pipe { f, x } => ("$".to_string(), f, x),
        _ => return None,
    };
    let is = |e: &Expr, name: &str| matches!(e, Expr::Var(n) if &**n == name);
    if params.len() == 1 && &*params[0] == "$S" && is(l, "$S") {
        return Some(format!("({} {})", op, operand(r)));
    }
    if params.len() == 1 && &*params[0] == "$S" && is(r, "$S") {
        return Some(format!("({} {})", operand(l), op));
    }
    None
}
fn written(e: &E) -> i32 {
    let e = ungrouped(e);
    match &*e {
        Expr::Lambda { params, body } => if section_source(params, body, &|_| String::new()).is_some() { INF } else { NEG_INF },
        Expr::PatternLambda { .. } => NEG_INF,
        Expr::Ternary { els, .. } => 1.min(written(els)),
        Expr::Unop { e, .. } => 8.min(written(e)),
        Expr::Binop { op, r, .. } => binding(op).min(written(r)),
        Expr::Pipe { x, .. } => binding("$").min(written(x)),
        _ => INF,
    }
}
fn fits(at: Place, e: &E) -> bool {
    let section = matches!(&**e, Expr::Lambda { params, body } if section_source(params, body, &|_| String::new()).is_some());
    match at.kind {
        Kind::Argument => return primary(e) || section || matches!(&**e, Expr::Unop { op: UnOp::Neg, .. }),
        Kind::Head => return primary(e) || section || matches!(&**e, Expr::App { .. }),
        Kind::Selected => return postfix_head(e) || section,
        _ => {}
    }
    let top = match &**e {
        Expr::Binop { op, .. } => Some(op.to_string()),
        Expr::Pipe { .. } => Some("$".to_string()),
        _ => None,
    };
    let params = match &**e {
        Expr::Lambda { params, .. } => params.len(),
        Expr::PatternLambda { params, .. } => params.len(),
        _ => 0,
    };
    level(e) >= at.min
        && (at.follows < 0 || at.follows < written(e))
        && !(is_lambda(e) && !section && (at.kind == Kind::Guard || (at.kind == Kind::Item && params > 1)))
        && !top.is_some_and(|t| fixity_of(&t).assoc == Assoc::None && fixity_of(&t).prec as i32 == at.follows)
}

pub fn source(e: &E) -> String {
    expr_source(e, END)
}
pub fn argument_source(e: &E) -> String {
    expr_source(e, place(Kind::Argument, 0, -1))
}
pub fn guard_source(e: &E) -> String {
    expr_source(e, place(Kind::Guard, 0, -1))
}
// An operator's lambda as source writes it: (+ 1), (1 +).
pub fn section(params: &[std::rc::Rc<str>], body: &E) -> Option<String> {
    section_source(params, body, &|x| of(x, place(Kind::Operand, 8, -1)))
}
pub fn item_source(e: &E) -> String {
    expr_source(e, place(Kind::Item, 0, -1))
}
fn expr_source(e: &E, at: Place) -> String {
    let e = ungrouped(e);
    if fits(at, &e) { bare(&e, at) } else { format!("({})", bare(&e, END)) }
}
fn of(e: &E, at: Place) -> String {
    expr_source(e, at)
}
fn bare(e: &E, at: Place) -> String {
    match &**e {
        Expr::Range { lo, second, hi } => {
            let end = format!("..{}", hi.as_ref().map(|h| of(h, place(Kind::Operand, 6, -1))).unwrap_or_default());
            let items = match second {
                None => vec![of(lo, place(Kind::Operand, 6, -1)) + &end],
                Some(s) => vec![of(lo, place(Kind::Operand, 6, -1)), of(s, place(Kind::Operand, 6, -1)) + &end],
            };
            format!("[{}]", items_text(&items))
        }
        Expr::Numeric(n) => number_text(n, false),
        Expr::Int(v) => v.to_string(),
        Expr::Float(v) => number_text(&Numeric::Float(*v), false),
        Expr::Bool(b) => if *b { "True".into() } else { "False".into() },
        Expr::Str(s) => string_literal(s),
        Expr::Char(c) => char_literal(*c),
        Expr::Placeholder => "_".into(),
        Expr::Var(n) => if is_operator_name(n) { format!("({})", n) } else { n.to_string() },
        Expr::Binop { op, l, r, .. } => {
            let f = fixity_of(op);
            let right_min = if f.assoc == Assoc::Right { f.prec as i32 } else { f.prec as i32 + 1 };
            format!("{} {} {}", of(l, place(Kind::Operand, 0, f.prec as i32)), op, of(r, place(Kind::Operand, right_min, at.follows)))
        }
        Expr::Pipe { f, x } => {
            let p = fixity_of("$").prec as i32;
            format!("{} $ {}", of(f, place(Kind::Operand, 0, p)), of(x, place(Kind::Operand, p, at.follows)))
        }
        Expr::Unop { op, e: x } => {
            let operand = ungrouped(x);
            let p = if at.kind == Kind::Argument { place(Kind::Argument, 0, -1) } else { place(Kind::Operand, 8, at.follows) };
            let text = if matches!(&*operand, Expr::Unop { .. }) { format!("({})", source(&operand)) } else { of(&operand, p) };
            format!("{}{}", if *op == UnOp::Neg { "-" } else { "!" }, text)
        }
        Expr::App { f, a, ascribed: true, .. } => {
            let t = match &**f {
                Expr::PatternLambda { params, .. } => match &params[0] {
                    Pattern::Schema { type_, .. } => type_.clone(),
                    _ => f.clone(),
                },
                _ => f.clone(),
            };
            format!("({} : {})", source(a), source(&t))
        }
        Expr::App { .. } => {
            let mut args = vec![];
            let mut head = e.clone();
            while let Expr::App { f, a, .. } = &*head.clone() {
                args.insert(0, a.clone());
                head = ungrouped(f);
            }
            let mut parts = vec![of(&head, place(Kind::Head, 0, -1))];
            parts.extend(args.iter().map(|a| of(a, place(Kind::Argument, 0, -1))));
            parts.join(" ")
        }
        Expr::PatternLambda { params, body, guard } => format!(
            "{}{} -> {}",
            params.iter().map(whole_pattern_source).collect::<Vec<_>>().join(", "),
            guard.as_ref().map(|g| format!(" | {}", of(g, place(Kind::Guard, 0, -1)))).unwrap_or_default(),
            source(body)
        ),
        Expr::Lambda { params, body } => section_source(params, body, &|x| of(x, place(Kind::Operand, 8, -1)))
            .unwrap_or_else(|| format!("{} -> {}", params.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", "), source(body))),
        Expr::List { v, .. } => format!("[{}]", items_text(&v.iter().map(|x| of(x, place(Kind::Item, 0, -1))).collect::<Vec<_>>())),
        Expr::Record { v, declared, .. } => {
            let declared = declared.clone().unwrap_or_default();
            let fields: Vec<String> = v.iter().map(|(k, x)| {
                if &**k == "_" {
                    return format!("[..] = {}", source(x));
                }
                if let Expr::Block { stmts, .. } = &**x {
                    if stmts.len() == 2 && matches!(&*stmts[0], Expr::StmDef { name, .. } if name == k) {
                        return source(&stmts[0]);
                    }
                }
                if !declared.contains(k) {
                    return format!("{} = {}", key_source(k), source(x));
                }
                match &**x {
                    Expr::App { f, a, ascribed: true, .. } => format!("{} : {} = {}", key_source(k), source(f), source(a)),
                    _ => format!("{} : {}", key_source(k), source(x)),
                }
            }).collect();
            format!("[{}]", fields.join(", "))
        }
        Expr::Ternary { cond, then, els } => {
            let branch = |x: &E, p: Place| {
                let u = ungrouped(x);
                if matches!(&*u, Expr::Ternary { .. }) { format!("({})", source(&u)) } else { of(x, p) }
            };
            format!("{} ? {} : {}", branch(cond, place(Kind::Operand, 0, 1)), branch(then, place(Kind::Operand, 1, -1)), branch(els, place(Kind::Operand, 1, at.follows)))
        }
        Expr::RecordAccess { rec, field, argument, scoped } => {
            let key = match argument.as_ref().filter(|_| *scoped) {
                None => key_source(field),
                Some(a) => if is_group(a) { format!("({})", source(a)) } else { source(a) },
            };
            format!("{}.{}", of(rec, place(Kind::Selected, 0, -1)), key)
        }
        Expr::Pluck { rec, entries, values, .. } => match values {
            Some(v) => format!("{}.{}", of(rec, place(Kind::Selected, 0, -1)), source(v)),
            None => format!("{}.[{}]", of(rec, place(Kind::Selected, 0, -1)), items_text(&entries.iter().map(|x| match x {
                Entry::Key(k) => key_source(k),
                Entry::Renamed(a, b) => format!("{} = {}", key_source(b), key_source(a)),
            }).collect::<Vec<_>>())),
        },
        Expr::SetItem { rec, index, value } => format!("{} ({}) = {}", of(rec, place(Kind::Head, 0, -1)), source(index), source(value)),
        Expr::SetFields { rec, entries, value, path, aliases } => {
            let path: String = path.clone().unwrap_or_default().iter().map(|k| key_source(k) + ".").collect();
            let fields: Vec<String> = entries.iter().enumerate().map(|(n, k)| match aliases {
                Some(a) => format!("{} = {}", key_source(k), key_source(&a[n])),
                None => key_source(k),
            }).collect();
            format!("{}.{}[{}] = {}", of(rec, place(Kind::Selected, 0, -1)), path, items_text(&fields), source(value))
        }
        Expr::Block { stmts, style } => {
            let body = stmts.iter().map(source).collect::<Vec<_>>().join("; ");
            if *style == '(' { format!("({})", body) } else if stmts.is_empty() { "{}".into() } else { format!("{{ {} }}", body) }
        }
        Expr::StmDef { name, clauses, .. } => clauses.iter().map(|c| {
            let mut head = vec![name.to_string()];
            head.extend(c.params.iter().map(pattern_source));
            format!("{} = {}", head.join(" "), source(&c.body))
        }).collect::<Vec<_>>().join("; "),
        Expr::PatDef { pattern, value, eager, .. } => {
            if matches!(&**value, Expr::SetItem { .. } | Expr::SetFields { .. }) {
                return source(value);
            }
            format!("{} {} {}", whole_pattern_source(pattern), if *eager { "<-" } else { "=" }, source(value))
        }
        Expr::TypeDef(_) => "<expr>".into(),
    }
}

pub fn whole_pattern_source(p: &Pattern) -> String {
    let w = pattern_source(p);
    let strip = match p {
        Pattern::Cons { .. } => true,
        Pattern::Constr { tag, args, .. } => !args.is_empty() && w.starts_with(&format!("({} ", tag)),
        _ => false,
    };
    if strip { w[1..w.len() - 1].to_string() } else { w }
}
pub fn pattern_source(p: &Pattern) -> String {
    match p {
        Pattern::As { left, right } => format!("{}.{}", pattern_source(left), pattern_source(right)),
        Pattern::Schema { type_, value, .. } => {
            let mut w = written_operators(type_);
            while let Expr::Block { stmts, style: '(' } = &*w.clone() {
                if stmts.len() != 1 {
                    break;
                }
                w = stmts[0].clone();
            }
            let t = source(&w);
            let spelled = matches!(&*w, Expr::Binop { .. } | Expr::Lambda { .. } | Expr::PatternLambda { .. });
            if spelled && matches!(**value, Pattern::Wildcard) {
                return format!("({})", t);
            }
            format!("({} : {})", pattern_source(value), t)
        }
        Pattern::Wildcard => "_".into(),
        Pattern::Var(n) => n.to_string(),
        Pattern::Int(v) => v.to_string(),
        Pattern::Bool(b) => if *b { "True".into() } else { "False".into() },
        Pattern::Str(s) => string_literal(s),
        Pattern::Char(c) => char_literal(*c),
        Pattern::Float(f) => number_text(&Numeric::Float(*f), false),
        Pattern::List(v) => format!("[{}]", items_text(&v.iter().map(whole_pattern_source).collect::<Vec<_>>())),
        Pattern::Cons { head, tail, op } => match op {
            Some(o) if o.starts_with(|c: char| c.is_ascii_uppercase()) => format!("({} {} {})", o, pattern_source(head), pattern_source(tail)),
            _ => format!("({} {} {})", pattern_source(head), op.as_deref().unwrap_or("::"), pattern_source(tail)),
        },
        Pattern::Constr { tag, args, typed, .. } => {
            if args.is_empty() {
                return tag.to_string();
            }
            if *typed {
                let mut t = vec![tag.to_string()];
                t.extend(args[..args.len() - 1].iter().map(pattern_source));
                return format!("({} : {})", pattern_source(&args[args.len() - 1]), t.join(" "));
            }
            format!("({} {})", tag, args.iter().map(pattern_source).collect::<Vec<_>>().join(" "))
        }
        Pattern::TypeBind { name, value } => format!("({} : {})", pattern_source(value), name),
        Pattern::RecPat(v) => format!("[{}]", v.iter().map(|(k, b)| if k == b { k.to_string() } else { format!("{} = {}", b, if &**k == "_" { "_".into() } else { key_source(k) }) }).collect::<Vec<_>>().join(", ")),
        Pattern::Range { lo, hi } => format!("[{}..{}]", lo, hi),
        Pattern::Guarded { value, guard } => format!("({} | {})", whole_pattern_source(value), source(guard)),
    }
}

// A type as written: its marked union and intersection back as A | B and A & B.
pub fn written_operators(e: &E) -> E {
    match &**e {
        Expr::App { f, a, types: true, .. } => {
            if let (Expr::RecordAccess { field, .. }, Expr::List { v, .. }) = (&**f, &**a) {
                if v.len() == 2 {
                    return binop(if &**field == "union" { "|" } else { "&" }, written_operators(&v[0]), written_operators(&v[1]));
                }
            }
            e.clone()
        }
        Expr::Block { stmts, style } if stmts.len() == 1 => rc(Expr::Block { stmts: vec![written_operators(&stmts[0])], style: *style }),
        Expr::App { f, a, ascribed, types, field } => rc(Expr::App { f: written_operators(f), a: written_operators(a), ascribed: *ascribed, types: *types, field: *field }),
        _ => e.clone(),
    }
}
