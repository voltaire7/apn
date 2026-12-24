// The parser (house style aside: that is the linter's). Speculative parses
// return Err and restore the position.
use crate::ast::*;
use crate::bigint::BigInt;
use crate::error::{self, Error, Kind, Result};
use crate::lexer::{is_operator_char, lex_source, Tok, Token};
use crate::numbers::{complex, make_polar, Numeric};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Left,
    Right,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixity {
    pub prec: u8,
    pub assoc: Assoc,
}

pub const DEFAULT_FIXITY: Fixity = Fixity { prec: 9, assoc: Assoc::Left };
pub type Fixities = HashMap<String, Fixity>;

pub const PRELUDE_SOURCE: &str = include_str!("../../lib/prelude.apn");

pub fn prelude_fixities() -> &'static Fixities {
    static FIX: OnceLock<Fixities> = OnceLock::new();
    FIX.get_or_init(|| {
        let mut f = HashMap::new();
        declare_fixities(&lex_source(PRELUDE_SOURCE).expect("the prelude lexes"), &mut f).expect("the prelude's fixities");
        f
    })
}

fn fixity_kind(f: Fixity) -> String {
    format!("infix{} {}", match f.assoc { Assoc::None => "", Assoc::Left => "l", Assoc::Right => "r" }, f.prec)
}

const RESERVED_OPERATORS: [&str; 6] = ["=", ":=", ":", "->", "<-", "!"];

pub fn is_operator_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_operator_char) && !RESERVED_OPERATORS.contains(&text)
}
pub fn is_constructor_operator(text: &str) -> bool {
    text.chars().count() > 1 && text.starts_with(':') && is_operator_name(text)
}

fn is_fixity_start(toks: &[Token], i: usize) -> bool {
    let t = &toks[i];
    let starts = i == 0 || matches!(&toks[i - 1].tok, Tok::Newline | Tok::Indent | Tok::Dedent) || toks[i - 1].is_sym(";");
    matches!(&t.tok, Tok::Ident { name, .. } if name == "infixl" || name == "infixr" || name == "infix")
        && matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Int(_)))
        && starts
}

fn declare_fixities(toks: &[Token], fixities: &mut Fixities) -> Result<()> {
    for i in 0..toks.len() {
        if !is_fixity_start(toks, i) {
            continue;
        }
        let Tok::Ident { name: kind, .. } = &toks[i].tok else { unreachable!() };
        let Tok::Int(level) = &toks[i + 1].tok else { unreachable!() };
        let level = level.to_i64().unwrap_or(99);
        let mut j = i + 2;
        while let Some(Tok::Sym(op)) = toks.get(j).map(|t| &t.tok) {
            if !is_operator_name(op) {
                break;
            }
            if level > 9 {
                return Err(error::parse("a precedence is 0 to 9", toks[i + 1].pos));
            }
            let assoc = match kind.as_str() { "infixl" => Assoc::Left, "infixr" => Assoc::Right, _ => Assoc::None };
            fixities.insert(op.clone(), Fixity { prec: level as u8, assoc });
            j += 1;
        }
        if j == i + 2 {
            return Err(error::parse(format!("{} needs the operators it declares (write {} 6 +)", kind, kind), toks[i].pos));
        }
    }
    Ok(())
}

// A chain whose operators' fixities are known where it runs, grouped by them:
// its operands as written (a group is one) with its operators.
pub fn reassociate(e: &E, fixity: &dyn Fn(&str) -> Fixity) -> Result<E> {
    let mut operands = vec![];
    let mut ops: Vec<Rc<str>> = vec![];
    fn flatten(x: &E, operands: &mut Vec<E>, ops: &mut Vec<Rc<str>>) {
        if let Expr::Binop { op, l, r, .. } = &**x {
            flatten(l, operands, ops);
            ops.push(op.clone());
            flatten(r, operands, ops);
        } else {
            operands.push(x.clone());
        }
    }
    flatten(e, &mut operands, &mut ops);
    fn climb(min: u8, pos: &mut usize, operands: &[E], ops: &[Rc<str>], fixity: &dyn Fn(&str) -> Fixity) -> Result<E> {
        let mut left = operands[*pos].clone();
        while *pos < ops.len() && fixity(&ops[*pos]).prec >= min {
            let op = ops[*pos].clone();
            let f = fixity(&op);
            *pos += 1;
            let right = climb(if f.assoc == Assoc::Right { f.prec } else { f.prec + 1 }, pos, operands, ops, fixity)?;
            if let Some(next) = ops.get(*pos) {
                let g = fixity(next);
                if g.prec == f.prec && (g.assoc != f.assoc || f.assoc == Assoc::None) {
                    let message = if f.assoc == Assoc::None && g.assoc == Assoc::None {
                        format!("'{}' is non-associative ({}); add parentheses", op, fixity_kind(f))
                    } else {
                        format!("'{}' ({}) and '{}' ({}) share a level but not an associativity", op, fixity_kind(f), next, fixity_kind(g))
                    };
                    return Err(error::runtime(message).hint("add parentheses"));
                }
            }
            left = rc(Expr::Binop { op, l: left, r: right, reassociate: false });
        }
        Ok(left)
    }
    climb(0, &mut 0, &operands, &ops, fixity)
}

#[derive(Clone)]
struct Decl {
    name: Rc<str>,
    pos: usize,
    pieces: Vec<E>,
    start: usize,
    end: usize,
    arrows: Vec<usize>,
    marker: E,
}

pub struct Program {
    pub statements: Vec<TopLevel>,
    pub fixities: Fixities,
}

struct Parser {
    toks: Rc<Vec<Token>>,
    src: Rc<Vec<char>>,
    // The source, where expressions' places are recorded (not the prelude's).
    text: Option<Rc<crate::ast::Source>>,
    i: usize,
    seen: usize,
    fixities: Rc<Fixities>,
    no_lambda: u32,
    no_cons: u32,
    statement_indent: usize,
    unknown_operators: usize,
    fresh: usize,
    enclosing_cache: Option<Vec<char>>,
    declarations: Vec<Decl>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    Statement,
    Group,
    Item,
}

fn tok_text(t: &Token) -> String {
    match &t.tok {
        Tok::Ident { name, .. } => name.clone(),
        Tok::Kw(v) | Tok::Sym(v) | Tok::Str(v) => v.clone(),
        Tok::Char(c) => c.to_string(),
        Tok::Int(v) => v.to_string(),
        Tok::Float(v) => crate::numbers::js_number(*v),
        Tok::Newline => "newline".into(),
        Tok::Indent => "indent".into(),
        Tok::Dedent => "dedent".into(),
        Tok::Eof => "EOF".into(),
    }
}

fn ident(t: &Token) -> Option<&str> {
    match &t.tok {
        Tok::Ident { name, .. } => Some(name),
        _ => None,
    }
}
fn sym(t: &Token) -> Option<&str> {
    match &t.tok {
        Tok::Sym(s) => Some(s),
        _ => None,
    }
}
fn is_layout(t: &Token) -> bool {
    matches!(t.tok, Tok::Newline | Tok::Indent | Tok::Dedent)
}
fn is_bool_kw(t: &Token) -> bool {
    matches!(&t.tok, Tok::Kw(v) if v == "True" || v == "False")
}

fn negative(p: &Pattern) -> bool {
    match p {
        Pattern::Int(v) => v.is_negative(),
        Pattern::Float(v) => *v < 0.0,
        _ => false,
    }
}

fn pvar(name: &str) -> Pattern {
    Pattern::Var(name.into())
}
fn constr(tag: &str, args: Vec<Pattern>) -> Pattern {
    Pattern::Constr { tag: tag.into(), args, typed: false, head: false }
}
fn is_lambda(e: &Expr) -> bool {
    matches!(e, Expr::Lambda { .. } | Expr::PatternLambda { .. })
}
// a : f, written where a is until it is given a wider place of its own: a
// declared type's check on a value (x : Int = "a" is x = ("a" : Int)) stays there.
fn ascribed_app(f: E, a: E) -> E {
    let place = crate::ast::location(&a);
    let made = rc(Expr::App { f, a, ascribed: true, types: false, field: false });
    if let Some((start, end, text)) = place {
        crate::ast::record_location(&made, start, end, &text);
    }
    made
}

// What a type written in parentheses is: (a -> b) is a -> b.
pub fn bare_type(t: &E) -> E {
    match &**t {
        Expr::Block { stmts, style: '(' } if stmts.len() == 1 => bare_type(&stmts[0]),
        _ => t.clone(),
    }
}
fn is_function_type(t: &E) -> bool {
    is_lambda(&bare_type(t))
}
// e : T, marked ascribed; a function type's value is checked as a typed parameter's.
fn ascribed(e: E, t: E, fresh: String) -> E {
    if !is_function_type(&t) {
        return ascribed_app(t, e);
    }
    let check = rc(Expr::PatternLambda {
        params: vec![Pattern::Schema { type_: t, value: Box::new(pvar(&fresh)), written_first: None }],
        body: var(&fresh),
        guard: None,
    });
    ascribed_app(check, e)
}
fn type_arguments(e: &E) -> Option<Pattern> {
    let t = bare_type(e);
    match &*t {
        Expr::Var(n) => Some(if &**n == "_" { Pattern::Wildcard } else if upper(n) { constr(n, vec![]) } else { Pattern::Var(n.clone()) }),
        Expr::Int(v) => Some(Pattern::Int(v.clone())),
        Expr::Placeholder => Some(Pattern::Wildcard),
        Expr::App { f, a, .. } => {
            let head = type_arguments(f)?;
            let arg = type_arguments(a)?;
            match head {
                Pattern::Constr { tag, mut args, typed, head } => {
                    args.push(arg);
                    Some(Pattern::Constr { tag, args, typed, head })
                }
                _ => None,
            }
        }
        _ => None,
    }
}
// (p : T): T's typed pattern around p; a type variable (or _) binds the type.
fn typed_pattern(p: Pattern, t: E) -> Pattern {
    let b = bare_type(&t);
    match &*b {
        Expr::Var(n) if n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') => {
            return Pattern::TypeBind { name: n.clone(), value: Box::new(p) };
        }
        Expr::Placeholder => return Pattern::TypeBind { name: "_".into(), value: Box::new(p) },
        _ => {}
    }
    if let Some(Pattern::Constr { tag, mut args, head, .. }) = type_arguments(&b) {
        args.push(p);
        return Pattern::Constr { tag, args, typed: true, head };
    }
    Pattern::Schema { type_: t, value: Box::new(p), written_first: None }
}
fn free_lowercase_expr(e: &E, found: &mut Vec<Rc<str>>) {
    if let Expr::Var(n) = &**e {
        if lower(n) {
            found.push(n.clone());
        }
    }
    // (What a type is read from, m of m.Shape, is a record, no type.)
    let read = match &**e {
        Expr::RecordAccess { rec, .. } if matches!(&**rec, Expr::Var(_)) => Some(rec.clone()),
        _ => None,
    };
    for c in children(e) {
        if !read.as_ref().is_some_and(|r| Rc::ptr_eq(r, &c)) {
            free_lowercase_expr(&c, found);
        }
    }
    match &**e {
        Expr::PatternLambda { params, .. } => params.iter().for_each(|p| free_lowercase_pattern(p, found)),
        Expr::Lambda { params, .. } => params.iter().filter(|n| lower(n)).for_each(|n| found.push(n.clone())),
        Expr::StmDef { clauses, .. } => clauses.iter().for_each(|c| c.params.iter().for_each(|p| free_lowercase_pattern(p, found))),
        _ => {}
    }
}
fn free_lowercase_pattern(p: &Pattern, found: &mut Vec<Rc<str>>) {
    match p {
        Pattern::Var(n) | Pattern::TypeBind { name: n, .. } if lower(n) => found.push(n.clone()),
        _ => {}
    }
    match p {
        Pattern::As { left, right } => {
            free_lowercase_pattern(left, found);
            free_lowercase_pattern(right, found);
        }
        Pattern::Schema { type_, value, .. } => {
            free_lowercase_expr(type_, found);
            free_lowercase_pattern(value, found);
        }
        Pattern::TypeBind { value, .. } => free_lowercase_pattern(value, found),
        Pattern::List(v) => v.iter().for_each(|q| free_lowercase_pattern(q, found)),
        Pattern::Cons { head, tail, .. } => {
            free_lowercase_pattern(head, found);
            free_lowercase_pattern(tail, found);
        }
        Pattern::Constr { args, .. } => args.iter().for_each(|q| free_lowercase_pattern(q, found)),
        Pattern::RecPat(v) => v.iter().filter(|(_, b)| lower(b)).for_each(|(_, b)| found.push(b.clone())),
        Pattern::Guarded { value, guard } => {
            free_lowercase_pattern(value, found);
            free_lowercase_expr(guard, found);
        }
        _ => {}
    }
}
fn free_lowercase(e: &E) -> Vec<Rc<str>> {
    let mut found = vec![];
    free_lowercase_expr(e, &mut found);
    found
}
// The names a typed parameter binds: its pattern's, and its type's parameters.
fn typed_names(p: &Pattern) -> Vec<Rc<str>> {
    match p {
        Pattern::Schema { type_, value, .. } => {
            let mut v = if is_function_type(type_) { vec![] } else { free_lowercase(type_) };
            v.extend(typed_names(value));
            v
        }
        Pattern::TypeBind { name, value } => [vec![name.clone()], typed_names(value)].concat(),
        _ => pattern_names(p),
    }
}

pub fn pattern_variables(p: &Pattern) -> Vec<Rc<str>> {
    match p {
        Pattern::Var(n) => vec![n.clone()],
        Pattern::TypeBind { name, value } => [vec![name.clone()], pattern_variables(value)].concat(),
        Pattern::As { left, right } => [pattern_variables(left), pattern_variables(right)].concat(),
        Pattern::Schema { value, .. } => pattern_variables(value),
        Pattern::List(v) => v.iter().flat_map(pattern_variables).collect(),
        Pattern::Cons { head, tail, .. } => [pattern_variables(head), pattern_variables(tail)].concat(),
        Pattern::Constr { args, .. } => args.iter().flat_map(pattern_variables).collect(),
        Pattern::RecPat(v) => v.iter().map(|(_, b)| b.clone()).collect(),
        _ => vec![],
    }
}

// The lambda a definition's body is, with its parameters as patterns.
fn curried(name: &str, body: &E) -> Option<(Vec<Pattern>, E, Option<E>)> {
    let names: Vec<Rc<str>> = match &**body {
        Expr::Lambda { params, .. } => params.clone(),
        Expr::PatternLambda { params, .. } => params.iter().flat_map(pattern_variables).collect(),
        _ => vec![],
    };
    if names.iter().any(|n| &**n == name || n.starts_with('$')) {
        return None;
    }
    match &**body {
        Expr::Lambda { params, body } if !params.is_empty() => {
            Some((params.iter().map(|n| if &**n == "_" { Pattern::Wildcard } else { Pattern::Var(n.clone()) }).collect(), body.clone(), None))
        }
        Expr::PatternLambda { params, body, guard } if !params.is_empty() => Some((params.clone(), body.clone(), guard.clone())),
        _ => None,
    }
}

fn continues(last: &[Clause], next: &[Clause]) -> bool {
    match (last.first(), next.first()) {
        (Some(a), Some(b)) => !b.params.is_empty() && a.params.len() == b.params.len(),
        _ => false,
    }
}

// A block's statement, joined to the definition before it when it continues it.
fn join_stmt(statements: &mut Vec<E>, name: &Rc<str>, clauses: Vec<Clause>, declared: bool) {
    if let Some(last) = statements.last_mut() {
        if let Expr::StmDef { name: n, clauses: c, declared: d } = &**last {
            if n == name && continues(c, &clauses) {
                let mut joined = c.clone();
                joined.extend(clauses);
                *last = rc(Expr::StmDef { name: n.clone(), clauses: joined, declared: *d });
                return;
            }
        }
    }
    statements.push(rc(Expr::StmDef { name: name.clone(), clauses, declared }));
}
fn join_top(statements: &mut Vec<TopLevel>, name: Rc<str>, clauses: Vec<Clause>) {
    if let Some(TopLevel::Def { name: n, clauses: c }) = statements.last_mut() {
        if *n == name && continues(c, &clauses) {
            c.extend(clauses);
            return;
        }
    }
    statements.push(TopLevel::Def { name, clauses });
}

// A list whose items are all fields is a record.
fn record_of(written: &[E]) -> Option<E> {
    if written.is_empty() {
        return None;
    }
    let mut items: Vec<E> = vec![];
    for item in written {
        match &**item {
            Expr::StmDef { name, .. } if &**name == "_" => continue,
            Expr::StmDef { name, clauses, declared } => join_stmt(&mut items, name, clauses.clone(), *declared),
            _ => items.push(item.clone()),
        }
    }
    let mut fields: Vec<(Rc<str>, E)> = vec![];
    let mut declared: Vec<Rc<str>> = vec![];
    for item in &items {
        if let Some(a) = is_use(item) {
            fields.push(("_".into(), a.clone()));
            continue;
        }
        match &**item {
            Expr::TypeDef(_) => continue,
            Expr::StmDef { name, clauses, declared: d } => {
                let simple = clauses.len() == 1 && clauses[0].params.is_empty();
                fields.push((name.clone(), if simple { clauses[0].body.clone() } else { rc(Expr::Block { stmts: vec![item.clone(), var(name)], style: '{' }) }));
                if *d && !declared.contains(name) {
                    declared.push(name.clone());
                }
            }
            _ => return None,
        }
    }
    Some(rc(Expr::Record { v: fields, items: Some(items), declared: if declared.is_empty() { None } else { Some(declared) } }))
}

// Name params = _ declares a constructor (docs/templates-and-types.md,
// constructor functions).
fn constructor_declaration(name: &str, params: &[Pattern], pos: usize, body: Option<E>, owner: Option<E>, rules: Vec<Clause>) -> Result<DataDef> {
    if let Some(o) = &owner {
        if matches!(&**o, Expr::Var(n) if &**n == "Type") && name != "Type" {
            if body.is_some() || !rules.is_empty() {
                return Err(error::parse("a type declared into Type has no logic", pos).hint(format!("{} ... : Type = _", name)));
            }
            let mut parameters = vec![];
            for p in params {
                match p {
                    Pattern::Var(n) => parameters.push(n.clone()),
                    _ => return Err(error::parse("a type's parameters are names", pos).hint(format!("{} a : Type = _", name))),
                }
            }
            if parameters.iter().collect::<HashSet<_>>().len() != parameters.len() {
                return Err(error::parse("a type's parameters are distinct names", pos));
            }
            return Ok(DataDef { name: name.into(), parameters, variants: vec![], extends: false });
        }
    }
    if rules.iter().any(|r| r.params.len() != params.len()) {
        return Err(error::parse(format!("every clause of {} takes {} parameters, as its declaration", name, params.len()), pos));
    }
    let mut parameters: Vec<Rc<str>> = vec![];
    let mut names: Vec<Rc<str>> = vec![];
    fn type_of(p: &Pattern) -> Option<E> {
        match p {
            Pattern::Var(n) => Some(rc(Expr::Var(n.clone()))),
            Pattern::Int(v) => Some(rc(Expr::Int(v.clone()))),
            Pattern::Constr { tag, args, .. } => {
                let mut f = rc(Expr::Var(tag.clone()));
                for a in args {
                    f = app(f, type_of(a)?);
                }
                Some(f)
            }
            _ => None,
        }
    }
    let field_error = || error::parse("a constructor's field is a name, a typed name or a record of typed fields", pos).hint(format!("{} (x : Float) = _", name));
    let mut fields = vec![];
    for p in params {
        if let Pattern::Var(n) = p {
            parameters.push(n.clone());
            names.push(n.clone());
            fields.push(type_of(p).unwrap());
            continue;
        }
        let (t, named): (Option<E>, Option<&Pattern>) = match p {
            Pattern::Schema { type_, value, .. } => (Some(type_.clone()), Some(value)),
            Pattern::TypeBind { name, value } => (Some(rc(Expr::Var(name.clone()))), Some(value)),
            Pattern::Constr { tag, args, typed: true, head } if !args.is_empty() => {
                let shorter = Pattern::Constr { tag: tag.clone(), args: args[..args.len() - 1].to_vec(), typed: true, head: *head };
                (type_of(&shorter), args.last())
            }
            _ => (None, None),
        };
        let (Some(t), Some(named)) = (t, named) else { return Err(field_error()) };
        let record_field = matches!(named, Pattern::RecPat(_)) && matches!(p, Pattern::Schema { type_, .. } if matches!(&**type_, Expr::Record { .. }));
        if !matches!(named, Pattern::Var(_) | Pattern::Wildcard) && !record_field {
            return Err(field_error());
        }
        if let Pattern::Var(n) = named {
            names.push(n.clone());
        } else if body.is_some() || !rules.is_empty() {
            return Err(error::parse("a constructor with logic names each field, which its _ holds", pos).hint(format!("{} (x : Float) = ... _", name)));
        }
        fields.push(t);
    }
    if names.iter().collect::<HashSet<_>>().len() != names.len() {
        return Err(error::parse("a constructor's field names are distinct", pos));
    }
    let into = match &owner {
        Some(o) => owner_type(name, o, pos)?,
        None => None,
    };
    let tagged: Rc<str> = into.as_ref().map(|(n, _, _)| n.clone()).unwrap_or_else(|| name.into());
    let raw = app(app(app(intrinsic("tag"), var(&tagged)), var(name)), list(names.iter().map(|n| var(n)).collect()));
    let declared = match &body {
        Some(b) => fill_placeholders(b, &raw),
        None => raw,
    };
    let own: Vec<Pattern> = (0..params.len()).map(|n| pvar(&format!("$field{}", n))).collect();
    let mut otherwise_body = rc(Expr::PatternLambda { params: params.to_vec(), body: declared.clone(), guard: None });
    for p in &own {
        if let Pattern::Var(n) = p {
            otherwise_body = app(otherwise_body, var(n));
        }
    }
    let logic = if body.is_some() || !rules.is_empty() {
        let clauses = if rules.is_empty() {
            vec![Clause { params: params.to_vec(), body: declared, guard: None }]
        } else {
            let mut c = rules;
            c.push(Clause { params: own, body: otherwise_body, guard: None });
            c
        };
        Some(Logic { clauses, owner: tagged.clone() })
    } else {
        None
    };
    let variant = Variant { tag: name.into(), arity: fields.len(), fields, result: into.as_ref().and_then(|(_, _, r)| r.clone()), logic };
    // (A name in a field's type that no field has is a parameter of the type,
    // as in a function's: Cell (contents : a) = _ is a type Cell a.)
    if into.is_none() {
        for free in variant.fields.iter().flat_map(free_lowercase) {
            if !names.contains(&free) && !parameters.contains(&free) {
                parameters.push(free);
            }
        }
    }
    Ok(match into {
        None => DataDef { name: name.into(), parameters, variants: vec![variant], extends: false },
        Some((n, ps, _)) => DataDef { name: n, parameters: ps, variants: vec![variant], extends: true },
    })
}

fn owner_type(tag: &str, owner: &E, pos: usize) -> Result<Option<(Rc<str>, Vec<Rc<str>>, Option<E>)>> {
    if matches!(&**owner, Expr::Placeholder) {
        return Err(error::parse("a constructor is its own type without : T", pos).hint(format!("{} ... = _, or {} ... : Type = _ for a type", tag, tag)));
    }
    let mut args = vec![];
    let mut head = owner.clone();
    while let Expr::App { f, a, .. } = &*head.clone() {
        args.insert(0, a.clone());
        head = f.clone();
    }
    let Expr::Var(hname) = &*head else {
        return Err(error::parse("a constructor is declared into a type by its name", pos).hint(format!("{} (x : Float) : Shape = _", tag)));
    };
    if !upper(hname) {
        return Err(error::parse("a constructor is declared into a type by its name", pos).hint(format!("{} (x : Float) : Shape = _", tag)));
    }
    let plain = args.iter().enumerate().all(|(n, a)| match &**a {
        Expr::Var(x) => lower(x) && args.iter().position(|b| matches!(&**b, Expr::Var(y) if y == x)) == Some(n),
        _ => false,
    });
    if &**hname == tag {
        if !plain {
            return Err(error::parse(format!("{} is its own type: declare it into another for a computed index", tag), pos));
        }
        return Ok(None);
    }
    let parameters = args.iter().enumerate().map(|(n, a)| match &**a {
        Expr::Var(x) if plain => x.clone(),
        _ => format!("t{}", n).into(),
    }).collect();
    Ok(Some((hname.clone(), parameters, if plain { None } else { Some(owner.clone()) })))
}

// A type with constructors declared into it: its variants and the new ones,
// the new ones' type parameters renamed to the type's.
pub fn extended_declaration(existing: &DataDef, added: &DataDef) -> Result<DataDef> {
    let (ours, theirs) = (&existing.parameters, &added.parameters);
    if ours.len() != theirs.len() {
        return Err(Error::new(Kind::Parse, format!("{} takes {} type parameter{}, as declared", added.name, ours.len(), if ours.len() == 1 { "" } else { "s" }), None)
            .hint(format!("{} ... : {} = _", added.variants[0].tag, std::iter::once(added.name.to_string()).chain(ours.iter().map(|s| s.to_string())).collect::<Vec<_>>().join(" "))));
    }
    let names: HashMap<Rc<str>, Rc<str>> = theirs.iter().cloned().zip(ours.iter().cloned()).collect();
    let variants: Vec<Variant> = added.variants.iter().map(|v| Variant {
        tag: v.tag.clone(),
        arity: v.arity,
        fields: v.fields.iter().map(|f| crate::ast::rename_names(f, &names)).collect(),
        result: v.result.as_ref().map(|r| crate::ast::rename_names(r, &names)),
        logic: v.logic.clone(),
    }).collect();
    let tags: HashSet<Rc<str>> = variants.iter().map(|v| v.tag.clone()).collect();
    let mut all: Vec<Variant> = existing.variants.iter().filter(|v| !tags.contains(&v.tag)).cloned().collect();
    all.extend(variants);
    Ok(DataDef { name: existing.name.clone(), parameters: existing.parameters.clone(), variants: all, extends: true })
}

impl Parser {
    fn new(toks: Rc<Vec<Token>>, src: Rc<Vec<char>>, fixities: Rc<Fixities>) -> Parser {
        Parser {
            toks,
            src,
            text: None,
            i: 0,
            seen: 0,
            fixities,
            no_lambda: 0,
            no_cons: 0,
            statement_indent: 0,
            unknown_operators: 0,
            fresh: 0,
            enclosing_cache: None,
            declarations: vec![],
        }
    }

    fn err(&self, message: impl Into<String>) -> Error {
        let e = error::parse(message, self.seen);
        // (Met where nothing but layout is left, it wants more text.)
        let ends = self.toks.iter().rev().take_while(|t| t.pos >= self.seen).all(|t| is_layout(t) || matches!(t.tok, Tok::Eof));
        if ends { e.of(error::Fault::Unfinished) } else { e }
    }
    fn declared_fixity(&self, op: &str) -> Option<Fixity> {
        self.fixities.get(op).or_else(|| prelude_fixities().get(op)).copied()
    }
    fn fixity_of(&self, op: &str) -> Fixity {
        self.declared_fixity(op).unwrap_or(DEFAULT_FIXITY)
    }
    fn clashes(&self, first: (&str, Fixity), op: &str) -> bool {
        if self.declared_fixity(first.0).is_none() || self.declared_fixity(op).is_none() {
            return false;
        }
        let next = self.fixity_of(op);
        next.prec == first.1.prec && next.assoc != first.1.assoc
    }
    fn mixable(&self, first: (&str, Fixity), second: &Token) -> Result<()> {
        let op = sym(second).unwrap();
        if !self.clashes(first, op) {
            return Ok(());
        }
        Err(error::parse(format!("'{}' ({}) and '{}' ({}) share a level but not an associativity", first.0, fixity_kind(first.1), op, fixity_kind(self.fixity_of(op))), second.pos).hint("add parentheses"))
    }

    fn line_indent_at(&self, pos: usize) -> usize {
        let mut start = pos.min(self.src.len());
        while start > 0 && self.src[start - 1] != '\n' {
            start -= 1;
        }
        let mut n = 0;
        let mut j = start;
        while j < self.src.len() && (self.src[j] == ' ' || self.src[j] == '\t') {
            n += if self.src[j] == '\t' { 4 } else { 1 };
            j += 1;
        }
        n
    }
    fn line_indent(&self, t: &Token) -> usize {
        self.line_indent_at(t.pos)
    }
    fn tok(&self, j: usize) -> &Token {
        &self.toks[j.min(self.toks.len() - 1)]
    }
    fn peek(&mut self) -> Token {
        let t = self.tok(self.i).clone();
        self.seen = t.pos;
        t
    }
    fn peek_at(&self, off: usize) -> &Token {
        self.tok(self.i + off)
    }
    fn next(&mut self) -> Token {
        let t = self.tok(self.i).clone();
        self.i += 1;
        self.seen = t.pos;
        t
    }
    fn is_sym(&mut self, v: &str) -> bool {
        self.peek().is_sym(v)
    }
    fn is_sym_at(&self, n: usize, v: &str) -> bool {
        self.peek_at(n).is_sym(v)
    }
    fn eat_sym(&mut self, v: &str) -> bool {
        if self.is_sym(v) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect_sym(&mut self, v: &str) -> Result<()> {
        if self.eat_sym(v) {
            Ok(())
        } else {
            let t = self.peek();
            Err(self.err(format!("expected '{}', got '{}'", v, tok_text(&t))))
        }
    }
    fn char_at(&self, pos: usize) -> Option<char> {
        self.src.get(pos).copied()
    }
    fn slice(&self, from: usize, to: usize) -> String {
        self.src[from.min(self.src.len())..to.min(self.src.len())].iter().collect()
    }
    fn skip_nl(&mut self) {
        while matches!(self.peek().tok, Tok::Newline | Tok::Indent) {
            self.next();
        }
    }
    fn fresh_name(&mut self) -> String {
        let n = self.fresh;
        self.fresh += 1;
        format!("$p{}", n)
    }
    fn with_no_lambda<T>(&mut self, f: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        self.no_lambda += 1;
        let r = f(self);
        self.no_lambda -= 1;
        r
    }
    // Run f; on failure restore the position (a speculative parse).
    fn attempt<T>(&mut self, f: impl FnOnce(&mut Parser) -> Result<T>) -> Option<T> {
        let save = self.i;
        let (nl, nc, si) = (self.no_lambda, self.no_cons, self.statement_indent);
        match f(self) {
            Ok(v) => Some(v),
            Err(_) => {
                self.i = save;
                self.no_lambda = nl;
                self.no_cons = nc;
                self.statement_indent = si;
                None
            }
        }
    }

    fn starts_param(t: &Token) -> bool {
        matches!(&t.tok, Tok::Ident { .. } | Tok::Int(_) | Tok::Float(_) | Tok::Char(_) | Tok::Str(_))
            || is_bool_kw(t)
            || matches!(sym(t), Some("(") | Some("{") | Some("["))
    }

    // ---- patterns

    fn parse_pattern(&mut self) -> Result<Pattern> {
        let left = self.parse_pattern_atom()?;
        if self.eat_sym(".") {
            Ok(Pattern::As { left: Box::new(left), right: Box::new(self.parse_pattern()?) })
        } else {
            Ok(left)
        }
    }

    fn parse_pattern_atom(&mut self) -> Result<Pattern> {
        let t = self.peek();
        if t.is_sym("(") {
            let name = self.peek_at(1).clone();
            let first = self.peek_at(2).clone();
            if ident(&name).is_some_and(lower) && Parser::starts_param(&first) {
                let r = self.attempt(|p| {
                    p.next();
                    p.next();
                    let mut args = vec![];
                    while !p.is_sym(")") {
                        args.push(p.parse_pattern_atom()?);
                    }
                    p.next();
                    Ok(Pattern::Constr { tag: ident(&name).unwrap().into(), args, typed: false, head: true })
                });
                if let Some(r) = r {
                    return Ok(r);
                }
            }
        }
        match &t.tok {
            Tok::Ident { name, .. } if name == "_" => {
                self.next();
                return Ok(Pattern::Wildcard);
            }
            Tok::Int(v) => {
                self.next();
                return Ok(Pattern::Int(v.clone()));
            }
            Tok::Float(v) => {
                self.next();
                return Ok(Pattern::Float(*v));
            }
            Tok::Char(c) => {
                self.next();
                return Ok(Pattern::Char(*c));
            }
            Tok::Kw(v) if v == "True" || v == "False" => {
                self.next();
                return Ok(Pattern::Bool(v == "True"));
            }
            Tok::Str(s) => {
                self.next();
                return Ok(Pattern::Str(s.as_str().into()));
            }
            _ => {}
        }
        if t.is_sym("-") {
            match self.peek_at(1).tok.clone() {
                Tok::Int(v) => {
                    self.next();
                    self.next();
                    return Ok(Pattern::Int(v.neg()));
                }
                Tok::Float(v) => {
                    self.next();
                    self.next();
                    return Ok(Pattern::Float(-v));
                }
                _ => {}
            }
        }
        if t.is_sym("(") || t.is_sym("{") {
            let close = if t.is_sym("(") { ")" } else { "}" };
            self.next();
            if self.is_sym(close) {
                self.next();
                return Ok(Pattern::List(vec![]));
            }
            let signature_start = self.i;
            if self.is_sym("[") || self.is_sym("(") || self.is_sym("{") {
                let typed = self.attempt(|p| {
                    let type_ = p.with_no_lambda(|p| p.parse_primary())?;
                    let t2 = p.peek();
                    if Parser::starts_param(&t2) {
                        let value = p.parse_pattern()?;
                        p.expect_sym(close)?;
                        return Ok(Some(Pattern::Schema { type_, value: Box::new(value), written_first: Some(t.pos) }));
                    }
                    Ok(None)
                });
                if let Some(Some(typed)) = typed {
                    return Ok(typed);
                }
                self.i = signature_start;
            }
            if self.arrow_before(close, "->") {
                let no_lambda = self.no_lambda;
                self.no_lambda = 0;
                let r = self.attempt(|p| {
                    let type_ = p.parse_expr()?;
                    if is_lambda(&type_) && p.is_sym(close) {
                        p.next();
                        return Ok(Some(Pattern::Schema { type_, value: Box::new(Pattern::Wildcard), written_first: None }));
                    }
                    Ok(None)
                });
                self.no_lambda = no_lambda;
                if let Some(Some(r)) = r {
                    return Ok(r);
                }
                self.i = signature_start;
            }
            if close == ")" {
                let start = self.i;
                let guarded = self.attempt(|p| {
                    let value = p.parse_cons_pattern()?;
                    if p.is_sym("|") && !pattern_variables(&value).is_empty() {
                        p.next();
                        let guard = p.with_no_lambda(|p| p.parse_pipe())?;
                        p.expect_sym(close)?;
                        return Ok(Some(Pattern::Guarded { value: Box::new(value), guard }));
                    }
                    Ok(None)
                });
                if let Some(Some(g)) = guarded {
                    return Ok(g);
                }
                self.i = start;
            }
            if close == ")" && self.arrow_before(close, "|") {
                let type_ = self.parse_expr()?;
                let union = matches!(&*type_, Expr::Binop { op, .. } if &**op == "|");
                if !union || !self.is_sym(close) {
                    return Err(self.err("a union in a pattern is types joined by '|': (Int | String)"));
                }
                self.next();
                return Ok(Pattern::Schema { type_, value: Box::new(Pattern::Wildcard), written_first: None });
            }
            let (type_name, value_name, closing) = (self.peek_at(0).clone(), self.peek_at(1).clone(), self.peek_at(2).clone());
            if ident(&type_name).is_some_and(|n| lower(n) || n == "_") && ident(&value_name).is_some() && closing.is_sym(close) {
                self.next();
                let value = self.parse_pattern()?;
                self.expect_sym(close)?;
                let n = ident(&type_name).unwrap();
                let type_ = if n == "_" { rc(Expr::Placeholder) } else { var(n) };
                return Ok(Pattern::Schema { type_, value: Box::new(value), written_first: Some(t.pos) });
            }
            let p = self.parse_cons_pattern()?;
            if self.eat_sym(",") {
                return Err(self.err("tuple patterns are not supported; use a list pattern [a, b, ...] instead"));
            }
            if self.eat_sym(":") {
                let end = self.type_end(Until::Group).0;
                let type_ = self.type_expr(end)?;
                self.expect_sym(close)?;
                return Ok(typed_pattern(p, type_));
            }
            self.expect_sym(close)?;
            return Ok(p);
        }
        if t.is_sym("[") && ident(self.peek_at(1)).is_some() && self.is_sym_at(2, ":") {
            let type_ = self.parse_primary()?;
            if let Expr::Record { v, declared: Some(d), .. } = &*type_ {
                if d.len() == v.len() {
                    let keys = v.iter().map(|(k, _)| (k.clone(), k.clone())).collect();
                    return Ok(Pattern::Schema { type_: type_.clone(), value: Box::new(Pattern::RecPat(keys)), written_first: None });
                }
            }
            return Err(self.err("a record pattern of types gives each field a type: [x : Int, y : Int]"));
        }
        if t.is_sym("[") {
            self.next();
            {
                let a = self.peek_at(0).clone();
                let neg = a.is_sym("-");
                let n0 = if neg { self.peek_at(1).clone() } else { a };
                let dots = self.peek_at(if neg { 2 } else { 1 }).clone();
                if matches!(n0.tok, Tok::Int(_) | Tok::Float(_)) && dots.is_sym("..") {
                    if neg {
                        self.next();
                    }
                    let lo = match self.next().tok {
                        Tok::Int(v) => v,
                        _ => return Err(self.err("range pattern bounds must be integers")),
                    };
                    self.next();
                    let neg2 = self.is_sym("-");
                    if neg2 {
                        self.next();
                    }
                    let hi = match self.next().tok {
                        Tok::Int(v) => v,
                        _ => return Err(self.err("range pattern bounds must be integers")),
                    };
                    self.expect_sym("]")?;
                    return Ok(Pattern::Range { lo: if neg { lo.neg() } else { lo }, hi: if neg2 { hi.neg() } else { hi } });
                }
            }
            let mut ps = vec![];
            let mut keyed: Vec<(Rc<str>, Rc<str>)> = vec![];
            let mut mode = 0; // 1 bare, 2 keyed
            while !self.is_sym("]") {
                if self.is_keyed_entry() {
                    if mode == 1 {
                        return Err(self.err("a pattern cannot mix bare names and 'name = field' entries"));
                    }
                    mode = 2;
                    let nm = self.next();
                    let name = match &nm.tok {
                        Tok::Ident { name, quoted: false } => name.clone(),
                        _ => return Err(self.err("expected a name before '=' in a record pattern")),
                    };
                    self.next();
                    let key = self.parse_entry_key()?;
                    if key == "_" && keyed.iter().any(|(k, _)| &**k == "_") {
                        return Err(self.err("record pattern permits only one remainder"));
                    }
                    keyed.push((key.into(), name.into()));
                } else {
                    if mode == 2 {
                        return Err(self.err("a pattern cannot mix bare names and 'name = field' entries"));
                    }
                    mode = 1;
                    ps.push(self.parse_cons_pattern()?);
                }
                if self.eat_sym(",") {
                    continue;
                }
                break;
            }
            self.expect_sym("]")?;
            return Ok(if mode == 2 { Pattern::RecPat(keyed) } else { Pattern::List(ps) });
        }
        if let Some(name) = ident(&t).map(str::to_string) {
            self.next();
            if name == "_" {
                return Ok(Pattern::Wildcard);
            }
            if upper(&name) {
                let mut args = vec![];
                loop {
                    let token = self.peek();
                    if !Parser::starts_param(&token) {
                        break;
                    }
                    if let Some(n) = ident(&token).filter(|n| upper(n)) {
                        let n = n.to_string();
                        self.next();
                        args.push(constr(&n, vec![]));
                    } else {
                        args.push(self.parse_pattern()?);
                    }
                }
                return Ok(constr(&name, args));
            }
            return Ok(pvar(&name));
        }
        Err(self.err(format!("bad pattern '{}'", tok_text(&t))))
    }

    // A spaced ':' writes a type, an unspaced one a ternary's else; anything
    // else is cons or a record field written the old way.
    fn check_colons(&mut self) -> Result<()> {
        let mut open: Vec<String> = vec![];
        let mut pending = vec![0usize];
        for (n, t) in self.toks.clone().iter().enumerate() {
            let Some(v) = sym(t) else { continue };
            match v {
                "(" | "[" | "{" => {
                    open.push(v.into());
                    pending.push(0);
                    continue;
                }
                ")" | "]" | "}" => {
                    open.pop();
                    if pending.len() > 1 {
                        pending.pop();
                    }
                    continue;
                }
                "?" => {
                    *pending.last_mut().unwrap() += 1;
                    continue;
                }
                ":" => {}
                _ => continue,
            }
            if *pending.last().unwrap() > 0 {
                *pending.last_mut().unwrap() -= 1;
                continue;
            }
            let space = |c: Option<char>| c.is_some_and(char::is_whitespace);
            let before = if t.pos > 0 { self.char_at(t.pos - 1) } else { None };
            if space(before) && space(self.char_at(t.pos + 1)) {
                continue;
            }
            self.seen = t.pos;
            if open.last().map(String::as_str) == Some("[") && space(self.char_at(t.pos + 1)) {
                return Err(self.err("a record's field is written x = 1, or x : T for its type"));
            }
            if let Some(next) = self.toks.get(n + 1).and_then(ident).filter(|n| upper(n)) {
                return Err(self.err(format!("a declaration or an ascription spaces its ':' (x : {})", next)));
            }
            return Err(self.err("cons is '::' (x :: xs); ': T' writes a type (x : T) and ':' a ternary's else (c ? a : b)"));
        }
        Ok(())
    }

    fn parse_cons_pattern(&mut self) -> Result<Pattern> {
        let p = self.parse_pattern()?;
        let t = self.peek();
        if let Some(op) = sym(&t).filter(|o| is_constructor_operator(o)) {
            let op = op.to_string();
            self.next();
            let tail = self.parse_cons_pattern()?;
            return Ok(Pattern::Cons { head: Box::new(p), tail: Box::new(tail), op: if op == "::" { None } else { Some(op.into()) } });
        }
        Ok(p)
    }

    // ---- expressions

    fn parse_expr(&mut self) -> Result<E> {
        self.skip_continuation();
        let start = self.peek().pos;
        let e = self.parse_pipe()?;
        if let Some(text) = self.text.clone() {
            let end = self.peek().pos.max(start + 1);
            crate::ast::record_location(&e, start, end, &text);
        }
        Ok(e)
    }
    fn skip_continuation(&mut self) -> bool {
        let mut j = self.i;
        while j < self.toks.len() && matches!(self.toks[j].tok, Tok::Newline) {
            j += 1;
        }
        if j < self.toks.len() && matches!(self.toks[j].tok, Tok::Indent) {
            self.i = j + 1;
            return true;
        }
        false
    }
    fn continue_line(&mut self, wanted: &dyn Fn(&Token) -> bool) -> bool {
        if !is_layout(&self.peek()) {
            return false;
        }
        let mut j = self.i;
        while j < self.toks.len() && is_layout(&self.toks[j]) {
            j += 1;
        }
        let Some(next) = self.toks.get(j).cloned() else { return false };
        if !wanted(&next) || self.line_indent(&next) <= self.statement_indent || !matches!(self.enclosing(j), '\0' | '{' | '[') {
            return false;
        }
        self.i = j;
        true
    }
    fn skip_layout(&mut self) {
        while matches!(self.peek().tok, Tok::Newline | Tok::Indent) {
            self.next();
        }
    }
    fn parse_pipe(&mut self) -> Result<E> {
        self.parse_operators(0, None)
    }
    fn parse_unary(&mut self) -> Result<E> {
        self.parse_operators(8, None)
    }
    fn branch(&mut self) -> Result<E> {
        let at = self.next_token();
        let start = self.toks[at].pos;
        let e = self.parse_operators(1, None)?;
        if matches!(&*e, Expr::Ternary { .. }) {
            return Err(error::parse("a ternary inside a ternary needs parentheses", start).hint("write `c ? (d ? 1 : 2) : 3`, or `c ? 1 : (d ? 2 : 3)`"));
        }
        Ok(e)
    }
    fn next_token(&self) -> usize {
        let mut j = self.i;
        while is_layout(self.tok(j)) {
            j += 1;
        }
        j
    }

    // Where an expression was written, for a failure or a diagnostic to name.
    fn place(&self, e: &E, start: usize, end: usize) {
        if let Some(text) = &self.text {
            crate::ast::record_location(e, start, end.max(start + 1), text);
        }
    }
    fn parse_operators(&mut self, min_prec: u8, outer: Option<(String, Fixity)>) -> Result<E> {
        let unknown_before = self.unknown_operators;
        let start = self.peek().pos;
        let mut left = self.parse_operand()?;
        loop {
            if self.continue_line(&|x| sym(x).is_some_and(|v| v == "?" || is_operator_name(v))) {
                continue;
            }
            let t = self.peek();
            let Some(v) = sym(&t).map(str::to_string) else { break };
            if v == "?" {
                if min_prec > 1 {
                    break;
                }
                self.next();
                self.skip_layout();
                let saved = self.no_cons;
                self.no_cons = 1;
                let then = self.branch()?;
                self.no_cons = saved;
                self.continue_line(&|x| x.is_sym(":"));
                self.expect_sym(":")?;
                let els = self.branch()?;
                left = rc(Expr::Ternary { cond: left, then, els });
                continue;
            }
            if !is_operator_name(&v) {
                break;
            }
            let after = self.peek_at(1);
            if after.is_sym(")") || after.is_sym("}") {
                break;
            }
            let fixity = self.fixity_of(&v);
            if fixity.prec < min_prec {
                break;
            }
            if self.declared_fixity(&v).is_none() {
                self.unknown_operators += 1;
            }
            if let Some((op, f)) = &outer {
                self.mixable((op, *f), &t)?;
            }
            // (Where the left operand ends: its last token's end.)
            let mut last = self.next_token();
            while last > 0 && (last == self.next_token() || is_layout(&self.toks[last])) {
                last -= 1;
            }
            let left_end = self.toks[last].pos + crate::style::token_length(&self.toks[last]);
            self.next();
            self.skip_continuation();
            let right_start = self.peek().pos;
            let right = self.parse_operators(if fixity.assoc == Assoc::Right { fixity.prec } else { fixity.prec + 1 }, Some((v.clone(), fixity)))?;
            // (The operands' places, for diagnostics such as x / 0 and a
            // failure naming the operand it is in.)
            self.place(&left, start, left_end);
            self.place(&right, right_start, self.tok(self.i).pos);
            left = if v == "$" { rc(Expr::Pipe { f: left, x: right }) } else { binop(&v, left, right) };
            let following = self.peek();
            if let Some(fv) = sym(&following).filter(|o| is_operator_name(o)) {
                if fixity.assoc == Assoc::None && self.declared_fixity(fv).is_some() && self.fixity_of(fv).prec == fixity.prec {
                    return Err(self.err(format!("'{}' is non-associative (infix {}); add parentheses", v, fixity.prec)));
                }
                self.mixable((&v, fixity), &following)?;
            }
        }
        if outer.is_none() && self.unknown_operators > unknown_before {
            if let Expr::Binop { op, l, r, .. } = &*left {
                left = rc(Expr::Binop { op: op.clone(), l: l.clone(), r: r.clone(), reassociate: true });
            }
        }
        Ok(left)
    }

    fn tight_minus(&self, t: &Token) -> bool {
        t.is_sym("-") && !self.char_at(t.pos + 1).is_none_or(|c| c.is_whitespace() || ")]},;".contains(c))
    }
    fn parse_operand(&mut self) -> Result<E> {
        if self.is_sym("-") {
            let t = self.peek();
            if !self.tight_minus(&t) {
                return Err(self.err("write a negation against its operand (-x); a spaced '-' subtracts"));
            }
            self.next();
            let e = self.parse_operators(8, None)?;
            return Ok(rc(Expr::Unop { op: UnOp::Neg, e }));
        }
        if self.is_sym("!") {
            self.next();
            let e = self.parse_operators(8, None)?;
            return Ok(rc(Expr::Unop { op: UnOp::Not, e }));
        }
        self.parse_app()
    }

    fn is_argument(t: &Token) -> bool {
        matches!(&t.tok, Tok::Ident { .. } | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_)) || is_bool_kw(t) || t.is_sym("(") || t.is_sym("[")
    }

    fn parse_app(&mut self) -> Result<E> {
        let start = self.peek().pos;
        let piece = self.parse_primary()?;
        let mut f = self.parse_postfix(piece)?;
        loop {
            let previous = self.tok(self.i.saturating_sub(1)).clone();
            let closed = previous.is_sym("}") || ((previous.is_sym("]") || previous.is_sym(")")) && {
                let mut s = previous.pos;
                while s > 0 && self.src[s - 1] != '\n' {
                    s -= 1;
                }
                self.slice(s, previous.pos).trim().is_empty()
            });
            if !closed {
                self.continue_line(&Parser::is_argument);
            }
            let t = self.peek();
            if matches!(t.tok, Tok::Newline | Tok::Dedent | Tok::Indent | Tok::Eof) || t.is_sym(";") {
                break;
            }
            let prefix = if self.negated(&t) { Some(UnOp::Neg) } else if self.notted(&t) { Some(UnOp::Not) } else { None };
            if let Some(op) = prefix {
                self.next();
                let e = self.parse_piece()?;
                let a = rc(Expr::Unop { op, e });
                self.place(&a, t.pos, self.tok(self.i).pos);
                f = app(f, a);
                self.place(&f, start, self.tok(self.i).pos);
                continue;
            }
            if Parser::is_argument(&t) || t.is_sym("{") {
                let a = self.parse_piece()?;
                self.place(&a, t.pos, self.tok(self.i).pos);
                f = app(f, a);
                self.place(&f, start, self.tok(self.i).pos);
            } else {
                break;
            }
        }
        Ok(f)
    }
    fn parse_piece(&mut self) -> Result<E> {
        let piece = self.parse_primary()?;
        self.parse_postfix(piece)
    }

    fn parse_postfix(&mut self, mut e: E) -> Result<E> {
        while self.is_sym(".") {
            self.next();
            let t = self.peek();
            if t.is_sym("{") || t.is_sym("(") {
                let argument = self.parse_primary()?;
                let end = self.toks[self.i - 1].pos;
                let field = self.slice(t.pos, end + 1);
                e = rc(Expr::RecordAccess { rec: e, field: field.into(), argument: Some(argument), scoped: true });
            } else if t.is_sym("[") {
                let bracket_start = self.i;
                let values = self.parse_primary()?;
                let bracket_end = self.i;
                self.i = bracket_start;
                self.next();
                self.skip_nl();
                let entries = self.attempt(|p| {
                    let mut entries = vec![];
                    while !p.is_sym("]") {
                        let key = p.parse_entry_key()?;
                        if p.eat_sym("=") {
                            entries.push(Entry::Renamed(p.parse_entry_key()?, key));
                        } else {
                            entries.push(Entry::Key(key));
                        }
                        p.skip_list_separators();
                        if p.is_sym("]") {
                            break;
                        }
                        if matches!(p.peek().tok, Tok::Eof) {
                            return Err(p.err("unexpected end of file inside pluck"));
                        }
                    }
                    p.next();
                    let keys = entries.iter().filter(|x| matches!(x, Entry::Key(_))).count();
                    if keys != 0 && keys != entries.len() {
                        return Err(p.err("a selection cannot mix bare names and 'name = field' pairs"));
                    }
                    Ok(entries)
                });
                self.i = bracket_end;
                let quoted = entries.is_some();
                e = rc(Expr::Pluck { rec: e, entries: entries.unwrap_or_default(), values: Some(values), quoted });
            } else {
                let key_start = self.i;
                let field = if let Tok::Str(s) = &t.tok {
                    self.next();
                    s.clone()
                } else {
                    self.parse_key()?
                };
                let key_end = self.i;
                let mut argument = None;
                if matches!(t.tok, Tok::Ident { .. } | Tok::Str(_)) {
                    self.i = key_start;
                    argument = Some(self.parse_primary()?);
                    self.i = key_end;
                }
                e = rc(Expr::RecordAccess { rec: e, field: field.into(), argument, scoped: false });
            }
        }
        Ok(e)
    }

    fn parse_key(&mut self) -> Result<String> {
        let t = self.next();
        if t.is_sym("(") {
            let mut closes = vec![")"];
            while !closes.is_empty() {
                let token = self.next();
                if matches!(token.tok, Tok::Eof) {
                    return Err(self.err("unclosed parenthesized field name"));
                }
                let Some(v) = sym(&token) else { continue };
                match v {
                    "(" => closes.push(")"),
                    "[" => closes.push("]"),
                    "{" => closes.push("}"),
                    ")" | "]" | "}" => {
                        if Some(v) != closes.pop() {
                            return Err(self.err("mismatched delimiter in field name"));
                        }
                        if closes.is_empty() {
                            return Ok(self.slice(t.pos, token.pos + 1));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.key_tok(&t)
    }
    fn parse_entry_key(&mut self) -> Result<String> {
        let t = self.next();
        match ident(&t) {
            Some(n) => Ok(n.into()),
            None => Err(self.err("expected a field name")),
        }
    }
    fn is_keyed_entry(&self) -> bool {
        ident(self.peek_at(0)).is_some() && self.is_sym_at(1, "=")
    }
    fn key_tok(&self, t: &Token) -> Result<String> {
        match &t.tok {
            Tok::Ident { name, .. } => Ok(name.clone()),
            Tok::Str(s) => Err(self.err(format!("a field that is not a name is written in backticks: `{}`", s))),
            Tok::Int(_) | Tok::Float(_) => {
                let n = tok_text(t);
                Err(self.err(format!("a field is a name: write .`{}` for the field named {}, or apply to {} for an index", n, n, n)))
            }
            _ => Err(self.err(format!("expected a field name after '.' (got '{}')", tok_text(t)))),
        }
    }
    fn skip_list_separators(&mut self) {
        loop {
            let t = self.peek();
            if t.is_sym(",") || matches!(t.tok, Tok::Newline | Tok::Dedent) {
                self.next();
                continue;
            }
            break;
        }
    }
    fn arrow_before(&self, _close: &str, symbol: &str) -> bool {
        let mut depth = 0i32;
        for j in self.i..self.toks.len() {
            let t = &self.toks[j];
            if matches!(t.tok, Tok::Eof) {
                return false;
            }
            let Some(v) = sym(t) else { continue };
            match v {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                _ if v == symbol && depth == 0 => return true,
                ":" if depth == 0 => return false,
                _ => {}
            }
        }
        false
    }
    fn arrow_on_line(&self) -> bool {
        let mut depth = 0i32;
        for j in self.i..self.toks.len() {
            let t = &self.toks[j];
            if matches!(t.tok, Tok::Eof) || (depth == 0 && is_layout(t)) {
                return false;
            }
            let Some(v) = sym(t) else { continue };
            match v {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                "->" if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    fn parse_primary(&mut self) -> Result<E> {
        let t = self.peek();
        if self.no_lambda == 0 && Parser::starts_param(&t) && self.arrow_on_line() {
            if let Some((params, guard)) = self.attempt(|p| p.lambda_header()) {
                self.skip_continuation();
                let body = if self.is_sym("{") { self.parse_primary()? } else { self.parse_expr()? };
                let names: Vec<Rc<str>> = params.iter().filter_map(|p| if let Pattern::Var(n) = p { Some(n.clone()) } else { None }).collect();
                if guard.is_none() && names.len() == params.len() && names.iter().collect::<HashSet<_>>().len() == names.len() {
                    return Ok(rc(Expr::Lambda { params: names, body }));
                }
                return Ok(rc(Expr::PatternLambda { params, body, guard }));
            }
        }
        match &t.tok {
            Tok::Int(_) | Tok::Float(_) => {
                self.next();
                let value = match &t.tok {
                    Tok::Int(v) => Numeric::Int(v.clone()),
                    Tok::Float(v) => Numeric::Float(*v),
                    _ => unreachable!(),
                };
                if self.eat_sym("@") {
                    let neg = self.eat_sym("-");
                    if !neg {
                        self.eat_sym("+");
                    }
                    let angle = self.next();
                    let a = match &angle.tok {
                        Tok::Int(v) => Numeric::Int(v.clone()),
                        Tok::Float(v) => Numeric::Float(*v),
                        _ => return Err(self.err("polar angle must be a numeric literal")),
                    };
                    let a = if neg { crate::numbers::negate(&a) } else { a };
                    return Ok(rc(Expr::Numeric(make_polar(&value, &a)?)));
                }
                let suffix = self.peek();
                if ident(&suffix) == Some("i") && !self.slice(t.pos, suffix.pos).chars().any(char::is_whitespace) {
                    self.next();
                    return Ok(rc(Expr::Numeric(complex(Numeric::Int(BigInt::zero()), value)?)));
                }
                Ok(rc(match &t.tok {
                    Tok::Int(v) => Expr::Int(v.clone()),
                    Tok::Float(v) => Expr::Float(*v),
                    _ => unreachable!(),
                }))
            }
            Tok::Str(s) => {
                self.next();
                Ok(rc(Expr::Str(s.as_str().into())))
            }
            Tok::Char(c) => {
                self.next();
                Ok(rc(Expr::Char(*c)))
            }
            Tok::Ident { name, .. } => {
                self.next();
                Ok(if name == "_" { rc(Expr::Placeholder) } else { var(name) })
            }
            Tok::Kw(v) => {
                self.next();
                match v.as_str() {
                    "True" => Ok(rc(Expr::Bool(true))),
                    "False" => Ok(rc(Expr::Bool(false))),
                    _ => Err(self.err(format!("unexpected keyword '{}'", v))),
                }
            }
            Tok::Sym(v) => match v.as_str() {
                "=" => {
                    let mut s = t.pos;
                    while s > 0 && self.src[s - 1] != '\n' {
                        s -= 1;
                    }
                    let before = self.slice(s, t.pos).trim().to_string();
                    Err(self.err(if before.is_empty() {
                        "expected a name or a pattern before '='".to_string()
                    } else {
                        format!("`{}` is neither a name to define nor a pattern: a definition starts with a name (f 1 = 1), a pattern binding with a pattern ([a,b] = xs)", before)
                    }))
                }
                "(" | "{" => self.parse_group(&t),
                "[" => self.parse_list(),
                _ => Err(self.err(format!("unexpected '{}'", v))),
            },
            _ => Err(self.err(format!("unexpected '{}'", tok_text(&t)))),
        }
    }

    fn parse_group(&mut self, t: &Token) -> Result<E> {
        let open_char = if t.is_sym("(") { '(' } else { '{' };
        let close = if open_char == '(' { ")" } else { "}" };
        self.next();
        if self.is_sym(close) {
            self.next();
            return Ok(rc(Expr::Block { stmts: vec![], style: open_char }));
        }
        if let Some(sec) = self.try_operator_section(close) {
            return Ok(sec);
        }
        if self.is_sym(",") {
            return Err(self.err("tuples are not supported; use a list [a, b, ...] instead"));
        }
        let mut stmts: Vec<E> = vec![];
        let multiline_brace = open_char == '{' && matches!(self.peek().tok, Tok::Newline);
        if multiline_brace {
            while matches!(self.peek().tok, Tok::Newline) {
                self.next();
            }
            if !matches!(self.peek().tok, Tok::Indent) {
                return Err(self.err("a { block body must be indented by 4 spaces when { is followed by a newline"));
            }
            self.next();
        }
        let outer_indent = self.statement_indent;
        let mut ascribing = false;
        loop {
            if self.is_sym(";") {
                self.next();
                continue;
            }
            while matches!(self.peek().tok, Tok::Newline) {
                self.next();
            }
            while matches!(self.peek().tok, Tok::Dedent) {
                self.next();
            }
            if self.is_sym(close) {
                let c = self.peek();
                if multiline_brace && self.line_indent(&c) != self.line_indent(t) {
                    return Err(self.err("closing } must align with the line containing {"));
                }
                self.statement_indent = outer_indent;
                self.next();
                self.apply_declarations_block(&mut stmts)?;
                if let Some(last) = stmts.last() {
                    if matches!(&**last, Expr::PatDef { eager: true, .. }) {
                        return Err(self.err("the last statement of a do-block must be an expression: write m, not x <- m"));
                    }
                }
                if ascribing {
                    return Ok(stmts[0].clone());
                }
                return Ok(rc(Expr::Block { stmts, style: if close == ")" { '(' } else { '{' } }));
            }
            let tb = self.peek();
            self.statement_indent = self.line_indent(&tb);
            if matches!(tb.tok, Tok::Eof) {
                return Err(self.err("unexpected end of file inside group"));
            }
            if multiline_brace && self.line_indent(&tb) != self.line_indent(t) + 4 {
                return Err(self.err("block statements must be indented exactly 4 spaces from the opening line"));
            }
            if matches!(tb.tok, Tok::Indent) {
                return Err(self.err("block statements must stay at one indentation level"));
            }
            if tb.is_sym(",") && open_char == '(' {
                return Err(self.err("tuples are not supported; use a list [a, b, ...] instead"));
            }
            if self.skip_fixity_declaration() {
                continue;
            }
            if self.is_declaration(open_char == '(' && stmts.is_empty())? {
                let marker = self.parse_declaration()?;
                stmts.push(marker);
                continue;
            }
            if let Some((name, clauses)) = self.try_operator_definition() {
                stmts.push(rc(Expr::StmDef { name, clauses, declared: false }));
                continue;
            }
            if self.is_type_declaration() {
                let def = self.parse_type_declaration()?;
                stmts.push(rc(Expr::TypeDef(def)));
                continue;
            }
            if self.is_opening() {
                let opened = self.parse_opening()?;
                stmts.extend(opened);
                continue;
            }
            if let Some(paired) = self.paired_defs()? {
                for (name, clauses) in paired {
                    stmts.push(rc(Expr::StmDef { name, clauses, declared: false }));
                }
            } else if self.is_eager_binding() {
                let b = self.parse_eager_binding()?;
                stmts.push(b);
            } else if self.is_field_assign_start() {
                let b = self.parse_field_assign()?;
                stmts.push(b);
            } else if self.is_pat_binding() {
                let b = self.parse_pat_binding()?;
                stmts.push(b);
            } else if self.is_type_alone() {
                return Err(self.type_alone_error());
            } else if self.is_def() {
                match self.parse_definition(tb.pos, &mut stmts)? {
                    Made::Type(def) => self.declare_into_block(&mut stmts, def)?,
                    Made::Def(name, clauses) => join_stmt(&mut stmts, &name, clauses, false),
                }
            } else {
                let e = match self.try_item_assign()? {
                    Some(e) => e,
                    None => self.parse_delimited_expr()?,
                };
                stmts.push(e);
            }
            if close == ")" && stmts.len() == 1 && self.is_sym(":") {
                let colon = self.next();
                stmts[0] = self.ascription(stmts[0].clone(), &colon, Until::Group)?;
                ascribing = true;
            }
        }
    }

    fn parse_list(&mut self) -> Result<E> {
        self.next();
        self.skip_nl();
        if self.is_sym("]") {
            self.next();
            return Ok(list(vec![]));
        }
        if !self.is_opening() {
            let save = self.i;
            if let Some(range) = self.attempt(|p| p.try_range()) {
                if let Some(r) = range {
                    return Ok(r);
                }
            }
            self.i = save;
        }
        let mut es: Vec<E> = vec![];
        loop {
            let first = self.peek();
            let operator = if self.skip_fixity_declaration() { None } else { self.item(&first, |p| Ok(p.try_operator_definition()))? };
            if let Some((name, clauses)) = operator {
                es.push(rc(Expr::StmDef { name, clauses, declared: false }));
            } else if self.is_type_declaration() {
                let def = self.item(&first, |p| p.parse_type_declaration())?;
                es.push(rc(Expr::TypeDef(def)));
            } else if self.is_sym("]") || matches!(self.peek().tok, Tok::Newline | Tok::Dedent) {
                // a fixity declaration alone
            } else if self.is_opening() {
                let opened = self.item(&first, |p| p.parse_opening())?;
                es.extend(opened);
            } else {
                let t = self.peek();
                let e = self.item(&t, |p| {
                    if p.is_field_declaration() {
                        p.parse_field_declaration()
                    } else if p.is_eager_binding() {
                        p.parse_eager_binding()
                    } else if p.is_pat_binding() {
                        p.parse_pat_binding()
                    } else if p.is_def() {
                        p.parse_block_def()
                    } else {
                        p.parse_delimited_expr()
                    }
                })?;
                es.push(e);
            }
            self.skip_list_separators();
            if self.is_sym("]") {
                self.next();
                if let Some(record) = record_of(&es) {
                    return Ok(record);
                }
                return Ok(list(es));
            }
            if matches!(self.peek().tok, Tok::Eof) {
                return Err(self.err("unexpected end of file inside list literal"));
            }
        }
    }

    // [a..b] [a..] [a,b..c] [a,b..]; Ok(None) where it is no range.
    fn try_range(&mut self) -> Result<Option<E>> {
        let lo = self.parse_operators(6, None)?;
        if self.is_sym("..") {
            self.next();
            if self.is_sym("]") {
                self.next();
                return Ok(Some(rc(Expr::Range { lo, second: None, hi: None })));
            }
            let hi = self.parse_operators(6, None)?;
            self.expect_sym("]")?;
            if let (Expr::Char(a), Expr::Char(b)) = (&*lo, &*hi) {
                let (start, end) = (*a as i64, *b as i64);
                let step = if start <= end { 1 } else { -1 };
                let mut s = String::new();
                let mut cp = start;
                while if step > 0 { cp <= end } else { cp >= end } {
                    if let Some(c) = char::from_u32(cp as u32) {
                        s.push(c);
                    }
                    cp += step;
                }
                return Ok(Some(rc(Expr::Str(s.into()))));
            }
            return Ok(Some(rc(Expr::Range { lo, second: None, hi: Some(hi) })));
        }
        let n1 = self.peek_at(1).clone();
        if self.is_sym(",") && !matches!(n1.tok, Tok::Newline | Tok::Dedent) && !n1.is_sym("]") {
            let save2 = self.i;
            self.next();
            if let Some(Some(r)) = self.attempt(|p| {
                let second = p.parse_operators(6, None)?;
                if p.is_sym("..") {
                    p.next();
                    if p.is_sym("]") {
                        p.next();
                        return Ok(Some(rc(Expr::Range { lo: lo.clone(), second: Some(second), hi: None })));
                    }
                    let hi = p.parse_operators(6, None)?;
                    p.expect_sym("]")?;
                    return Ok(Some(rc(Expr::Range { lo: lo.clone(), second: Some(second), hi: Some(hi) })));
                }
                Ok(None)
            }) {
                return Ok(Some(r));
            }
            self.i = save2;
        }
        Ok(None)
    }

    fn item<T>(&mut self, first: &Token, parse: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        let outer = self.statement_indent;
        self.statement_indent = self.line_indent(first);
        let r = parse(self);
        self.statement_indent = outer;
        r
    }
    fn parse_delimited_expr(&mut self) -> Result<E> {
        let (saved, saved_cons) = (self.no_lambda, self.no_cons);
        self.no_lambda = 0;
        self.no_cons = 0;
        let r = self.parse_expr();
        self.no_lambda = saved;
        self.no_cons = saved_cons;
        r
    }

    fn lambda_header(&mut self) -> Result<(Vec<Pattern>, Option<E>)> {
        let t = self.peek();
        if !Parser::starts_param(&t) {
            return Err(self.err("expected lambda parameters"));
        }
        let mut params = vec![self.lambda_param()?];
        while self.is_sym(",") && self.enclosing(self.i) != '[' {
            self.next();
            params.push(self.lambda_param()?);
        }
        let mut guard = None;
        if self.eat_sym("|") {
            guard = Some(self.with_no_lambda(|p| p.parse_pipe())?);
        }
        self.expect_sym("->")?;
        Ok((params, guard))
    }
    fn typed_run(&mut self, open: bool) -> Option<Pattern> {
        let mut pieces: Vec<E> = vec![];
        let mut n = if open { 1 } else { 0 };
        loop {
            let w = self.peek_at(n).clone();
            let e = match &w.tok {
                Tok::Ident { name, .. } if lower(name) => Some(var(name)),
                _ if pieces.is_empty() => None,
                Tok::Int(v) => Some(rc(Expr::Int(v.clone()))),
                Tok::Float(v) => Some(rc(Expr::Float(*v))),
                Tok::Str(s) => Some(rc(Expr::Str(s.as_str().into()))),
                Tok::Char(c) => Some(rc(Expr::Char(*c))),
                _ => None,
            };
            match e {
                Some(e) => pieces.push(e),
                None => break,
            }
            n += 1;
        }
        let end = self.peek_at(n).clone();
        let value = pieces.last().cloned();
        let ends = match sym(&end) {
            Some(v) => if open { v == ")" } else { ["->", ",", "|"].contains(&v) },
            None => false,
        };
        let Some(value) = value else { return None };
        let Expr::Var(vname) = &*value else { return None };
        if pieces.len() < 3 || !ends {
            return None;
        }
        for _ in 0..n + if open { 1 } else { 0 } {
            self.next();
        }
        let mut type_ = pieces[0].clone();
        for a in &pieces[1..pieces.len() - 1] {
            type_ = app(type_, a.clone());
        }
        Some(Pattern::Schema { type_, value: Box::new(Pattern::Var(vname.clone())), written_first: None })
    }
    fn lambda_param(&mut self) -> Result<Pattern> {
        let t = self.peek();
        let next = self.peek_at(1).clone();
        if !t.is_sym("(") {
            if let Some(run) = self.typed_run(false) {
                return Ok(run);
            }
        }
        if ident(&t).is_some_and(|n| lower(n) || n == "_") && Parser::starts_param(&next) {
            self.next();
            let n = ident(&t).unwrap();
            let type_ = if n == "_" { rc(Expr::Placeholder) } else { var(n) };
            let value = self.parse_cons_pattern()?;
            return Ok(Pattern::Schema { type_, value: Box::new(value), written_first: None });
        }
        self.parse_cons_pattern()
    }
    fn enclosing(&mut self, i: usize) -> char {
        if self.enclosing_cache.is_none() {
            let mut open: Vec<char> = vec![];
            let mut cache = vec![];
            for t in self.toks.iter() {
                cache.push(open.last().copied().unwrap_or('\0'));
                if let Some(v) = sym(t) {
                    match v {
                        "(" | "[" | "{" => open.push(v.chars().next().unwrap()),
                        ")" | "]" | "}" => {
                            open.pop();
                        }
                        _ => {}
                    }
                }
            }
            self.enclosing_cache = Some(cache);
        }
        self.enclosing_cache.as_ref().unwrap().get(i).copied().unwrap_or('\0')
    }

    fn starts_pat_binding(&mut self) -> bool {
        let t = self.peek();
        if t.is_sym("[") {
            return true;
        }
        let after = self.peek_at(1).clone();
        if (matches!(t.tok, Tok::Int(_) | Tok::Float(_) | Tok::Char(_) | Tok::Str(_)) || is_bool_kw(&t)) && after.is_sym("=") {
            return true;
        }
        let cons_after = |p: &Parser, n: usize| sym(p.peek_at(n)).is_some_and(is_constructor_operator);
        if t.is_sym("(") || t.is_sym("{") {
            let (n1, n2) = (self.peek_at(1).clone(), self.peek_at(2).clone());
            return ident(&n1).is_some_and(|n| upper(n) || cons_after(self, 2) || n2.is_sym(":"));
        }
        ident(&t).is_some_and(|n| upper(n) || after.is_sym(".") || sym(&after).is_some_and(is_constructor_operator))
    }

    fn is_field_assign_start(&mut self) -> bool {
        if ident(&self.peek()).is_none() {
            return false;
        }
        let saved = self.i;
        let r = (|| -> Result<bool> {
            self.next();
            if !self.eat_sym(".") {
                return Ok(false);
            }
            if self.is_sym("[") {
                self.parse_assign_entries()?;
            } else {
                self.parse_key()?;
                while self.eat_sym(".") {
                    if self.is_sym("[") {
                        self.parse_assign_entries()?;
                        break;
                    }
                    self.parse_key()?;
                }
            }
            Ok(self.is_sym("="))
        })();
        self.i = saved;
        r.unwrap_or(false)
    }

    fn parse_field_assign(&mut self) -> Result<E> {
        let start = self.i;
        let mut pattern = None;
        let mut pattern_end = None;
        if let Some(p) = self.attempt(|p| p.parse_pattern()) {
            if self.is_sym("=") {
                pattern_end = Some(self.i);
            }
            pattern = Some(p);
        }
        self.i = start;
        let nt = self.next();
        let name = match ident(&nt) {
            Some(n) => n.to_string(),
            None => return Err(self.err("expected a name before '.'")),
        };
        self.next();
        let mut entries: Vec<String> = vec![];
        let mut aliases: Vec<String> = vec![];
        let mut path: Vec<String> = vec![];
        while !self.is_sym("[") {
            if self.is_sym("(") || self.is_sym("{") {
                let message = "scoped record expressions are not assignment targets; use a string key";
                if let (Some(p @ Pattern::As { .. }), Some(end)) = (&pattern, pattern_end) {
                    self.i = end;
                    self.expect_sym("=")?;
                    let value = self.parse_def_body("=")?;
                    return Ok(rc(Expr::PatDef { pattern: p.clone(), value: value.clone(), eager: false, update: Some(Update { name: name.clone(), value, error: Some(message.into()) }) }));
                }
                return Err(self.err(message));
            }
            let saved = self.i;
            let key = self.parse_key()?;
            if !self.eat_sym(".") {
                self.i = saved;
                break;
            }
            path.push(key);
        }
        let bracketed = self.is_sym("[");
        let mut types: Vec<Option<E>> = vec![];
        if bracketed {
            let (e, a, t) = self.parse_assign_entries()?;
            entries = e;
            aliases = a;
            types = t;
        } else {
            entries.push(self.parse_key()?);
        }
        self.expect_sym("=")?;
        let rhs = self.parse_def_body("=")?;
        if !aliases.is_empty() && aliases.len() != entries.len() {
            return Err(self.err("cannot mix renamed and unnamed assignment entries"));
        }
        if types.iter().any(Option::is_some) {
            let value = self.typed_assignment(&name, &path, rhs, &entries, &aliases, &types);
            return Ok(rc(Expr::PatDef { pattern: pvar(&name), value, eager: false, update: None }));
        }
        if bracketed && entries.iter().any(|e| e == "_") {
            return self.discarding_assignment(&name, &path, rhs, &entries, &aliases);
        }
        if bracketed && aliases.is_empty() {
            if let Expr::List { v, .. } = &*rhs {
                if v.len() != entries.len() {
                    let s = |n: usize| if n == 1 { "" } else { "s" };
                    return Err(self.err(format!("{} field{} need {} value{} (got {})", entries.len(), s(entries.len()), entries.len(), s(entries.len()), v.len())));
                }
            }
        }
        let value = if bracketed { rhs.clone() } else { list(vec![rhs.clone()]) };
        let update = rc(Expr::SetFields {
            rec: var(&name),
            entries,
            value,
            path: if path.is_empty() { None } else { Some(path) },
            aliases: if aliases.is_empty() { None } else { Some(aliases) },
        });
        Ok(match pattern {
            Some(p @ Pattern::As { .. }) => rc(Expr::PatDef { pattern: p, value: rhs, eager: false, update: Some(Update { name, value: update, error: None }) }),
            _ => rc(Expr::PatDef { pattern: pvar(&name), value: update, eager: false, update: None }),
        })
    }

    fn discarding_assignment(&mut self, name: &str, path: &[String], rhs: E, entries: &[String], aliases: &[String]) -> Result<E> {
        if !aliases.is_empty() {
            return Err(self.err("a renamed selection names each field it sets; write the fields it sets"));
        }
        let kept: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| *e != "_").map(|(n, _)| n).collect();
        let held = self.fresh_name();
        let from = var(&held);
        let literal = match &*rhs {
            Expr::List { v, .. } if v.len() == entries.len() => Some(v.clone()),
            _ => None,
        };
        if kept.is_empty() {
            return Ok(rc(Expr::PatDef { pattern: Pattern::Wildcard, value: rhs, eager: false, update: None }));
        }
        let value = list(kept.iter().map(|&n| match &literal {
            Some(l) => l[n].clone(),
            None => app(from.clone(), rc(Expr::Int(BigInt::from_i64(n as i64)))),
        }).collect());
        let update = rc(Expr::SetFields { rec: var(name), entries: kept.iter().map(|&n| entries[n].clone()).collect(), value, path: if path.is_empty() { None } else { Some(path.to_vec()) }, aliases: None });
        let value = if literal.is_some() {
            update
        } else {
            rc(Expr::Block { stmts: vec![rc(Expr::StmDef { name: held.as_str().into(), clauses: vec![Clause { params: vec![], body: rhs, guard: None }], declared: false }), update], style: '(' })
        };
        Ok(rc(Expr::PatDef { pattern: pvar(name), value, eager: false, update: None }))
    }

    fn parse_assign_entries(&mut self) -> Result<(Vec<String>, Vec<String>, Vec<Option<E>>)> {
        let (mut entries, mut aliases, mut types) = (vec![], vec![], vec![]);
        self.expect_sym("[")?;
        self.skip_nl();
        while !self.is_sym("]") {
            entries.push(self.parse_entry_key()?);
            types.push(if self.eat_sym(":") {
                let end = self.type_end(Until::Item).0;
                Some(self.type_expr(end)?)
            } else {
                None
            });
            if self.eat_sym("=") {
                aliases.push(self.parse_entry_key()?);
            }
            self.skip_list_separators();
            if self.is_sym("]") {
                break;
            }
            if matches!(self.peek().tok, Tok::Eof) {
                return Err(self.err("unexpected end of file inside field-assignment entries"));
            }
        }
        self.next();
        Ok((entries, aliases, types))
    }

    fn typed_assignment(&mut self, name: &str, path: &[String], rhs: E, entries: &[String], aliases: &[String], types: &[Option<E>]) -> E {
        let held = self.fresh_name();
        let from = var(&held);
        let literal = match &*rhs {
            Expr::List { v, .. } if aliases.is_empty() && v.len() == entries.len() => Some(v.clone()),
            _ => None,
        };
        let given = |n: usize| -> E {
            match &literal {
                Some(l) => l[n].clone(),
                None if !aliases.is_empty() => rc(Expr::RecordAccess { rec: from.clone(), field: aliases[n].as_str().into(), argument: None, scoped: false }),
                None => app(from.clone(), rc(Expr::Int(BigInt::from_i64(n as i64)))),
            }
        };
        let mut target = var(name);
        for field in path {
            target = rc(Expr::RecordAccess { rec: target, field: field.as_str().into(), argument: None, scoped: false });
        }
        let mut fields: Vec<(Rc<str>, E)> = vec![("_".into(), target)];
        let mut declared = vec![];
        for (n, entry) in entries.iter().enumerate() {
            if let Some(t) = &types[n] {
                let fresh = self.fresh_name();
                fields.push((entry.as_str().into(), ascribed(given(n), t.clone(), fresh)));
                declared.push(entry.as_str().into());
            }
        }
        let rest: Vec<(String, usize)> = entries.iter().enumerate().filter(|(n, _)| types[*n].is_none()).map(|(n, e)| (e.clone(), n)).collect();
        let copy = rc(Expr::Record { v: fields, items: None, declared: Some(declared) });
        let updated = if rest.is_empty() {
            copy
        } else if !aliases.is_empty() {
            rc(Expr::SetFields {
                rec: copy,
                entries: rest.iter().map(|(e, _)| e.clone()).collect(),
                aliases: Some(rest.iter().map(|(_, n)| aliases[*n].clone()).collect()),
                value: rc(Expr::Record { v: rest.iter().map(|(_, n)| (aliases[*n].as_str().into(), given(*n))).collect(), items: None, declared: None }),
                path: None,
            })
        } else {
            rc(Expr::SetFields { rec: copy, entries: rest.iter().map(|(e, _)| e.clone()).collect(), value: list(rest.iter().map(|(_, n)| given(*n)).collect()), path: None, aliases: None })
        };
        let placed = if !path.is_empty() {
            rc(Expr::SetFields {
                rec: var(name),
                entries: vec![path[path.len() - 1].clone()],
                value: list(vec![updated]),
                path: if path.len() > 1 { Some(path[..path.len() - 1].to_vec()) } else { None },
                aliases: None,
            })
        } else {
            updated
        };
        if literal.is_some() {
            placed
        } else {
            rc(Expr::Block { stmts: vec![rc(Expr::StmDef { name: held.as_str().into(), clauses: vec![Clause { params: vec![], body: rhs, guard: None }], declared: false }), placed], style: '(' })
        }
    }

    fn is_opening(&self) -> bool {
        let at = if ident(self.peek_at(0)).is_some() && self.is_sym_at(1, ".") { 2 } else { 0 };
        self.is_sym_at(at, "[") && self.is_sym_at(at + 1, "..") && self.is_sym_at(at + 2, "]") && (self.is_sym_at(at + 3, "=") || self.is_sym_at(at + 3, "<-"))
    }
    fn parse_opening(&mut self) -> Result<Vec<E>> {
        let named = ident(self.peek_at(0)).map(str::to_string);
        if named.is_some() {
            self.next();
            self.next();
        }
        self.next();
        self.next();
        self.next();
        let eager = self.next().is_sym("<-");
        let value = self.parse_def_body(if eager { "<-" } else { "=" })?;
        if !eager && named.is_none() {
            return Ok(vec![opening(value)]);
        }
        let name = match named {
            Some(n) => n,
            None => self.fresh_name(),
        };
        let bound = if eager {
            rc(Expr::PatDef { pattern: pvar(&name), value, eager: true, update: None })
        } else {
            rc(Expr::StmDef { name: name.as_str().into(), clauses: vec![Clause { params: vec![], body: value, guard: None }], declared: false })
        };
        Ok(vec![bound, opening(var(&name))])
    }

    fn is_eager_binding(&mut self) -> bool {
        let saved = self.i;
        let r = self.parse_cons_pattern().map(|_| self.is_sym("<-")).unwrap_or(false);
        self.i = saved;
        r
    }
    fn parse_eager_binding(&mut self) -> Result<E> {
        let pattern = self.parse_cons_pattern()?;
        self.expect_sym("<-")?;
        let value = self.parse_def_body("<-")?;
        Ok(rc(Expr::PatDef { pattern, value, eager: true, update: None }))
    }

    fn is_pat_binding(&mut self) -> bool {
        if !self.starts_pat_binding() {
            return false;
        }
        let t = self.peek();
        let n1 = self.peek_at(1).clone();
        let capitalized = ident(&t).is_some_and(upper) && !(n1.is_sym(".") || sym(&n1).is_some_and(is_constructor_operator));
        if capitalized {
            return false;
        }
        let save = self.i;
        let (nl, nc, si) = (self.no_lambda, self.no_cons, self.statement_indent);
        let r = (|| -> Result<bool> {
            let p = self.parse_cons_pattern()?;
            if matches!(p, Pattern::Var(_)) || !self.is_sym("=") {
                return Ok(false);
            }
            self.next();
            Ok(!holds_placeholder(&*self.parse_expr()?))
        })();
        self.i = save;
        self.no_lambda = nl;
        self.no_cons = nc;
        self.statement_indent = si;
        r.unwrap_or(false)
    }
    fn parse_pat_binding(&mut self) -> Result<E> {
        let pattern = self.parse_cons_pattern()?;
        self.expect_sym("=")?;
        let value = self.parse_def_body("=")?;
        let update = match &pattern {
            Pattern::As { left, .. } => match &**left {
                Pattern::Var(n) => Some(Update { name: n.to_string(), value: value.clone(), error: Some("this dotted pattern is not a field-update target".into()) }),
                _ => None,
            },
            _ => None,
        };
        Ok(rc(Expr::PatDef { pattern, value, eager: false, update }))
    }

    fn operator_body(op: &str, l: E, r: E) -> E {
        if op == "$" { rc(Expr::Pipe { f: l, x: r }) } else { binop(op, l, r) }
    }
    fn try_operator_section(&mut self, close: &str) -> Option<E> {
        let save = self.i;
        let t = self.peek();
        let lone = self.is_sym_at(1, close);
        if let Some(op) = sym(&t).filter(|o| is_operator_name(o)).map(str::to_string) {
            if !self.tight_minus(&t) {
                if lone {
                    self.next();
                    self.next();
                    return Some(var(&op));
                }
                let r = self.attempt(|p| {
                    p.next();
                    let start = p.peek().pos;
                    let operand = p.parse_unary()?;
                    let end = p.peek().pos;
                    p.place(&operand, start, end);
                    p.expect_sym(close)?;
                    Ok(rc(Expr::Lambda { params: vec!["$S".into()], body: Parser::operator_body(&op, var("$S"), operand) }))
                });
                if r.is_some() {
                    return r;
                }
                self.i = save;
            }
        }
        let r = self.attempt(|p| {
            let start = p.peek().pos;
            let operand = p.parse_unary()?;
            let op = p.peek();
            p.place(&operand, start, op.pos);
            if let Some(o) = sym(&op).filter(|o| is_operator_name(o)) {
                if p.is_sym_at(1, close) {
                    let o = o.to_string();
                    p.next();
                    p.next();
                    return Ok(Some(rc(Expr::Lambda { params: vec!["$S".into()], body: Parser::operator_body(&o, operand, var("$S")) })));
                }
            }
            Ok(None)
        });
        if let Some(Some(e)) = r {
            return Some(e);
        }
        self.i = save;
        None
    }

    fn skip_fixity_declaration(&mut self) -> bool {
        if !is_fixity_start(&self.toks, self.i.min(self.toks.len() - 1)) {
            return false;
        }
        self.i += 2;
        while sym(&self.peek()).is_some_and(is_operator_name) {
            self.next();
        }
        true
    }

    fn try_operator_definition(&mut self) -> Option<(Rc<str>, Vec<Clause>)> {
        let save = self.i;
        let (t, op, close, eq) = (self.peek_at(0).clone(), self.peek_at(1).clone(), self.peek_at(2).clone(), self.peek_at(3).clone());
        if t.is_sym("(") && sym(&op).is_some_and(is_operator_name) && close.is_sym(")") && eq.is_sym("=") {
            self.i += 4;
            let name: Rc<str> = sym(&op).unwrap().into();
            match self.parse_def_body("=") {
                Ok(body) => return Some((name, vec![Clause { params: vec![], body, guard: None }])),
                Err(_) => {
                    self.i = save;
                    return None;
                }
            }
        }
        let r = self.attempt(|p| {
            let left = p.parse_pattern_atom()?;
            let name = p.peek();
            if let Some(n) = sym(&name).filter(|n| is_operator_name(n) && !is_constructor_operator(n)) {
                let n = n.to_string();
                p.next();
                let right = p.parse_pattern_atom()?;
                if p.is_sym("=") && !p.negated(&name) {
                    p.next();
                    let body = p.parse_def_body("=")?;
                    return Ok(Some((n.as_str().into(), vec![Clause { params: vec![left, right], body, guard: None }])));
                }
            }
            Ok(None)
        });
        match r {
            Some(Some(d)) => Some(d),
            _ => {
                self.i = save;
                None
            }
        }
    }

    fn negated(&self, t: &Token) -> bool {
        t.is_sym("-") && self.tight_minus(t) && t.pos > 0 && self.char_at(t.pos - 1).is_some_and(char::is_whitespace)
    }
    fn notted(&self, t: &Token) -> bool {
        t.is_sym("!") && self.char_at(t.pos + 1).is_some_and(|c| !c.is_whitespace()) && t.pos > 0 && self.char_at(t.pos - 1).is_some_and(char::is_whitespace)
    }
    fn negative_literal(&self) -> bool {
        self.negated(self.peek_at(0)) && matches!(self.peek_at(1).tok, Tok::Int(_) | Tok::Float(_))
    }

    fn parameter(&mut self) -> Result<Pattern> {
        let start = self.i;
        let t = self.peek();
        let next = self.peek_at(1).clone();
        if let Some(n) = ident(&t).filter(|n| upper(n)) {
            if !next.is_sym(".") {
                let n = n.to_string();
                self.next();
                return Ok(constr(&n, vec![]));
            }
        }
        let p = self.parse_cons_pattern()?;
        if !matches!(p, Pattern::Cons { .. }) || ((t.is_sym("(") || t.is_sym("{")) && self.closer(start) == self.i - 1) {
            return Ok(p);
        }
        let last = self.toks[self.i - 1].clone();
        let text = self.slice(t.pos, last.pos + tok_text(&last).chars().count());
        Err(error::parse(format!("the parameter `{}` is one pattern: write it in parentheses", text), t.pos).hint(format!("write ({})", text)))
    }
    fn closer(&self, open: usize) -> usize {
        let mut depth = 0i32;
        let mut close = open + 1;
        loop {
            let t = self.tok(close);
            if matches!(t.tok, Tok::Eof) {
                return close;
            }
            match sym(t) {
                Some("(") | Some("[") | Some("{") => depth += 1,
                Some(")") | Some("]") | Some("}") => {
                    if depth == 0 {
                        return close;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            close += 1;
        }
    }

    fn guards_follow(&self) -> bool {
        let (a, b, c) = (self.peek_at(0), self.peek_at(1), self.peek_at(2));
        let at = if a.is_sym("|") {
            self.i
        } else if matches!(a.tok, Tok::Newline) && matches!(b.tok, Tok::Indent) && c.is_sym("|") {
            self.i + 2
        } else {
            return false;
        };
        let mut depth = 0i32;
        for j in at + 1..self.toks.len() {
            let t = &self.toks[j];
            if matches!(t.tok, Tok::Eof) || (depth == 0 && is_layout(t)) {
                return false;
            }
            let Some(v) = sym(t) else { continue };
            match v {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                "=" if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }
    fn guarded_clauses(&mut self, params: Vec<Pattern>) -> Result<Vec<Clause>> {
        let block = !self.is_sym("|");
        if block {
            self.next();
            self.next();
        }
        let mut clauses = vec![];
        let outer = self.statement_indent;
        let t = self.peek();
        let level = self.line_indent(&t);
        if block {
            self.statement_indent = level;
        }
        let r = (|| -> Result<()> {
            loop {
                self.expect_sym("|")?;
                let guard = self.with_no_lambda(|p| p.parse_pipe())?;
                let equals = self.next();
                if !equals.is_sym("=") {
                    return Err(self.err("a guard is followed by = and the clause's body (| x > 0 = ...)"));
                }
                let body = self.parse_def_body("=")?;
                clauses.push(Clause { params: params.clone(), guard: Some(guard), body });
                if !block {
                    return Ok(());
                }
                let mut j = self.i;
                while j < self.toks.len() && matches!(self.toks[j].tok, Tok::Newline | Tok::Dedent) {
                    j += 1;
                }
                let Some(next) = self.toks.get(j).cloned() else { break };
                if next.is_sym("|") && self.line_indent(&next) == level {
                    self.i = j;
                    continue;
                }
                if !matches!(next.tok, Tok::Eof) && self.line_indent(&next) >= level {
                    self.seen = next.pos;
                    return Err(self.err("each line of a definition's guards starts with |"));
                }
                break;
            }
            Ok(())
        })();
        self.statement_indent = outer;
        r?;
        Ok(clauses)
    }

    fn is_def(&mut self) -> bool {
        let save = self.i;
        let (nl, nc, si) = (self.no_lambda, self.no_cons, self.statement_indent);
        let r = (|| -> Result<bool> {
            let t = self.next();
            if ident(&t).is_none() {
                return Ok(false);
            }
            loop {
                let p = self.peek();
                if !(Parser::starts_param(&p) || self.negative_literal()) {
                    break;
                }
                self.parse_cons_pattern()?;
            }
            if self.eat_sym(":") {
                self.i = self.type_end(Until::Statement).0;
            }
            Ok(self.is_sym("=") || self.is_sym(":=") || self.guards_follow())
        })();
        self.i = save;
        self.no_lambda = nl;
        self.no_cons = nc;
        self.statement_indent = si;
        r.unwrap_or(false)
    }

    fn try_item_assign(&mut self) -> Result<Option<E>> {
        let first = self.peek();
        if !ident(&first).is_some_and(lower) {
            return Ok(None);
        }
        let mut depth = 0i32;
        let mut assignment = false;
        for j in self.i..self.toks.len() {
            let token = &self.toks[j];
            if depth == 0 && matches!(token.tok, Tok::Newline | Tok::Dedent | Tok::Eof) {
                break;
            }
            let Some(v) = sym(token) else { continue };
            if depth == 0 && v == "=" {
                assignment = true;
                break;
            }
            if depth == 0 && [";", ")", "]", "}"].contains(&v) {
                break;
            }
            match v {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
        }
        if !assignment {
            return Ok(None);
        }
        let saved = self.i;
        let left = match self.attempt(|p| p.parse_app()) {
            Some(l) => l,
            None => {
                self.i = saved;
                return Ok(None);
            }
        };
        let (f, a) = match &*left {
            Expr::App { f, a, .. } if matches!(&**f, Expr::Var(n) if lower(n)) && self.is_sym("=") => (f.clone(), a.clone()),
            _ => {
                self.i = saved;
                return Ok(None);
            }
        };
        let Expr::Var(name) = &*f else { unreachable!() };
        self.expect_sym("=")?;
        let value = self.parse_def_body("=")?;
        Ok(Some(rc(Expr::PatDef { pattern: Pattern::Var(name.clone()), value: rc(Expr::SetItem { rec: f.clone(), index: a, value }), eager: false, update: None })))
    }

    fn paired_defs(&mut self) -> Result<Option<Vec<(Rc<str>, Vec<Clause>)>>> {
        if !self.is_sym("[") {
            return Ok(None);
        }
        let save = self.i;
        let heads = self.attempt(|p| {
            let mut heads: Vec<(String, Vec<Pattern>)> = vec![];
            p.next();
            p.skip_nl();
            while !p.is_sym("]") {
                let t = p.next();
                let name = match ident(&t) {
                    Some(n) if n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') => n.to_string(),
                    _ => return Err(p.err("not a head")),
                };
                let mut params = vec![];
                loop {
                    let q = p.peek();
                    if !(Parser::starts_param(&q) || p.negative_literal()) {
                        break;
                    }
                    params.push(p.parameter()?);
                }
                heads.push((name, params));
                p.skip_list_separators();
            }
            p.next();
            if !heads.iter().any(|(_, ps)| !ps.is_empty()) || !p.is_sym("=") {
                return Err(p.err("not paired"));
            }
            Ok(heads)
        });
        let Some(heads) = heads else {
            self.i = save;
            return Ok(None);
        };
        self.next();
        let at = self.peek();
        let value = self.parse_def_body("=")?;
        match &*value {
            Expr::List { v, .. } if v.len() == heads.len() => Ok(Some(heads.into_iter().zip(v.iter()).map(|((name, params), body)| (name.as_str().into(), vec![Clause { params, body: body.clone(), guard: None }])).collect())),
            _ => Err(error::parse(format!("[{}] = ... defines each by its own item: write a list of {} bodies", heads.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>().join(", "), heads.len()), at.pos)
                .hint("[f x, g y] = [x + 1, y * 2] is f x = x + 1 and g y = y * 2")),
        }
    }

    fn parse_block_def(&mut self) -> Result<E> {
        let (name, clauses, result) = self.parse_def_statement()?;
        let clauses = self.typed_clauses(clauses, result);
        Ok(rc(Expr::StmDef { name, clauses, declared: false }))
    }
    fn typed_clauses(&mut self, clauses: Vec<Clause>, result: Option<E>) -> Vec<Clause> {
        match result {
            Some(r) => clauses.into_iter().map(|c| {
                let fresh = self.fresh_name();
                Clause { params: c.params, body: ascribed(c.body, r.clone(), fresh), guard: c.guard }
            }).collect(),
            None => clauses,
        }
    }

    fn is_type_alone(&self) -> bool {
        let word = |j: usize| -> Option<String> {
            let t = self.toks.get(j)?;
            ident(t).or(sym(t)).map(str::to_string)
        };
        let mut j = self.i;
        if !self.toks.get(j).and_then(ident).is_some_and(upper) {
            return false;
        }
        let mut head = vec![word(j).unwrap()];
        j += 1;
        while self.toks.get(j).and_then(ident).is_some_and(lower) {
            head.push(word(j).unwrap());
            j += 1;
        }
        if !self.toks.get(j).is_some_and(|t| t.is_sym(":")) {
            return false;
        }
        j += 1;
        if word(j).as_deref() == Some("_") {
            j += 1;
        } else {
            for part in &head {
                if word(j).as_deref() != Some(part) {
                    return false;
                }
                j += 1;
            }
        }
        match self.toks.get(j) {
            None => true,
            Some(end) => matches!(end.tok, Tok::Newline | Tok::Dedent | Tok::Eof) || end.is_sym(";"),
        }
    }
    fn type_alone_error(&self) -> Error {
        let at = self.peek_at(0).pos;
        let mut head = vec![];
        let mut j = self.i;
        while let Some(n) = self.toks.get(j).and_then(ident) {
            head.push(n.to_string());
            j += 1;
        }
        error::parse("a type is declared into Type", at).hint(format!("{} : Type = _", head.join(" ")))
    }

    fn declare_into_block(&mut self, statements: &mut Vec<E>, def: DataDef) -> Result<()> {
        let at = if def.extends { statements.iter().position(|s| matches!(&**s, Expr::TypeDef(d) if d.name == def.name)) } else { None };
        let Some(at) = at else {
            statements.push(rc(Expr::TypeDef(def)));
            return Ok(());
        };
        let Expr::TypeDef(existing) = &*statements[at] else { unreachable!() };
        if existing.variants.iter().any(|v| def.variants.iter().any(|w| w.tag == v.tag)) {
            return Err(Error::new(Kind::Parse, format!("{} is already a constructor of {}", def.variants[0].tag, def.name), None));
        }
        let mut merged = extended_declaration(existing, &def)?;
        merged.extends = existing.extends;
        statements[at] = rc(Expr::TypeDef(merged));
        Ok(())
    }
    fn declare_into_top(&mut self, statements: &mut Vec<TopLevel>, def: DataDef) -> Result<()> {
        let at = if def.extends { statements.iter().position(|s| matches!(s, TopLevel::Type(d) if d.name == def.name)) } else { None };
        let Some(at) = at else {
            statements.push(TopLevel::Type(def));
            return Ok(());
        };
        let TopLevel::Type(existing) = &statements[at] else { unreachable!() };
        if existing.variants.iter().any(|v| def.variants.iter().any(|w| w.tag == v.tag)) {
            return Err(Error::new(Kind::Parse, format!("{} is already a constructor of {}", def.variants[0].tag, def.name), None));
        }
        let mut merged = extended_declaration(existing, &def)?;
        merged.extends = existing.extends;
        statements[at] = TopLevel::Type(merged);
        Ok(())
    }

    fn parse_def_statement(&mut self) -> Result<(Rc<str>, Vec<Clause>, Option<E>)> {
        let name_tok = self.next();
        let name: Rc<str> = ident(&name_tok).unwrap_or("").into();
        let mut params = vec![];
        loop {
            let p = self.peek();
            if !(Parser::starts_param(&p) || self.negative_literal()) {
                break;
            }
            params.push(self.parameter()?);
        }
        let type_at = if self.is_sym(":") { Some(self.i + 1) } else { None };
        let result = if self.eat_sym(":") {
            let end = self.type_end(Until::Statement).0;
            Some(self.type_expr(end)?)
        } else {
            None
        };
        if self.guards_follow() {
            return Ok((name, self.guarded_clauses(params)?, result));
        }
        let equals = self.next();
        if equals.is_sym(":=") {
            return Err(error::parse("APN defines with =, not :=", equals.pos).hint(format!("{} = Int names a type; {} (x : Int) = _ declares a new one", name, name)));
        }
        let op = sym(&equals).unwrap_or("=").to_string();
        let mut body = self.parse_def_body(&op)?;
        let declared_lambda = if result.is_some() && type_at.is_some() && params.is_empty() && lower(&name) { curried(&name, &body) } else { None };
        if let Some((lparams, lbody, lguard)) = declared_lambda {
            if !lparams.is_empty() {
                let at = self.i;
                self.i = type_at.unwrap();
                let (end, arrows) = self.type_end(Until::Statement);
                let pieces = self.declaration_pieces(type_at.unwrap(), end, &arrows)?;
                self.i = at;
                let decl = Decl { name: name.clone(), pos: equals.pos, pieces, start: type_at.unwrap(), end, arrows, marker: rc(Expr::Placeholder) };
                let clause = self.declared_clause(&decl, Clause { params: lparams, body: lbody, guard: lguard })?;
                return Ok((name, vec![clause], None));
            }
        }
        if result.is_some() {
            return Ok((name, vec![Clause { params, body, guard: None }], result));
        }
        let mut guard = None;
        let lambda = if params.is_empty() && lower(&name) { curried(&name, &body) } else { None };
        if let Some((lparams, lbody, lguard)) = lambda {
            params.extend(lparams);
            guard = lguard;
            body = lbody;
        }
        if guard.is_some() {
            return Ok((name, vec![Clause { params, body, guard }], None));
        }
        if &*name == "return" && params.len() > 1 {
            return Err(error::parse("return takes one argument", equals.pos).hint("`return = Some`"));
        }
        Ok((name, vec![Clause { params, body, guard: None }], None))
    }

    fn parse_def_body(&mut self, operator: &str) -> Result<E> {
        if matches!(self.peek().tok, Tok::Newline) {
            let mut j = self.i;
            while j < self.toks.len() && matches!(self.toks[j].tok, Tok::Newline) {
                j += 1;
            }
            if j < self.toks.len() && matches!(self.toks[j].tok, Tok::Indent) {
                let first = self.tok(j + 1).clone();
                let outer = self.statement_indent;
                self.statement_indent = self.line_indent(&first);
                let r = self.parse_expr();
                self.statement_indent = outer;
                return r;
            }
            return Err(self.err(format!("expected an expression after '{}'; use '_' for an unfinished definition", operator)));
        }
        let t = self.peek();
        if matches!(t.tok, Tok::Eof | Tok::Dedent) || [";", "}", ")", "]"].iter().any(|s| t.is_sym(s)) {
            return Err(self.err(format!("expected an expression after '{}'; use '_' for an unfinished definition", operator)));
        }
        if operator == "=" {
            if let Some(r) = self.refinement() {
                return Ok(r);
            }
        }
        let body = self.parse_expr()?;
        if operator == "=" && self.is_sym(":") {
            let colon = self.next();
            return self.ascription(body, &colon, Until::Statement);
        }
        Ok(body)
    }

    fn refinement(&mut self) -> Option<E> {
        if !self.is_sym("(") {
            return None;
        }
        let start = self.i;
        let pattern = self.attempt(|p| {
            p.next();
            let q = p.parse_cons_pattern()?;
            if !p.eat_sym(":") {
                return Err(p.err("no type"));
            }
            let end = p.type_end(Until::Group).0;
            let t = p.type_expr(end)?;
            p.expect_sym(")")?;
            if !p.is_sym("|") {
                return Err(p.err("no condition"));
            }
            Ok((typed_pattern(q, t.clone()), t))
        });
        let Some((pattern, type_)) = pattern else {
            self.i = start;
            return None;
        };
        self.next();
        let condition = match self.with_no_lambda(|p| p.parse_pipe()) {
            Ok(c) => c,
            Err(_) => {
                self.i = start;
                return None;
            }
        };
        if self.is_sym("->") {
            self.i = start;
            return None;
        }
        let value = self.fresh_name();
        let arms = list(vec![
            rc(Expr::PatternLambda { params: vec![pattern], body: condition, guard: None }),
            rc(Expr::PatternLambda { params: vec![Pattern::Wildcard], body: rc(Expr::Bool(false)), guard: None }),
        ]);
        let test = rc(Expr::Lambda { params: vec![value.as_str().into()], body: app(app(var("~"), var(&value)), arms) });
        Some(app(app(intrinsic("refine"), type_), test))
    }

    fn type_end(&self, until: Until) -> (usize, Vec<usize>) {
        let mut arrows = vec![];
        let mut depth = 0i32;
        let mut j = self.i;
        loop {
            let Some(t) = self.toks.get(j) else { return (j, arrows) };
            if matches!(t.tok, Tok::Eof | Tok::Dedent) {
                return (j, arrows);
            }
            if matches!(t.tok, Tok::Newline) && depth == 0 && until != Until::Group {
                return (j, arrows);
            }
            if let Some(v) = sym(t) {
                match v {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        if depth == 0 {
                            return (j, arrows);
                        }
                        depth -= 1;
                    }
                    _ if depth > 0 => {}
                    "->" => arrows.push(j),
                    ";" => return (j, arrows),
                    "=" if until != Until::Group => return (j, arrows),
                    ":" if until == Until::Group => return (j, arrows),
                    "," if until == Until::Item => return (j, arrows),
                    _ => {}
                }
            }
            j += 1;
        }
    }
    fn type_expr(&mut self, end: usize) -> Result<E> {
        if end == self.i {
            return Err(self.err("expected a type after ':'"));
        }
        let last = self.toks[end - 1].clone();
        let mut toks: Vec<Token> = self.toks[self.i..end].to_vec();
        toks.push(Token { tok: Tok::Eof, pos: last.pos + tok_text(&last).chars().count() });
        let mut sub = Parser::new(Rc::new(toks), self.src.clone(), self.fixities.clone());
        let type_ = match sub.refinement() {
            Some(r) => r,
            None => match sub.parse_expr() {
                Ok(e) => e,
                Err(e) => {
                    self.seen = sub.seen;
                    return Err(e);
                }
            },
        };
        if !matches!(sub.peek().tok, Tok::Eof) {
            self.seen = sub.seen;
            return Err(self.err("unexpected token in a type"));
        }
        self.i = end;
        Ok(type_operators(&type_))
    }
    fn ascription(&mut self, e: E, colon: &Token, until: Until) -> Result<E> {
        if matches!(&*e, Expr::Ternary { .. }) {
            self.seen = colon.pos;
            return Err(self.err("parenthesize a ternary to ascribe it: (c ? a : b) : T"));
        }
        let end = self.type_end(until).0;
        let t = self.type_expr(end)?;
        if let Expr::List { v, .. } = &*bare_type(&t) {
            if v.iter().any(|x| matches!(&*bare_type(x), Expr::Int(_) | Expr::Float(_) | Expr::Numeric(_) | Expr::Str(_) | Expr::Char(_) | Expr::Bool(_))) {
                self.seen = colon.pos;
                return Err(self.err("cons is '::' (x :: xs); ': T' ascribes a type"));
            }
        }
        let fresh = self.fresh_name();
        Ok(ascribed(e, t, fresh))
    }
    fn is_declaration(&mut self, grouped: bool) -> Result<bool> {
        let name = self.peek();
        let colon = self.peek_at(1).clone();
        let Some(n) = ident(&name).filter(|n| n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')) else { return Ok(false) };
        let n = n.to_string();
        if colon.is_sym(":") {
            return Ok((!grouped || !self.ascribes_group()) && !self.is_def());
        }
        let mut depth = 0i32;
        let mut j = self.i + 1;
        loop {
            let Some(t) = self.toks.get(j).cloned() else { return Ok(false) };
            if matches!(t.tok, Tok::Eof | Tok::Newline | Tok::Dedent) {
                return Ok(false);
            }
            if let Some(v) = sym(&t) {
                match v {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        if depth == 0 {
                            return Ok(false);
                        }
                        depth -= 1;
                    }
                    "=" | "?" | ";" | "<-" | "->" if depth == 0 => return Ok(false),
                    ":" if depth == 0 => {
                        if grouped || self.is_def() {
                            return Ok(false);
                        }
                        self.seen = t.pos;
                        return Err(self.err(format!("{} with parameters is typed in its definition ({} x : T = ...), or on a line of its own: {} : A -> B", n, n, n)));
                    }
                    _ => {}
                }
            }
            j += 1;
        }
    }
    fn is_field_declaration(&self) -> bool {
        ident(self.peek_at(0)).is_some() && self.is_sym_at(1, ":")
    }
    fn parse_field_declaration(&mut self) -> Result<E> {
        let name = ident(&self.next()).unwrap().to_string();
        self.next();
        let end = self.type_end(Until::Item).0;
        let t = self.type_expr(end)?;
        let value = if self.eat_sym("=") {
            let v = self.parse_delimited_expr()?;
            let fresh = self.fresh_name();
            ascribed(v, t, fresh)
        } else {
            t
        };
        Ok(rc(Expr::StmDef { name: name.as_str().into(), clauses: vec![Clause { params: vec![], body: value, guard: None }], declared: true }))
    }
    fn ascribes_group(&mut self) -> bool {
        let save = self.i;
        self.i += 2;
        let end = self.type_end(Until::Group).0;
        let r = self.toks.get(end).is_some_and(|t| t.is_sym(")"));
        self.i = save;
        r
    }
    fn parse_declaration(&mut self) -> Result<E> {
        let name_tok = self.next();
        let name: Rc<str> = ident(&name_tok).unwrap().into();
        self.next();
        let start = self.i;
        let (end, arrows) = self.type_end(Until::Statement);
        let pieces = self.declaration_pieces(start, end, &arrows)?;
        self.i = end;
        let marker = rc(Expr::Placeholder);
        self.declarations.push(Decl { name, pos: name_tok.pos, pieces, start, end, arrows, marker: marker.clone() });
        Ok(marker)
    }
    fn decl_of(&self, e: &E) -> Option<Decl> {
        self.declarations.iter().find(|d| Rc::ptr_eq(&d.marker, e)).cloned()
    }
    fn rest(&mut self, d: &Decl, k: usize) -> Result<E> {
        let back = self.i;
        self.i = if k > 0 { d.arrows[k - 1] + 1 } else { d.start };
        let r = self.type_expr(d.end);
        self.i = back;
        r
    }
    fn zero_definition(&mut self, d: &Decl) -> Result<(Rc<str>, Vec<Clause>)> {
        let t = self.rest(d, 0)?;
        let slot = Clause { params: vec![], body: t.clone(), guard: None };
        let slots = rc(Expr::Record {
            v: vec![(d.name.clone(), t)],
            items: Some(vec![rc(Expr::StmDef { name: d.name.clone(), clauses: vec![slot], declared: false })]),
            declared: Some(vec![d.name.clone()]),
        });
        let zero = rc(Expr::RecordAccess { rec: ascribed_app(slots, list(vec![])), field: d.name.clone(), argument: Some(var(&d.name)), scoped: false });
        Ok((d.name.clone(), vec![Clause { params: vec![], body: zero, guard: None }]))
    }
    fn apply_declarations_block(&mut self, items: &mut Vec<E>) -> Result<()> {
        let mut n = 0;
        while n < items.len() {
            let Some(d) = self.decl_of(&items[n]) else {
                n += 1;
                continue;
            };
            let defines = |item: Option<&E>| matches!(item.map(|e| &**e), Some(Expr::StmDef { name, .. }) if *name == d.name);
            if !defines(items.get(n + 1)) {
                let (name, clauses) = self.zero_definition(&d)?;
                items[n] = rc(Expr::StmDef { name, clauses, declared: false });
                n += 1;
                continue;
            }
            items.remove(n);
            let mut m = n;
            while defines(items.get(m)) {
                let Expr::StmDef { name, clauses, declared } = &*items[m].clone() else { unreachable!() };
                let mut typed = vec![];
                for c in clauses {
                    typed.push(self.declared_clause(&d, c.clone())?);
                }
                items[m] = rc(Expr::StmDef { name: name.clone(), clauses: typed, declared: *declared });
                m += 1;
            }
        }
        Ok(())
    }
    fn apply_declarations_top(&mut self, items: &mut Vec<TopLevel>) -> Result<()> {
        let mut n = 0;
        while n < items.len() {
            let d = match &items[n] {
                TopLevel::Expr(e) => self.decl_of(e),
                _ => None,
            };
            let Some(d) = d else {
                n += 1;
                continue;
            };
            let defines = |item: Option<&TopLevel>| matches!(item, Some(TopLevel::Def { name, .. }) if *name == d.name);
            if !defines(items.get(n + 1)) {
                let (name, clauses) = self.zero_definition(&d)?;
                items[n] = TopLevel::Def { name, clauses };
                n += 1;
                continue;
            }
            items.remove(n);
            let mut m = n;
            while defines(items.get(m)) {
                let TopLevel::Def { clauses, .. } = items[m].clone() else { unreachable!() };
                let mut typed = vec![];
                for c in clauses {
                    typed.push(self.declared_clause(&d, c)?);
                }
                if let TopLevel::Def { clauses, .. } = &mut items[m] {
                    *clauses = typed;
                }
                m += 1;
            }
        }
        Ok(())
    }
    fn declared_clause(&mut self, d: &Decl, clause: Clause) -> Result<Clause> {
        let arity = d.pieces.len() - 1;
        let k = clause.params.len();
        if k > arity {
            return Err(error::parse(format!("{} is declared with {} parameter{}, but a clause takes {}", d.name, arity, if arity == 1 { "" } else { "s" }, k), d.pos));
        }
        let mut params = vec![];
        for (i, p) in clause.params.into_iter().enumerate() {
            let piece = bare_type(&d.pieces[i]);
            let named = match &*piece {
                Expr::App { f, a, ascribed: true, .. } => match &**a {
                    Expr::Var(n) => Some((n.clone(), f.clone())),
                    _ => None,
                },
                _ => None,
            };
            let typed = typed_pattern(p.clone(), named.as_ref().map(|(_, f)| f.clone()).unwrap_or_else(|| d.pieces[i].clone()));
            params.push(match named {
                Some((n, _)) if !matches!(&p, Pattern::Var(m) if *m == n) => Pattern::As { left: Box::new(Pattern::Var(n)), right: Box::new(typed) },
                _ => typed,
            });
        }
        let result = if k == arity { d.pieces[arity].clone() } else { self.rest(d, k)? };
        let bound: HashSet<Rc<str>> = params.iter().flat_map(typed_names).collect();
        let free: Vec<Rc<str>> = free_lowercase(&result).into_iter().filter(|x| !bound.contains(x)).collect();
        let body = if k < arity || is_function_type(&result) {
            let fresh = self.fresh_name();
            ascribed(clause.body, result, fresh)
        } else if matches!(&*bare_type(&result), Expr::Placeholder | Expr::Var(_)) && (!free.is_empty() || matches!(&*bare_type(&result), Expr::Placeholder)) {
            clause.body
        } else if !free.is_empty() {
            // (Its variables take what the value has, as a parameter's do:
            // List a is a list, whatever its items.)
            let fresh = self.fresh_name();
            ascribed_app(rc(Expr::PatternLambda { params: vec![typed_pattern(pvar(&fresh), result)], body: var(&fresh), guard: None }), clause.body)
        } else {
            ascribed_app(result, clause.body)
        };
        Ok(Clause { params, body, guard: clause.guard })
    }
    fn declaration_pieces(&mut self, start: usize, end: usize, arrows: &[usize]) -> Result<Vec<E>> {
        let at = self.i;
        let mut froms = vec![start];
        froms.extend(arrows.iter().map(|a| a + 1));
        let mut pieces = vec![];
        let mut r = Ok(());
        for (n, from) in froms.iter().enumerate() {
            self.i = *from;
            match self.type_expr(if n < arrows.len() { arrows[n] } else { end }) {
                Ok(p) => pieces.push(p),
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
        }
        self.i = at;
        r?;
        Ok(pieces)
    }

    fn parse_constructors(&mut self, name: &str, header: &str) -> Result<Vec<Variant>> {
        let layout = |t: &Token| matches!(t.tok, Tok::Newline | Tok::Indent);
        let break_before = |p: &Parser, k: usize| k > 0 && k < p.toks.len() && p.slice(p.toks[k - 1].pos, p.toks[k].pos).contains('\n');
        let mut first = self.i;
        while layout(self.tok(first)) {
            first += 1;
        }
        let multi_line = first > self.i || break_before(self, first);
        self.skip_nl();
        let leading = if self.is_sym("|") { Some(self.next()) } else { None };
        if multi_line && leading.is_none() {
            self.peek();
            return Err(self.err(format!("start each constructor's line with '|' ({} =, then | A and | B on lines of their own)", header)));
        }
        let mut variants: Vec<Variant> = vec![];
        loop {
            let vt = self.peek();
            let mut fields: Vec<E> = vec![];
            let tag: String;
            let cons_chain = |items: Vec<E>| -> E {
                let mut it = items.into_iter().rev();
                let mut rest = it.next().unwrap();
                for item in it {
                    rest = binop("::", item, rest);
                }
                rest
            };
            if vt.is_sym("[") && self.is_sym_at(1, "]") {
                self.next();
                self.next();
                tag = "[]".into();
            } else if vt.is_sym("[") {
                let l = self.with_no_lambda(|p| p.parse_primary())?;
                let items = match &*l {
                    Expr::List { v, .. } if !v.iter().any(|i| matches!(&**i, Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::TypeDef(_))) => v.clone(),
                    _ => return Err(self.err("a list type's alternative lists its elements' types: [Int,String]")),
                };
                let mut tail = list(vec![]);
                for item in items[1..].iter().rev() {
                    tail = binop("::", item.clone(), tail);
                }
                fields.push(items[0].clone());
                fields.push(tail);
                tag = "::".into();
            } else if let Some(n) = ident(&vt).filter(|n| upper(n)) {
                let mut t = n.to_string();
                self.next();
                while ident(&self.peek()).is_some() || self.is_sym("(") || self.is_sym("{") || self.is_sym("[") {
                    let f = self.with_no_lambda(|p| {
                        let x = p.parse_primary()?;
                        p.parse_postfix(x)
                    })?;
                    fields.push(f);
                }
                if self.is_sym("::") {
                    let mut element = var(&t);
                    for f in fields.drain(..) {
                        element = app(element, f);
                    }
                    self.next();
                    let items = self.with_no_lambda(|p| {
                        let mut items = vec![p.parse_app()?];
                        while p.eat_sym("::") {
                            items.push(p.parse_app()?);
                        }
                        Ok(items)
                    })?;
                    fields.push(element);
                    fields.push(cons_chain(items));
                    t = "::".into();
                }
                tag = t;
            } else {
                if !(ident(&vt).is_some_and(lower) || vt.is_sym("(")) {
                    return Err(self.err("expected a constructor: a capitalized name, [] or x :: rest"));
                }
                let (head, items) = self.with_no_lambda(|p| {
                    let head = p.parse_primary()?;
                    if !p.is_sym("::") {
                        return Err(p.err("expected a constructor: a capitalized name, [] or x :: rest"));
                    }
                    p.next();
                    let mut items = vec![p.parse_app()?];
                    while p.eat_sym("::") {
                        items.push(p.parse_app()?);
                    }
                    Ok((head, items))
                })?;
                fields.push(head);
                fields.push(cons_chain(items));
                tag = "::".into();
            }
            let mut result = None;
            if self.eat_sym("->") {
                let r = self.with_no_lambda(|p| p.parse_app())?;
                let mut head = r.clone();
                while let Expr::App { f, .. } = &*head.clone() {
                    head = f.clone();
                }
                if !matches!(&*head, Expr::Var(n) if &**n == name) {
                    return Err(self.err(format!("{} must make a {}, as in {} -> {} ...", tag, name, tag, name)));
                }
                result = Some(r);
            }
            variants.push(Variant { tag: tag.as_str().into(), arity: fields.len(), fields, result, logic: None });
            if self.is_sym("|") && !break_before(self, self.i) {
                if multi_line {
                    self.peek();
                    return Err(self.err("put each constructor of a multi-line declaration on its own line, after a '|'"));
                }
                self.next();
                continue;
            }
            let mut ahead = 0;
            while layout(self.peek_at(ahead)) {
                ahead += 1;
            }
            let separator = self.peek_at(ahead).clone();
            if separator.is_sym("|") {
                if !multi_line {
                    self.seen = separator.pos;
                    return Err(self.err(format!("a declaration on several lines starts on the line after '=', with each constructor after a '|' ({} =, then | A and | B on lines of their own)", header)));
                }
                self.i += ahead + 1;
                continue;
            }
            break;
        }
        if !multi_line && variants.len() > 1 {
            if let Some(l) = leading {
                self.seen = l.pos;
                return Err(self.err(format!("a one-line declaration takes no leading '|' (write {} = A | B); only a single constructor needs one ({} = | A)", header, header)));
            }
        }
        let listed: Vec<&Variant> = variants.iter().filter(|v| &*v.tag == "[]" || &*v.tag == "::").collect();
        if !listed.is_empty() && (listed.len() < variants.len() || (listed.iter().any(|v| v.result.is_none()) && listed.iter().any(|v| v.result.is_some()))) {
            return Err(self.err(format!("a family of lists has only [] and x :: rest, each saying its index: {} n a = [] -> {} Z a | a :: {} k a -> {} (S k) a", name, name, name, name)));
        }
        Ok(variants)
    }

    fn lambda_declaration_at(&self, i: usize) -> bool {
        let mut j = i;
        loop {
            let (p, sep) = (self.toks.get(j), self.toks.get(j + 1));
            if !p.and_then(ident).is_some_and(lower) {
                return false;
            }
            let Some(s) = sep.and_then(sym) else { return false };
            j += 2;
            if s == "," {
                continue;
            }
            if s != "->" {
                return false;
            }
            if self.toks.get(j).is_some_and(|t| t.is_sym("(")) {
                break;
            }
        }
        let mut depth = 0i32;
        for k in j..self.toks.len() {
            let Some(v) = sym(&self.toks[k]) else { continue };
            match v {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return false;
                    }
                }
                "|" if depth == 1 => return true,
                _ => {}
            }
        }
        false
    }

    fn is_type_declaration(&self) -> bool {
        if !ident(self.peek_at(0)).is_some_and(upper) {
            return false;
        }
        let mut j = 1;
        while ident(self.peek_at(j)).is_some() {
            j += 1;
        }
        let equal = self.peek_at(j);
        j += 1;
        if !equal.is_sym("=") {
            return false;
        }
        while matches!(self.peek_at(j).tok, Tok::Newline | Tok::Indent) {
            j += 1;
        }
        if self.peek_at(j).is_sym("|") {
            return true;
        }
        if j == 2 && self.lambda_declaration_at(self.i + j) {
            return true;
        }
        let (ctor, after) = (self.peek_at(j), self.peek_at(j + 1));
        let listed = ctor.is_sym("[") || (ident(ctor).is_some_and(lower) && after.is_sym("::"));
        if !listed && !ident(ctor).is_some_and(upper) {
            return false;
        }
        let mut depth = 0i32;
        loop {
            let token = self.peek_at(j).clone();
            j += 1;
            if matches!(token.tok, Tok::Eof | Tok::Dedent) {
                return false;
            }
            if let Some(v) = sym(&token) {
                if depth == 0 && v == "|" {
                    return true;
                }
                if depth == 0 && (v == ";" || v == ",") {
                    return false;
                }
                if ["(", "[", "{"].contains(&v) {
                    depth += 1;
                }
                if [")", "]", "}"].contains(&v) {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
            }
            if depth == 0 && matches!(token.tok, Tok::Newline) {
                while matches!(self.peek_at(j).tok, Tok::Newline | Tok::Indent) {
                    j += 1;
                }
                return self.peek_at(j).is_sym("|");
            }
        }
    }

    fn parse_type_declaration(&mut self) -> Result<DataDef> {
        let name = ident(&self.next()).unwrap().to_string();
        let mut parameters: Vec<String> = vec![];
        while let Some(p) = ident(&self.peek()).map(str::to_string) {
            self.next();
            parameters.push(p);
        }
        let distinct = |ps: &[String]| ps.iter().collect::<HashSet<_>>().len() == ps.len();
        if parameters.iter().any(|p| !lower(p)) || !distinct(&parameters) {
            return Err(self.err("type parameters must be distinct lowercase names"));
        }
        self.expect_sym("=")?;
        let variants = if parameters.is_empty() && self.lambda_declaration_at(self.i) {
            loop {
                parameters.push(ident(&self.next()).unwrap().to_string());
                if self.eat_sym(",") {
                    continue;
                }
                self.expect_sym("->")?;
                if self.is_sym("(") {
                    break;
                }
            }
            if !distinct(&parameters) {
                return Err(self.err("type parameters must be distinct lowercase names"));
            }
            self.expect_sym("(")?;
            let header = std::iter::once(name.clone()).chain(parameters.iter().cloned()).collect::<Vec<_>>().join(" ");
            let v = self.parse_constructors(&name, &header)?;
            self.skip_nl();
            self.expect_sym(")")?;
            v
        } else {
            let header = std::iter::once(name.clone()).chain(parameters.iter().cloned()).collect::<Vec<_>>().join(" ");
            self.parse_constructors(&name, &header)?
        };
        let listed = variants.iter().any(|v| &*v.tag == "[]" || &*v.tag == "::");
        if !listed && variants.iter().map(|v| v.tag.clone()).collect::<HashSet<_>>().len() != variants.len() {
            return Err(self.err("duplicate value constructor"));
        }
        Ok(DataDef { name: name.as_str().into(), parameters: parameters.iter().map(|p| p.as_str().into()).collect(), variants, extends: false })
    }

    fn parse_definition(&mut self, pos: usize, before: &mut Vec<E>) -> Result<Made> {
        let (name, clauses, result) = self.parse_def_statement()?;
        let clause = &clauses[0];
        if holds_placeholder(&clause.body) {
            let logic = if matches!(&*clause.body, Expr::Placeholder) { None } else { Some(clause.body.clone()) };
            let rules = rules_before_block(before, &name);
            return Ok(Made::Type(constructor_declaration(&name, &clause.params, pos, logic, result, rules)?));
        }
        Ok(Made::Def(name, self.typed_clauses(clauses, result)))
    }
    fn parse_definition_top(&mut self, pos: usize, before: &mut Vec<TopLevel>) -> Result<Made> {
        let (name, clauses, result) = self.parse_def_statement()?;
        let clause = &clauses[0];
        if holds_placeholder(&clause.body) {
            let logic = if matches!(&*clause.body, Expr::Placeholder) { None } else { Some(clause.body.clone()) };
            let mut rules = vec![];
            while let Some(TopLevel::Def { name: n, clauses }) = before.last() {
                if *n != name {
                    break;
                }
                let mut c = clauses.clone();
                c.extend(rules);
                rules = c;
                before.pop();
            }
            return Ok(Made::Type(constructor_declaration(&name, &clause.params, pos, logic, result, rules)?));
        }
        Ok(Made::Def(name, self.typed_clauses(clauses, result)))
    }

    fn parse_top_level(&mut self) -> Result<Vec<TopLevel>> {
        let mut out: Vec<TopLevel> = vec![];
        loop {
            self.skip_nl();
            while matches!(self.peek().tok, Tok::Dedent) {
                self.next();
            }
            self.skip_nl();
            while self.is_sym(";") {
                self.next();
                self.skip_nl();
                while matches!(self.peek().tok, Tok::Dedent) {
                    self.next();
                }
                self.skip_nl();
            }
            let t = self.peek();
            if matches!(t.tok, Tok::Eof) {
                break;
            }
            if self.line_indent(&t) != 0 {
                return Err(self.err("top-level statements must not be indented"));
            }
            self.statement_indent = 0;
            if self.skip_fixity_declaration() {
                continue;
            }
            if self.is_type_alone() {
                return Err(self.type_alone_error());
            }
            if self.is_declaration(false)? {
                let marker = self.parse_declaration()?;
                out.push(TopLevel::Expr(marker));
                continue;
            }
            if let Some((name, clauses)) = self.try_operator_definition() {
                out.push(TopLevel::Def { name, clauses });
                continue;
            }
            if self.is_opening() {
                for s in self.parse_opening()? {
                    out.push(top_of(s));
                }
                continue;
            }
            if self.is_eager_binding() {
                let b = self.parse_eager_binding()?;
                out.push(top_of(b));
                continue;
            }
            if self.is_type_declaration() {
                let def = self.parse_type_declaration()?;
                out.push(TopLevel::Type(def));
                continue;
            }
            match &t.tok {
                Tok::Kw(_) => {
                    if self.is_pat_binding() {
                        let b = self.parse_pat_binding()?;
                        out.push(top_of(b));
                        continue;
                    }
                    let e = self.parse_expr()?;
                    out.push(TopLevel::Expr(e));
                }
                Tok::Ident { name, .. } => {
                    if self.is_field_assign_start() {
                        let b = self.parse_field_assign()?;
                        out.push(top_of(b));
                        continue;
                    }
                    if self.is_pat_binding() {
                        let b = self.parse_pat_binding()?;
                        out.push(top_of(b));
                        continue;
                    }
                    if self.is_def() {
                        match self.parse_definition_top(t.pos, &mut out)? {
                            Made::Type(def) => self.declare_into_top(&mut out, def)?,
                            Made::Def(name, clauses) => out.push(TopLevel::Def { name, clauses }),
                        }
                    } else if upper(name) {
                        let e = self.parse_expr()?;
                        out.push(TopLevel::Expr(e));
                    } else if let Some(a) = self.try_item_assign()? {
                        out.push(top_of(a));
                    } else {
                        let e = self.parse_expr()?;
                        out.push(TopLevel::Expr(e));
                    }
                }
                Tok::Sym(_) => {
                    if let Some(paired) = self.paired_defs()? {
                        for (name, clauses) in paired {
                            out.push(TopLevel::Def { name, clauses });
                        }
                    } else if self.is_pat_binding() {
                        let b = self.parse_pat_binding()?;
                        out.push(top_of(b));
                    } else {
                        let e = self.parse_expr()?;
                        out.push(TopLevel::Expr(e));
                    }
                }
                Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) => {
                    if self.is_pat_binding() {
                        let b = self.parse_pat_binding()?;
                        out.push(top_of(b));
                        continue;
                    }
                    let e = self.parse_expr()?;
                    out.push(TopLevel::Expr(e));
                }
                _ => return Err(self.err(format!("unexpected '{}'", tok_text(&t)))),
            }
        }
        Ok(out)
    }
}

enum Made {
    Type(DataDef),
    Def(Rc<str>, Vec<Clause>),
}

fn rules_before_block(statements: &mut Vec<E>, name: &str) -> Vec<Clause> {
    let mut rules: Vec<Clause> = vec![];
    while let Some(last) = statements.last() {
        match &**last {
            Expr::StmDef { name: n, clauses, .. } if &**n == name => {
                let mut c = clauses.clone();
                c.extend(rules);
                rules = c;
                statements.pop();
            }
            _ => break,
        }
    }
    rules
}

fn top_of(s: E) -> TopLevel {
    match &*s {
        Expr::StmDef { name, clauses, .. } => TopLevel::Def { name: name.clone(), clauses: clauses.clone() },
        Expr::PatDef { pattern, value, eager, update } => TopLevel::PatDef { pattern: pattern.clone(), value: value.clone(), eager: *eager, update: update.clone() },
        _ => TopLevel::Expr(s),
    }
}

// ---- after the parse: guards lifted, old spellings rejected

// A guarded pattern (p | g) is its clause's guard, joined by && before the
// guard the clause writes after its parameters.
fn lift(p: &Pattern, guards: &mut Vec<E>) -> Pattern {
    match p {
        Pattern::Guarded { value, guard } => {
            let v = lift(value, guards);
            guards.push(guard.clone());
            v
        }
        Pattern::As { left, right } => Pattern::As { left: Box::new(lift(left, guards)), right: Box::new(lift(right, guards)) },
        Pattern::Schema { type_, value, written_first } => Pattern::Schema { type_: type_.clone(), value: Box::new(lift(value, guards)), written_first: *written_first },
        Pattern::List(v) => Pattern::List(v.iter().map(|q| lift(q, guards)).collect()),
        Pattern::Cons { head, tail, op } => Pattern::Cons { head: Box::new(lift(head, guards)), tail: Box::new(lift(tail, guards)), op: op.clone() },
        Pattern::TypeBind { name, value } => Pattern::TypeBind { name: name.clone(), value: Box::new(lift(value, guards)) },
        Pattern::Constr { tag, args, typed, head } => Pattern::Constr { tag: tag.clone(), args: args.iter().map(|q| lift(q, guards)).collect(), typed: *typed, head: *head },
        _ => p.clone(),
    }
}
fn lift_clause(params: &[Pattern], guard: &Option<E>) -> (Vec<Pattern>, Option<E>) {
    let mut guards = vec![];
    let params: Vec<Pattern> = params.iter().map(|q| lift(q, &mut guards)).collect();
    if let Some(g) = guard {
        guards.push(g.clone());
    }
    let guard = guards.into_iter().reduce(|l, r| binop("&&", l, r));
    (params, guard)
}

struct Post;
impl Post {
    fn err_guarded() -> Error {
        Error::new(Kind::Parse, "a guarded pattern (p | g) needs a clause to fall to the next one of", None).hint("write it as a function's or a match's pattern")
    }
    fn pattern(p: &Pattern) -> Result<Pattern> {
        Ok(match p {
            Pattern::Guarded { .. } => return Err(Post::err_guarded()),
            Pattern::Schema { written_first: Some(pos), .. } => {
                return Err(error::parse("a typed pattern writes its type after the value", *pos));
            }
            Pattern::Schema { type_, value, .. } => Pattern::Schema { type_: Post::expr(type_)?, value: Box::new(Post::pattern(value)?), written_first: None },
            Pattern::As { left, right } => Pattern::As { left: Box::new(Post::pattern(left)?), right: Box::new(Post::pattern(right)?) },
            Pattern::List(v) => Pattern::List(v.iter().map(Post::pattern).collect::<Result<_>>()?),
            Pattern::Cons { head, tail, op } => Pattern::Cons { head: Box::new(Post::pattern(head)?), tail: Box::new(Post::pattern(tail)?), op: op.clone() },
            Pattern::TypeBind { name, value } => Pattern::TypeBind { name: name.clone(), value: Box::new(Post::pattern(value)?) },
            Pattern::Constr { tag, args, typed, head } => Pattern::Constr { tag: tag.clone(), args: args.iter().map(Post::pattern).collect::<Result<_>>()?, typed: *typed, head: *head },
            _ => p.clone(),
        })
    }
    fn clause(c: &Clause) -> Result<Clause> {
        let (params, guard) = lift_clause(&c.params, &c.guard);
        Ok(Clause {
            params: params.iter().map(Post::pattern).collect::<Result<_>>()?,
            body: Post::expr(&c.body)?,
            guard: guard.as_ref().map(Post::expr).transpose()?,
        })
    }
    fn def(d: &DataDef) -> Result<DataDef> {
        Ok(DataDef {
            name: d.name.clone(),
            parameters: d.parameters.clone(),
            variants: d.variants.iter().map(|v| -> Result<Variant> {
                Ok(Variant {
                    tag: v.tag.clone(),
                    arity: v.arity,
                    fields: v.fields.iter().map(Post::expr).collect::<Result<_>>()?,
                    result: v.result.as_ref().map(Post::expr).transpose()?,
                    logic: v.logic.as_ref().map(|l| -> Result<Logic> { Ok(Logic { clauses: l.clauses.iter().map(Post::clause).collect::<Result<_>>()?, owner: l.owner.clone() }) }).transpose()?,
                })
            }).collect::<Result<_>>()?,
            extends: d.extends,
        })
    }
    fn expr(e: &E) -> Result<E> {
        match &**e {
            Expr::PatternLambda { params, body, guard } => {
                let (params, guard) = lift_clause(params, guard);
                Ok(rc(Expr::PatternLambda {
                    params: params.iter().map(Post::pattern).collect::<Result<_>>()?,
                    body: Post::expr(body)?,
                    guard: guard.as_ref().map(Post::expr).transpose()?,
                }))
            }
            Expr::StmDef { name, clauses, declared } => Ok(rc(Expr::StmDef { name: name.clone(), clauses: clauses.iter().map(Post::clause).collect::<Result<_>>()?, declared: *declared })),
            Expr::PatDef { pattern, value, eager, update } => Ok(rc(Expr::PatDef {
                pattern: Post::pattern(pattern)?,
                value: Post::expr(value)?,
                eager: *eager,
                update: update.as_ref().map(|u| -> Result<Update> { Ok(Update { name: u.name.clone(), value: Post::expr(&u.value)?, error: u.error.clone() }) }).transpose()?,
            })),
            Expr::TypeDef(d) => Ok(rc(Expr::TypeDef(Post::def(d)?))),
            _ => {
                let mut failure = None;
                let out = map_children(e, &mut |c| match Post::expr(c) {
                    Ok(x) => x,
                    Err(err) => {
                        failure.get_or_insert(err);
                        c.clone()
                    }
                });
                match failure {
                    Some(err) => Err(err),
                    None => Ok(out),
                }
            }
        }
    }
    fn top(t: &TopLevel) -> Result<TopLevel> {
        Ok(match t {
            TopLevel::Def { name, clauses } => TopLevel::Def { name: name.clone(), clauses: clauses.iter().map(Post::clause).collect::<Result<_>>()? },
            TopLevel::Expr(e) => TopLevel::Expr(Post::expr(e)?),
            TopLevel::Type(d) => TopLevel::Type(Post::def(d)?),
            TopLevel::PatDef { pattern, value, eager, update } => TopLevel::PatDef {
                pattern: Post::pattern(pattern)?,
                value: Post::expr(value)?,
                eager: *eager,
                update: update.as_ref().map(|u| -> Result<Update> { Ok(Update { name: u.name.clone(), value: Post::expr(&u.value)?, error: u.error.clone() }) }).transpose()?,
            },
        })
    }
}

pub fn parse(src: &str) -> Result<Program> {
    parse_source(crate::ast::Source { text: src.into(), file: None, library: false }, &HashMap::new())
}
// (fixities: those of the operators declared outside the text.)
pub fn parse_source(source: crate::ast::Source, fixities: &Fixities) -> Result<Program> {
    let source = Rc::new(source);
    // (A failure is of the text it was read from, which parse and import
    // give beside the program's own.)
    read_program(source.clone(), fixities.clone()).map_err(|mut e| {
        e.src.get_or_insert(source);
        e
    })
}
fn read_program(source: Rc<crate::ast::Source>, mut fixities: Fixities) -> Result<Program> {
    let src = &*source.text;
    let toks = lex_source(src)?;
    declare_fixities(&toks, &mut fixities)?;
    let chars: Vec<char> = src.chars().collect();
    let mut p = Parser::new(Rc::new(toks), Rc::new(chars), Rc::new(fixities.clone()));
    if crate::ast::RECORDING.with(|r| r.get()) {
        p.text = Some(source.clone());
    }
    p.check_colons()?;
    let mut out = p.parse_top_level()?;
    p.apply_declarations_top(&mut out)?;
    let mut grouped: Vec<TopLevel> = vec![];
    for t in out {
        let t = Post::top(&t)?;
        match t {
            TopLevel::Def { name, clauses } => join_top(&mut grouped, name, clauses),
            other => grouped.push(other),
        }
    }
    Ok(Program { statements: grouped, fixities })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_the_libraries() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut failures = vec![];
        for dir in ["lib", "lib/std", "lib/std/syntax", "lib/std/meta", "examples", "tests/bench"] {
            let Ok(entries) = std::fs::read_dir(root.join(dir)) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "apn") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if let Err(e) = parse(&text) {
                        failures.push(format!("{}: {} at {:?}", path.display(), e, e.pos));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn operators_group_by_fixity() {
        let p = parse("1 + 2 * 3").unwrap();
        let TopLevel::Expr(e) = &p.statements[0] else { panic!() };
        let Expr::Binop { op, r, .. } = &**e else { panic!() };
        assert_eq!(&**op, "+");
        assert!(matches!(&**r, Expr::Binop { op, .. } if &**op == "*"));
    }
}
