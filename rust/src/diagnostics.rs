// The linter's analyses of a program's tree (src/unused-diagnostics.ts,
// src/division-diagnostics.ts, src/termination-diagnostics.ts): unused
// parameters, literal zero divisors, and calls to oneself with no smaller
// argument. They read the canonical tree (dump.rs, with each expression's
// place), walking it as the TypeScript analyses walk theirs. Like the other
// lint analyses, they never evaluate APN. Places are character indices.

use crate::json::Json;
use std::collections::{BTreeMap, HashSet};

pub struct Found {
    pub start: usize,
    pub end: usize,
    pub code: &'static str,
    pub message: String,
}

fn t(n: &Json) -> &str {
    n.get("t").and_then(Json::str).unwrap_or("")
}
fn p(n: &Json) -> &str {
    n.get("p").and_then(Json::str).unwrap_or("")
}
fn is_pattern(n: &Json) -> bool {
    n.get("p").is_some()
}
fn name(n: &Json) -> &str {
    n.get("name").and_then(Json::str).unwrap_or("")
}
fn field<'a>(n: &'a Json, key: &str) -> &'a Json {
    n.get(key).unwrap_or(&Json::Null)
}
fn items(n: &Json, key: &str) -> Vec<Json> {
    n.get(key).map(|v| v.arr().to_vec()).unwrap_or_default()
}
// An object's values, as JavaScript's Object.values lists them.
fn values(n: &Json) -> Vec<&Json> {
    match n {
        Json::Obj(m) => m.values().collect(),
        Json::Arr(v) => v.iter().collect(),
        _ => vec![],
    }
}
fn composite(n: &Json) -> bool {
    matches!(n, Json::Obj(_) | Json::Arr(_))
}
fn obj(entries: Vec<(&str, Json)>) -> Json {
    Json::Obj(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<BTreeMap<_, _>>())
}
fn starts_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}
fn starts_lower(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}
fn place(n: &Json) -> Option<(usize, usize)> {
    Some((n.get("$start")?.num()? as usize, n.get("$end")?.num()? as usize))
}
// A place's end with trailing whitespace left out.
fn trimmed_end(src: &[char], start: usize, end: usize) -> usize {
    let mut e = end.min(src.len());
    while e > start && src[e - 1].is_whitespace() {
        e -= 1;
    }
    e
}
// A literal's value: its numeric text as a number.
fn literal(n: &Json) -> Option<f64> {
    n.get("v").and_then(Json::str).and_then(|v| v.parse::<f64>().ok())
}

pub fn all(program: &Json, src: &[char]) -> Vec<Found> {
    let mut out = Unused::run(program, src);
    out.extend(division(program, src));
    out.extend(termination(program, src));
    out
}

// The program's statements, an expression one as its value.
fn statements_of(program: &Json) -> Vec<Json> {
    program.arr().iter().map(|node| if t(node) == "expr" { field(node, "value").clone() } else { node.clone() }).collect()
}

// ---- shared with the TypeScript analyses' helpers

// A block's (or program's) statements in order, each given to each: with its
// clauses when it defines a function. A name bound to a value earlier makes
// name k = v an item assignment, not a function; a capitalized one
// destructures or declares a type.
fn definitions_in_order(list: &[Json], outer: &HashSet<String>, ctx: &Context, each: &mut dyn FnMut(&Json, Option<&[Json]>)) {
    let mut values: HashSet<String> = outer.clone();
    for n in list {
        if !matches!(n, Json::Obj(_)) {
            continue;
        }
        if matches!(t(n), "def" | "stmDef") && n.get("clauses").is_some() {
            let clauses = n.get("clauses").unwrap().arr();
            let nm = name(n).to_string();
            if clauses.iter().all(|c| items(c, "params").is_empty()) {
                if !clauses.iter().any(|c| matches!(t(field(c, "body")), "lambda" | "patternLambda")) {
                    values.insert(nm);
                }
                each(n, None);
            } else if !values.contains(&nm) && !starts_upper(&nm) {
                each(n, Some(clauses));
            } else {
                each(n, None);
            }
            continue;
        }
        if t(n) == "patDef" {
            values.extend(ctx.bound(field(n, "pattern")));
        }
        each(n, None);
    }
}
// A lambda written in place, perhaps in parentheses.
fn lambda_in(e: &Json) -> bool {
    if t(e) == "block" && items(e, "stmts").len() == 1 {
        return lambda_in(&items(e, "stmts")[0]);
    }
    matches!(t(e), "lambda" | "patternLambda")
}

// The types a typed pattern may name: the prelude's and the document's.
struct Context {
    type_names: HashSet<String>,
}
impl Context {
    // Vect n a xs is the typed pattern ((Vect n a) xs), as (m : HashMap a b)
    // is: its type's arguments are expressions, and only its last part binds.
    fn typed(&self, q: &Json) -> Json {
        let args = items(q, "args");
        let tag = q.get("tag").and_then(Json::str).unwrap_or("");
        let typed = q.get("typed").is_some_and(Json::bool);
        if p(q) != "constr" || !(typed || self.type_names.contains(tag)) || args.len() < 2 {
            return q.clone();
        }
        let mut f = obj(vec![("t", Json::Str("var".into())), ("name", Json::Str(tag.into()))]);
        for x in &args[..args.len() - 1] {
            let a = match p(x) {
                "var" => obj(vec![("t", Json::Str("var".into())), ("name", Json::Str(name(x).into()))]),
                "int" => obj(vec![("t", Json::Str("int".into())), ("v", field(x, "v").clone())]),
                _ => obj(vec![("t", Json::Str("placeholder".into()))]),
            };
            f = obj(vec![("t", Json::Str("app".into())), ("f", f), ("a", a)]);
        }
        obj(vec![("p", Json::Str("schema".into())), ("type", f), ("value", args[args.len() - 1].clone())])
    }
    // The names a pattern binds.
    fn bound(&self, pattern: &Json) -> Vec<String> {
        let q = self.typed(pattern);
        match p(&q) {
            "var" => vec![name(&q).into()],
            "typeBind" => [vec![name(&q).to_string()], self.bound(field(&q, "value"))].concat(),
            "as" => [self.bound(field(&q, "left")), self.bound(field(&q, "right"))].concat(),
            "schema" => self.bound(field(&q, "value")),
            "list" => items(&q, "v").iter().flat_map(|x| self.bound(x)).collect(),
            "cons" => [self.bound(field(&q, "head")), self.bound(field(&q, "tail"))].concat(),
            "constr" => items(&q, "args").iter().flat_map(|x| self.bound(x)).collect(),
            "recPat" => items(&q, "v").iter().filter_map(|pair| pair.arr().get(1).and_then(Json::str).map(str::to_string)).collect(),
            _ => vec![],
        }
    }
    // The type expressions in a pattern, which may use other parameters.
    fn types(&self, pattern: &Json) -> Vec<Json> {
        let q = self.typed(pattern);
        match p(&q) {
            "schema" => [vec![field(&q, "type").clone()], self.types(field(&q, "value"))].concat(),
            "typeBind" => self.types(field(&q, "value")),
            "as" => [self.types(field(&q, "left")), self.types(field(&q, "right"))].concat(),
            "list" => items(&q, "v").iter().flat_map(|x| self.types(x)).collect(),
            "cons" => [self.types(field(&q, "head")), self.types(field(&q, "tail"))].concat(),
            "constr" => items(&q, "args").iter().flat_map(|x| self.types(x)).collect(),
            _ => vec![],
        }
    }
}

// ---- unused parameters

// Warnings for names a parameter pattern binds but its body never uses:
// write _ to discard a value. Names starting with _ are discarded on purpose.
struct Unused<'a> {
    src: &'a [char],
    ctx: Context,
    defined: HashSet<String>,
    parameters: Vec<Vec<String>>,
    out: Vec<Found>,
}
impl Unused<'_> {
    fn run(program: &Json, src: &[char]) -> Vec<Found> {
        let mut defined = HashSet::new();
        let ctx0 = Context { type_names: HashSet::new() };
        fn collect(n: &Json, ctx: &Context, defined: &mut HashSet<String>) {
            if !composite(n) {
                return;
            }
            if matches!(t(n), "def" | "stmDef") {
                if let Some(nm) = n.get("name").and_then(Json::str) {
                    defined.insert(nm.to_string());
                }
            }
            if t(n) == "patDef" {
                defined.extend(ctx.bound(field(n, "pattern")));
            }
            for v in values(n) {
                collect(v, ctx, defined);
            }
        }
        collect(program, &ctx0, &mut defined);
        let mut type_names: HashSet<String> = ["Vect", "List"].iter().map(|s| s.to_string()).collect();
        type_names.extend(defined.iter().filter(|n| starts_upper(n)).cloned());
        let mut u = Unused { src, ctx: Context { type_names }, defined, parameters: vec![], out: vec![] };
        u.statements(&statements_of(program));
        u.out
    }
    fn report(&mut self, names: &[String], body: &Json, extra: &[Json]) {
        let mut used = HashSet::new();
        let values: HashSet<String> = names.iter().cloned().collect();
        for e in std::iter::once(body).chain(extra) {
            self.free(e, &HashSet::new(), &mut used, &values);
        }
        let Some(start) = first_offset(body) else { return };
        let mut seen = HashSet::new();
        for nm in names {
            if !seen.insert(nm) {
                continue;
            }
            if used.contains(nm) || names.iter().filter(|x| *x == nm).count() > 1 || nm.starts_with('_') || nm.starts_with('$') {
                continue;
            }
            if let Some(at) = last_word(self.src, nm, start) {
                self.out.push(Found { start: at, end: at + nm.chars().count(), code: "unused", message: format!("'{nm}' is never used; write _ to discard it") });
            }
        }
    }
    fn statements(&mut self, list: &[Json]) {
        let outer: HashSet<String> = self.parameters.iter().flatten().cloned().collect();
        let mut found: Vec<(Json, Option<Vec<Json>>)> = vec![];
        let ctx = Context { type_names: self.ctx.type_names.clone() };
        definitions_in_order(list, &outer, &ctx, &mut |node, clauses| found.push((node.clone(), clauses.map(|c| c.to_vec()))));
        for (node, clauses) in found {
            if let Some(clauses) = &clauses {
                // A parameter's type may use an earlier one: n ((SizedInts n) xs).
                for c in clauses {
                    let params = items(c, "params");
                    let names: Vec<String> = params.iter().flat_map(|x| self.ctx.bound(x)).collect();
                    let mut extra: Vec<Json> = c.get("guard").cloned().into_iter().collect();
                    extra.extend(params.iter().flat_map(|x| self.ctx.types(x)));
                    self.report(&names, field(c, "body"), &extra);
                }
                // A name a typed pattern's type binds (a in (List a) xs) is used
                // if the body reads it or another parameter's type repeats it.
                for c in clauses {
                    let params = items(c, "params");
                    let type_names: Vec<String> = params.iter().flat_map(|x| self.ctx.types(x)).flat_map(|x| names_in(&x)).collect();
                    let bound: Vec<String> = self.type_bound(&params).into_iter().filter(|n| type_names.iter().filter(|x| *x == n).count() <= 1).collect();
                    let extra: Vec<Json> = c.get("guard").cloned().into_iter().collect();
                    self.report(&bound, field(c, "body"), &extra);
                }
            }
            if matches!(t(&node), "def" | "stmDef") {
                for c in items(&node, "clauses") {
                    let names = if clauses.is_some() { items(&c, "params").iter().flat_map(|x| self.ctx.bound(x)).collect() } else { vec![] };
                    self.parameters.push(names);
                    self.visit(field(&c, "body"));
                    if let Some(g) = c.get("guard") {
                        self.visit(g);
                    }
                    self.parameters.pop();
                }
            } else {
                self.visit(&node);
            }
        }
    }
    fn visit(&mut self, n: &Json) {
        if let Json::Arr(v) = n {
            for x in v {
                self.visit(x);
            }
            return;
        }
        if !matches!(n, Json::Obj(_)) {
            return;
        }
        // A lambda where a type is expected is a function type, not code: in
        // a pattern or constructor field, beside ==, as isType's first
        // argument, or before .( ).
        if is_pattern(n) || t(n) == "type" {
            return;
        }
        let op = n.get("op").and_then(Json::str);
        if t(n) == "binop" && matches!(op, Some("==" | "!=")) {
            for side in [field(n, "l"), field(n, "r")] {
                if !lambda_in(side) {
                    self.visit(side);
                }
            }
            return;
        }
        if t(n) == "app" && t(field(n, "f")) == "app" && t(field(field(n, "f"), "f")) == "var" && name(field(field(n, "f"), "f")) == "isType" && lambda_in(field(field(n, "f"), "a")) {
            self.visit(field(n, "a"));
            return;
        }
        if t(n) == "recordAccess" && n.get("scoped").is_some_and(Json::bool) && lambda_in(field(n, "rec")) {
            self.visit(field(n, "argument"));
            return;
        }
        if t(n) == "block" {
            self.statements(&items(n, "stmts"));
            return;
        }
        if t(n) == "lambda" {
            let names: Vec<String> = items(n, "params").iter().filter_map(|x| x.str().map(str::to_string)).collect();
            self.report(&names, field(n, "body"), &[]);
        } else if t(n) == "patternLambda" {
            let params = items(n, "params");
            let names: Vec<String> = params.iter().flat_map(|x| self.ctx.bound(x)).collect();
            let mut extra: Vec<Json> = n.get("guard").cloned().into_iter().collect();
            extra.extend(params.iter().flat_map(|x| self.ctx.types(x)));
            self.report(&names, field(n, "body"), &extra);
        }
        for v in values(n) {
            if composite(v) {
                self.visit(v);
            }
        }
    }
    // The names typed patterns' types bind: a lowercase argument (n and a in
    // (Vect n a) xs) that no earlier parameter bound and the document does not define.
    fn type_bound(&self, params: &[Json]) -> Vec<String> {
        let mut earlier: HashSet<String> = HashSet::new();
        let mut found = vec![];
        fn walk(u: &Unused, pattern: &Json, earlier: &mut HashSet<String>, found: &mut Vec<String>) {
            let q = u.ctx.typed(pattern);
            if p(&q) == "schema" {
                let mut args = vec![];
                let mut head = field(&q, "type").clone();
                while t(&head) == "block" && items(&head, "stmts").len() == 1 {
                    head = items(&head, "stmts")[0].clone();
                }
                while t(&head) == "app" {
                    args.insert(0, field(&head, "a").clone());
                    head = field(&head, "f").clone();
                }
                for arg in args {
                    let nm = name(&arg).to_string();
                    if t(&arg) == "var" && starts_lower(&nm) && !earlier.contains(&nm) && !u.defined.contains(&nm) {
                        earlier.insert(nm.clone());
                        found.push(nm);
                    }
                }
                walk(u, field(&q, "value"), earlier, found);
                return;
            }
            for v in values(&q) {
                match v {
                    Json::Arr(xs) => {
                        for x in xs {
                            if is_pattern(x) {
                                walk(u, x, earlier, found);
                            }
                        }
                    }
                    x if is_pattern(x) => walk(u, x, earlier, found),
                    _ => {}
                }
            }
        }
        for q in params {
            walk(self, q, &mut earlier, &mut found);
            earlier.extend(self.ctx.bound(q));
        }
        found
    }
    // Collect the names e uses that the binders inside it do not shadow.
    // values are the parameters being checked: name k = v on one assigns an
    // item (as at runtime, where it is bound to a value), using the name and k.
    fn free(&self, e: &Json, shadowed: &HashSet<String>, used: &mut HashSet<String>, vals: &HashSet<String>) {
        if let Json::Arr(v) = e {
            for x in v {
                self.free(x, shadowed, used, vals);
            }
            return;
        }
        if !matches!(e, Json::Obj(_)) {
            return;
        }
        let within = |u: &Unused, names: &[String], parts: &[&Json], used: &mut HashSet<String>| {
            let mut inner = shadowed.clone();
            inner.extend(names.iter().cloned());
            let outer: HashSet<String> = vals.iter().filter(|n| !names.contains(n)).cloned().collect();
            for part in parts {
                u.free(part, &inner, used, &outer);
            }
        };
        let assigns = |s: &Json| t(s) == "stmDef" && vals.contains(name(s)) && !shadowed.contains(name(s)) && items(s, "clauses").iter().all(|c| !items(c, "params").is_empty());
        match t(e) {
            "var" => {
                if !shadowed.contains(name(e)) {
                    used.insert(name(e).to_string());
                }
                return;
            }
            "lambda" => {
                let names: Vec<String> = items(e, "params").iter().filter_map(|x| x.str().map(str::to_string)).collect();
                within(self, &names, &[field(e, "body")], used);
                return;
            }
            "patternLambda" => {
                let names: Vec<String> = items(e, "params").iter().flat_map(|x| self.ctx.bound(x)).collect();
                within(self, &names, &[field(e, "body"), field(e, "guard"), field(e, "params")], used);
                return;
            }
            "block" => {
                // Definitions in a block are visible to all of its statements. An
                // update (model.time = t) binds nothing new: it reads the record
                // and rebinds it, and its pattern names fields.
                let statements = items(e, "stmts");
                for s in &statements {
                    if !assigns(s) {
                        continue;
                    }
                    used.insert(name(s).to_string());
                    for c in items(s, "clauses") {
                        for nm in items(&c, "params").iter().flat_map(|x| self.ctx.bound(x)) {
                            if !shadowed.contains(&nm) {
                                used.insert(nm);
                            }
                        }
                    }
                }
                let names: Vec<String> = statements.iter().flat_map(|s| match t(s) {
                    "stmDef" if !assigns(s) => vec![name(s).to_string()],
                    "patDef" if s.get("update").is_none() => self.ctx.bound(field(s, "pattern")),
                    _ => vec![],
                }).collect();
                let parts: Vec<Json> = statements.iter().map(|s| if assigns(s) { Json::Arr(items(s, "clauses").iter().map(|c| field(c, "body").clone()).collect()) } else { s.clone() }).collect();
                let all = Json::Arr(parts);
                within(self, &names, &[&all], used);
                return;
            }
            "stmDef" | "def" => {
                for c in items(e, "clauses") {
                    let names: Vec<String> = items(&c, "params").iter().flat_map(|x| self.ctx.bound(x)).collect();
                    within(self, &names, &[field(&c, "body"), field(&c, "guard"), field(&c, "params")], used);
                }
                return;
            }
            "patDef" => {
                self.free(field(e, "value"), shadowed, used, vals);
                self.free(field(e, "pattern"), shadowed, used, vals);
                if let Some(u) = e.get("update") {
                    self.free(u, shadowed, used, vals);
                }
                return;
            }
            _ => {}
        }
        // Patterns hold expressions only in their types.
        if is_pattern(e) {
            let q = self.ctx.typed(e);
            if q != *e {
                self.free(&q, shadowed, used, vals);
                return;
            }
            // A lambda as a pattern's type ((k : t -> b)) is a function type: it uses its names.
            if p(e) == "schema" && lambda_in(field(e, "type")) {
                for nm in type_names_in(field(e, "type")) {
                    if !shadowed.contains(&nm) {
                        used.insert(nm);
                    }
                }
            } else if p(e) == "schema" {
                self.free(field(e, "type"), shadowed, used, vals);
            }
            for v in values(e) {
                if matches!(v, Json::Arr(_)) || is_pattern(v) {
                    self.free(v, shadowed, used, vals);
                }
            }
            return;
        }
        for v in values(e) {
            if composite(v) {
                self.free(v, shadowed, used, vals);
            }
        }
    }
}
fn names_in(e: &Json) -> Vec<String> {
    match e {
        Json::Arr(v) => v.iter().flat_map(names_in).collect(),
        Json::Obj(_) if t(e) == "var" => vec![name(e).to_string()],
        Json::Obj(_) => values(e).into_iter().flat_map(names_in).collect(),
        _ => vec![],
    }
}
// The names a function type uses: a -> b's input a too, written as a parameter.
fn type_names_in(e: &Json) -> Vec<String> {
    if t(e) == "lambda" {
        let mut out: Vec<String> = items(e, "params").iter().filter_map(|x| x.str().map(str::to_string)).collect();
        out.extend(type_names_in(field(e, "body")));
        return out;
    }
    if t(e) == "block" && items(e, "stmts").len() == 1 {
        return type_names_in(&items(e, "stmts")[0]);
    }
    names_in(e)
}
// Where an expression's source starts: its own place or its earliest part's.
fn first_offset(e: &Json) -> Option<usize> {
    if !composite(e) {
        return None;
    }
    let mut best = place(e).map(|(s, _)| s);
    for v in values(e) {
        if let Some(at) = first_offset(v) {
            if best.is_none_or(|b| at < b) {
                best = Some(at);
            }
        }
    }
    best
}
// The last whole-word occurrence of name before an offset: the parameter,
// which comes before its body.
fn last_word(src: &[char], nm: &str, before: usize) -> Option<usize> {
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || "_$'".contains(*c));
    let chars: Vec<char> = nm.chars().collect();
    let mut at = before.min(src.len()).checked_sub(chars.len())?;
    loop {
        if src[at..].starts_with(&chars) && !word(at.checked_sub(1).and_then(|i| src.get(i))) && !word(src.get(at + chars.len())) {
            return Some(at);
        }
        at = at.checked_sub(1)?;
    }
}

// ---- zero divisors

// Warnings for a literal zero divisor: x / 0, x % 0, quotient x 0, remainder
// x 0, modulo x 0. Each fails when demanded, except / with a Float dividend,
// which gives an infinity; a zero Float divisor of / is IEEE division.
fn division(program: &Json, src: &[char]) -> Vec<Found> {
    let mut out = vec![];
    fn zero(e: &Json, floats: bool) -> bool {
        if t(e) == "block" && items(e, "stmts").len() == 1 {
            return zero(&items(e, "stmts")[0], floats);
        }
        if t(e) == "unop" && e.get("op").and_then(Json::str) == Some("neg") {
            return zero(field(e, "e"), floats);
        }
        t(e) == "int" && literal(e) == Some(0.0) || floats && t(e) == "float" && literal(e) == Some(0.0)
    }
    fn floating(e: &Json) -> bool {
        if t(e) == "block" && items(e, "stmts").len() == 1 {
            return floating(&items(e, "stmts")[0]);
        }
        if t(e) == "unop" && e.get("op").and_then(Json::str) == Some("neg") {
            return floating(field(e, "e"));
        }
        t(e) == "float"
    }
    fn visit(n: &Json, src: &[char], out: &mut Vec<Found>) {
        if let Json::Arr(v) = n {
            for x in v {
                visit(x, src, out);
            }
            return;
        }
        if !matches!(n, Json::Obj(_)) || is_pattern(n) {
            return;
        }
        let mut report = |divisor: &Json, message: &str| {
            if let Some((start, end)) = place(divisor) {
                out.push(Found { start, end: trimmed_end(src, start, end), code: "zeroDivisor", message: message.into() });
            }
        };
        let op = n.get("op").and_then(Json::str);
        if t(n) == "binop" && op == Some("/") && zero(field(n, "r"), false) && !floating(field(n, "l")) {
            report(field(n, "r"), "division by zero fails unless the dividend is a Float; safeDiv gives None for a zero divisor");
        } else if t(n) == "binop" && op == Some("%") && zero(field(n, "r"), true) {
            report(field(n, "r"), "remainder by zero always fails");
        } else if t(n) == "app" && zero(field(n, "a"), true) {
            let f = field(n, "f");
            let head = if t(f) == "app" && t(field(f, "f")) == "var" { Some(name(field(f, "f"))) } else { None };
            if head == Some("quotient") {
                report(field(n, "a"), "division by zero always fails");
            }
            if matches!(head, Some("remainder" | "modulo")) {
                report(field(n, "a"), "remainder by zero always fails");
            }
        }
        for v in values(n) {
            if composite(v) {
                visit(v, src, out);
            }
        }
    }
    visit(program, src, &mut out);
    out
}

// ---- calls that may never finish

// Warnings for a function that calls itself with no smaller argument where
// the call is certainly evaluated: f n = f (n + 1). An argument is smaller
// when it is part of what a parameter's pattern took apart (xs from x :: xs,
// k from Succ k), the parameter minus a positive number (n - 1), or tail of
// it. A call under a lazy constructor (n :: nats (n + 1)), in another
// function's argument, a lambda or a block (an action's loop) is not
// evaluated by the call itself, so it is not reported.
fn termination(program: &Json, src: &[char]) -> Vec<Found> {
    let ctx = Context { type_names: HashSet::new() };
    let mut out = vec![];
    fn statements(list: &[Json], ctx: &Context, src: &[char], out: &mut Vec<Found>) {
        let mut found: Vec<(Json, Option<Vec<Json>>)> = vec![];
        definitions_in_order(list, &HashSet::new(), ctx, &mut |node, clauses| found.push((node.clone(), clauses.map(|c| c.to_vec()))));
        for (node, clauses) in found {
            if let Some(clauses) = clauses {
                check(name(&node), &clauses, src, out);
            }
            visit(&node, ctx, src, out);
        }
    }
    fn visit(n: &Json, ctx: &Context, src: &[char], out: &mut Vec<Found>) {
        if let Json::Arr(v) = n {
            for x in v {
                visit(x, ctx, src, out);
            }
            return;
        }
        if !matches!(n, Json::Obj(_)) {
            return;
        }
        if t(n) == "block" {
            statements(&items(n, "stmts"), ctx, src, out);
            return;
        }
        for v in values(n) {
            if composite(v) {
                visit(v, ctx, src, out);
            }
        }
    }
    fn check(nm: &str, clauses: &[Json], src: &[char], out: &mut Vec<Found>) {
        let arity = clauses.first().map_or(0, |c| items(c, "params").len());
        if arity == 0 || !starts_lower(nm) {
            return;
        }
        for clause in clauses {
            let params = items(clause, "params");
            if params.len() != arity || params.iter().any(|q| binds(q, nm)) {
                continue;
            }
            let body = field(clause, "body");
            for (call, args) in strict_calls(body, nm, arity) {
                if args.iter().zip(&params).any(|(a, q)| smaller(a, q)) {
                    continue;
                }
                let Some((start, end)) = place(&call).or_else(|| place(body)) else { continue };
                out.push(Found { start, end: trimmed_end(src, start, end), code: "termination", message: format!("'{nm}' calls itself without a smaller argument; it may never finish") });
            }
        }
    }
    statements(&statements_of(program), &ctx, src, &mut out);
    out
}
// The operators and prelude functions that evaluate their first operands,
// and how many (++ its left one).
fn strict(head: &str) -> usize {
    match head {
        "+" | "-" | "*" | "/" | "%" | "^" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => 2,
        "++" | "negate" | "not" | "truthy" => 1,
        _ => 0,
    }
}
// The self-calls (name applied to at least arity arguments) that evaluating e
// certainly evaluates: through branches and strict operands, not into other
// functions' arguments, lambdas or blocks. Sugar is read as its core.
fn strict_calls(e: &Json, nm: &str, arity: usize) -> Vec<(Json, Vec<Json>)> {
    let go = |x: &Json| strict_calls(x, nm, arity);
    match t(e) {
        // (-x is negate x; c ? a : b runs truthy c and one branch.)
        "unop" => go(field(e, "e")),
        "ternary" => [go(field(e, "cond")), go(field(e, "then")), go(field(e, "els"))].concat(),
        // (a op b is (op a) b: the operator's strict operands.)
        "binop" if !e.get("reassociate").is_some_and(Json::bool) => {
            let op = e.get("op").and_then(Json::str).unwrap_or("");
            [field(e, "l"), field(e, "r")].into_iter().take(strict(op)).flat_map(go).collect()
        }
        "app" => {
            // A match on a Bool (c ? a : b written as its record) runs its value and one branch.
            let a = field(e, "a");
            let f = field(e, "f");
            if t(a) == "record" && items(a, "v").len() == 2 {
                let given: Vec<(String, Json)> = items(a, "v").iter().filter_map(|pair| Some((pair.arr().first()?.str()?.to_string(), pair.arr().get(1)?.clone()))).collect();
                let yes = given.iter().find(|(k, _)| k == "True");
                let no = given.iter().find(|(k, _)| k == "False");
                if let (Some((_, yes)), Some((_, no))) = (yes, no) {
                    if t(f) == "bool" || t(f) == "app" && t(field(f, "f")) == "var" && name(field(f, "f")) == "truthy" {
                        return [go(f), go(yes), go(no)].concat();
                    }
                }
            }
            let mut args = vec![];
            let mut head = e.clone();
            while t(&head) == "app" {
                args.insert(0, field(&head, "a").clone());
                head = field(&head, "f").clone();
            }
            if t(&head) == "var" && name(&head) == nm && args.len() >= arity {
                return vec![(e.clone(), args[..arity].to_vec())];
            }
            if t(&head) == "var" {
                return args.iter().take(strict(name(&head))).flat_map(go).collect();
            }
            go(&head)
        }
        _ => vec![],
    }
}
// Is arg smaller than what the parameter received?
fn smaller(arg: &Json, q: &Json) -> bool {
    let mut arg = arg.clone();
    while t(&arg) == "block" && items(&arg, "stmts").len() == 1 {
        arg = items(&arg, "stmts")[0].clone();
    }
    let (whole, parts) = (whole_names(q), part_names(q));
    if t(&arg) == "var" {
        return parts.contains(name(&arg));
    }
    // n - 1, n - k for a positive literal k.
    let l = field(&arg, "l");
    if t(&arg) == "binop" && arg.get("op").and_then(Json::str) == Some("-") && t(l) == "var" && (whole.contains(name(l)) || parts.contains(name(l))) {
        let r = field(&arg, "r");
        return matches!(t(r), "int" | "float") && literal(r).is_some_and(|v| v > 0.0);
    }
    // tail xs: a list after its first element.
    let (f, a) = (field(&arg, "f"), field(&arg, "a"));
    if t(&arg) == "app" && t(f) == "var" && name(f) == "tail" && t(a) == "var" {
        return whole.contains(name(a)) || parts.contains(name(a));
    }
    false
}
fn numeric_tag(tag: &str) -> bool {
    ["Int", "UInt", "Float", "Number", "Integer"].iter().any(|p| tag.starts_with(p))
}
// The names a pattern binds to the whole argument (n, (Int n), all@...).
fn whole_names(q: &Json) -> HashSet<String> {
    match p(q) {
        "var" => [name(q).to_string()].into(),
        "as" => whole_names(field(q, "left")).union(&whole_names(field(q, "right"))).cloned().collect(),
        "typeBind" | "schema" => whole_names(field(q, "value")),
        "constr" if numeric_tag(q.get("tag").and_then(Json::str).unwrap_or("")) && items(q, "args").len() == 1 => whole_names(&items(q, "args")[0]),
        _ => HashSet::new(),
    }
}
// The names a pattern binds to parts of the argument, each smaller than it.
fn part_names(q: &Json) -> HashSet<String> {
    fn all(q: &Json) -> Vec<String> {
        match p(q) {
            "var" => vec![name(q).into()],
            "as" => [all(field(q, "left")), all(field(q, "right"))].concat(),
            "typeBind" => [vec![name(q).to_string()], all(field(q, "value"))].concat(),
            "schema" => all(field(q, "value")),
            "list" => items(q, "v").iter().flat_map(all).collect(),
            "cons" => [all(field(q, "head")), all(field(q, "tail"))].concat(),
            "constr" => items(q, "args").iter().flat_map(all).collect(),
            "recPat" => items(q, "v").iter().filter_map(|pair| pair.arr().get(1).and_then(Json::str).map(str::to_string)).collect(),
            _ => vec![],
        }
    }
    match p(q) {
        "as" => part_names(field(q, "left")).union(&part_names(field(q, "right"))).cloned().collect(),
        "typeBind" | "schema" => part_names(field(q, "value")),
        "list" | "cons" | "recPat" => all(q).into_iter().collect(),
        // A constructor's fields are parts (Succ k, Some x); a numeric type's payload is the whole.
        "constr" if numeric_tag(q.get("tag").and_then(Json::str).unwrap_or("")) => HashSet::new(),
        "constr" => all(q).into_iter().collect(),
        _ => HashSet::new(),
    }
}
// Does the pattern bind name (shadowing the function)?
fn binds(q: &Json, nm: &str) -> bool {
    whole_names(q).contains(nm) || part_names(q).contains(nm)
}

// ---- matches

// Alternatives that never run, and matches on a family's value that leave
// constructors uncovered (src/match-diagnostics.ts). The families it knows
// are the program's and those the modules it imports and the files it loads
// declare (resolved from directory, and read only). Unknown families or
// dynamic handler lists are left to the run; guards cannot establish total
// coverage. Clauses are tried most specific first, as the engine tries them.
pub mod matches {
    use super::Found;
    use crate::ast::{children, is_use, literal_call, location, Clause, Expr, Pattern, TopLevel, E};
    use crate::engine::Engine;
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    type Scope = HashMap<Rc<str>, Option<Rc<str>>>;
    #[derive(Clone)]
    struct Source {
        key: String,
        text: String,
        directory: PathBuf,
    }
    struct Matches<'a> {
        engine: &'a mut Engine,
        src: &'a [char],
        families: HashMap<Rc<str>, Vec<(Rc<str>, usize)>>,
        parameters: HashMap<Rc<str>, usize>,
        constructors: HashMap<Rc<str>, Rc<str>>,
        visited: HashSet<String>,
        out: Vec<Found>,
    }

    pub fn run(statements: &[TopLevel], src: &[char], directory: &Path, engine: &mut Engine) -> Vec<Found> {
        let mut m = Matches { engine, src, families: HashMap::new(), parameters: HashMap::new(), constructors: HashMap::new(), visited: HashSet::new(), out: vec![] };
        m.declare(statements, directory);
        let mut top: Scope = HashMap::new();
        for node in statements {
            if let TopLevel::Def { name, .. } = node {
                top.insert(name.clone(), None);
            }
        }
        for node in statements {
            match node {
                TopLevel::Def { clauses, .. } => {
                    for c in clauses {
                        let mut scope = top.clone();
                        for q in &c.params {
                            m.bind(q, &mut scope);
                        }
                        m.visit(&c.body, &scope);
                    }
                }
                TopLevel::Expr(e) => m.visit(e, &top),
                TopLevel::PatDef { pattern, value, .. } => {
                    m.bind(pattern, &mut top);
                    m.visit(value, &top);
                }
                TopLevel::Type(_) => {}
            }
        }
        m.out
    }

    impl Matches<'_> {
        fn add(&mut self, def: &crate::ast::DataDef) {
            self.families.insert(def.name.clone(), def.variants.iter().map(|v| (v.tag.clone(), v.arity)).collect());
            self.parameters.insert(def.name.clone(), def.parameters.len());
            for v in &def.variants {
                self.constructors.insert(v.tag.clone(), def.name.clone());
            }
        }
        // A module's files, by the path an import names, from a file's folder.
        fn module_sources(&mut self, spec: &str, from: &Path) -> Vec<Source> {
            self.engine.source_dir = from.to_path_buf();
            let Some((key, file, _)) = self.engine.resolve(spec) else { return vec![] };
            let Some(file) = file else { return vec![] };
            let Ok(text) = std::fs::read_to_string(&file) else { return vec![] };
            vec![Source { key: format!("{key}#0"), text, directory: file.parent().map(Path::to_path_buf).unwrap_or_default() }]
        }
        // The files an expression brings in: a module it imports or a file it
        // loads (also through Dynamic), resolved from a file's folder.
        fn sources_of(&mut self, e: &E, from: &Path) -> Vec<Source> {
            match &**e {
                Expr::Block { stmts, style: '(' } if stmts.len() == 1 => return self.sources_of(&stmts[0], from),
                Expr::App { f, a, .. } | Expr::Pipe { f, x: a } if matches!(&**f, Expr::Var(n) if &**n == "Dynamic") => return self.sources_of(a, from),
                _ => {}
            }
            if let Some(spec) = literal_call(e, "import") {
                return self.module_sources(spec, from);
            }
            let Some(name) = literal_call(e, "load") else { return vec![] };
            let path = crate::files::normal(&from.join(format!("{name}.apn")));
            match std::fs::read_to_string(&path) {
                Ok(text) => vec![Source { key: path.display().to_string(), text, directory: path.parent().map(Path::to_path_buf).unwrap_or_default() }],
                Err(_) => vec![],
            }
        }
        // A file's families, and those of what it imports, loads, or opens
        // with [..]: a record bound to an import or a load, either written in
        // place, or a list of them.
        fn declare(&mut self, statements: &[TopLevel], from: &Path) {
            let mut records: HashMap<Rc<str>, (Vec<Source>, Option<String>)> = HashMap::new();
            for node in statements {
                if let TopLevel::Type(def) = node {
                    self.add(def);
                }
                let bound = match node {
                    TopLevel::Def { name, clauses } if clauses[0].params.is_empty() => Some((name.clone(), clauses[0].body.clone())),
                    TopLevel::PatDef { pattern: Pattern::Var(name), value, .. } => Some((name.clone(), value.clone())),
                    _ => None,
                };
                if let Some((name, e)) = bound {
                    let sources = self.sources_of(&e, from);
                    records.insert(name, (sources, literal_call(&e, "import").map(str::to_string)));
                }
                let TopLevel::Expr(e) = node else { continue };
                if let Some(opened) = is_use(e) {
                    let sources = self.used(opened, &records, from);
                    self.open(sources);
                }
                if let Expr::Record { items: Some(items), .. } = &**e {
                    for item in items {
                        if let Expr::TypeDef(def) = &**item {
                            self.add(def);
                        }
                        if let Some(opened) = is_use(item) {
                            let sources = self.used(opened, &records, from);
                            self.open(sources);
                        }
                    }
                }
            }
        }
        fn used(&mut self, e: &E, records: &HashMap<Rc<str>, (Vec<Source>, Option<String>)>, from: &Path) -> Vec<Source> {
            let spec_of = |e: &Expr| match e {
                Expr::Var(n) => records.get(n).and_then(|(_, s)| s.clone()),
                _ => None,
            };
            match &**e {
                Expr::Var(n) => records.get(n).map(|(s, _)| s.clone()).unwrap_or_default(),
                Expr::List { v, .. } => v.iter().flat_map(|x| self.used(x, records, from)).collect(),
                Expr::RecordAccess { rec, field, scoped: false, .. } if spec_of(rec).is_some() => {
                    let spec = format!("{}/{field}", spec_of(rec).unwrap());
                    self.module_sources(&spec, from)
                }
                Expr::Pluck { rec, entries, .. } if spec_of(rec).is_some() => {
                    let spec = spec_of(rec).unwrap();
                    entries.iter().flat_map(|entry| match entry {
                        crate::ast::Entry::Key(k) => self.module_sources(&format!("{spec}/{k}"), from),
                        _ => vec![],
                    }).collect()
                }
                _ => self.sources_of(e, from),
            }
        }
        fn open(&mut self, sources: Vec<Source>) {
            for source in sources {
                if !self.visited.insert(source.key.clone()) {
                    continue;
                }
                let recording = crate::ast::RECORDING.with(|r| r.replace(false));
                let parsed = crate::parser::parse(&source.text);
                crate::ast::RECORDING.with(|r| r.set(recording));
                if let Ok(program) = parsed {
                    self.declare(&program.statements, &source.directory);
                }
            }
        }
        fn bind(&self, pattern: &Pattern, scope: &mut Scope) {
            match pattern {
                Pattern::Var(n) => {
                    scope.insert(n.clone(), None);
                }
                Pattern::TypeBind { name, value } => {
                    scope.insert(name.clone(), None);
                    self.bind(value, scope);
                }
                Pattern::Constr { tag, args, .. } => {
                    for a in args {
                        self.bind(a, scope);
                    }
                    // (Option _ value): the pattern after the type's parameters is its value.
                    if let (Some(count), true) = (self.parameters.get(tag), self.families.contains_key(tag)) {
                        if args.len() == count + 1 {
                            if let Pattern::Var(v) = &args[*count] {
                                scope.insert(v.clone(), Some(tag.clone()));
                            }
                        }
                    }
                }
                Pattern::As { left, right } => {
                    self.bind(left, scope);
                    self.bind(right, scope);
                }
                Pattern::Schema { value, .. } | Pattern::Guarded { value, .. } => self.bind(value, scope),
                Pattern::List(v) => {
                    for x in v {
                        self.bind(x, scope);
                    }
                }
                Pattern::Cons { head, tail, .. } => {
                    self.bind(head, scope);
                    self.bind(tail, scope);
                }
                _ => {}
            }
        }
        fn family_of(&self, e: &Expr, scope: &Scope) -> Option<Rc<str>> {
            match e {
                Expr::Var(n) => match scope.get(n) {
                    Some(f) => f.clone(),
                    None => self.constructors.get(n).cloned(),
                },
                Expr::App { f, .. } => self.family_of(f, scope),
                _ => None,
            }
        }
        fn line_of(&self, e: &E) -> Option<usize> {
            location(e).map(|(start, ..)| start)
        }
        fn visit(&mut self, e: &E, scope: &Scope) {
            let written = match &**e {
                Expr::Binop { op, l, r, .. } if &**op == "~" => Some((l.clone(), r.clone())),
                Expr::App { f, a, .. } => match &**f {
                    Expr::App { f: g, a: value, .. } if matches!(&**g, Expr::Var(n) if &**n == "~") => Some((value.clone(), a.clone())),
                    _ => None,
                },
                _ => None,
            };
            if let (Some((value, alternatives)), false) = (written, scope.contains_key("~")) {
                if let Expr::List { v: alts, .. } = &*alternatives {
                    self.check_match(e, &value, alts, scope);
                }
            }
            match &**e {
                Expr::Lambda { params, body } => {
                    let mut inner = scope.clone();
                    for n in params {
                        inner.insert(n.clone(), None);
                    }
                    self.visit(body, &inner);
                }
                Expr::PatternLambda { params, body, guard } => {
                    let mut inner = scope.clone();
                    for q in params {
                        self.bind(q, &mut inner);
                    }
                    if let Some(g) = guard {
                        self.visit(g, &inner);
                    }
                    self.visit(body, &inner);
                }
                Expr::StmDef { name, clauses, .. } => {
                    for c in clauses {
                        let mut inner = scope.clone();
                        inner.insert(name.clone(), None);
                        for q in &c.params {
                            self.bind(q, &mut inner);
                        }
                        self.visit(&c.body, &inner);
                    }
                }
                Expr::Block { stmts, .. } => {
                    let mut inner = scope.clone();
                    for s in stmts {
                        match &**s {
                            Expr::StmDef { name, .. } => {
                                inner.insert(name.clone(), None);
                            }
                            Expr::PatDef { pattern, .. } => self.bind(pattern, &mut inner),
                            _ => {}
                        }
                        self.visit(s, &inner);
                    }
                }
                _ => {
                    for child in children(e) {
                        self.visit(&child, scope);
                    }
                }
            }
        }
        fn check_match(&mut self, e: &E, value: &E, alts: &[E], scope: &Scope) {
            let mut alternatives: Vec<(Clause, E)> = vec![];
            for a in alts {
                match &**a {
                    Expr::PatternLambda { params, body, guard } => alternatives.push((Clause { params: params.clone(), body: body.clone(), guard: guard.clone() }, a.clone())),
                    Expr::Lambda { params, body } => alternatives.push((Clause { params: params.iter().map(|n| Pattern::Var(n.clone())).collect(), body: body.clone(), guard: None }, a.clone())),
                    _ => {}
                }
            }
            let env = self.engine.standard_scope();
            let clauses: Vec<Clause> = alternatives.iter().map(|(c, _)| c.clone()).collect();
            let Ok(places) = self.engine.clause_places(&clauses, &env) else { return };
            for (n, (alt, at)) in alternatives.iter().enumerate() {
                let mut never = false;
                for (m, (other, _)) in alternatives.iter().enumerate() {
                    if places[m] < places[n] && other.guard.is_none() && self.engine.takes_all(other, alt, &env).unwrap_or(false) {
                        never = true;
                        break;
                    }
                }
                if let (true, Some(start)) = (never, self.line_of(&alt.body).or_else(|| self.line_of(at))) {
                    let line_start = self.src[..start.min(self.src.len())].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
                    self.out.push(Found { start: line_start, end: start, code: "unreachable-clause", message: "This alternative never runs: an earlier one takes every value it does.".into() });
                }
            }
            let Some(family) = self.family_of(value, scope) else { return };
            let Some(variants) = self.families.get(&family).cloned() else { return };
            if !alts.iter().all(|a| match &**a {
                Expr::PatternLambda { params, .. } => params.len() == 1,
                Expr::Lambda { params, .. } => params.len() == 1,
                _ => false,
            }) {
                return;
            }
            let mut covered: HashSet<Rc<str>> = HashSet::new();
            let mut catch_all = false;
            for alt in alts {
                let (params, guard) = match &**alt {
                    Expr::Lambda { .. } => {
                        catch_all = true;
                        break;
                    }
                    Expr::PatternLambda { params, guard, .. } => (params, guard),
                    _ => continue,
                };
                if guard.is_some() {
                    continue;
                }
                let irrefutable = |q: &Pattern| matches!(q, Pattern::Wildcard | Pattern::Var(_));
                let q = &params[0];
                if irrefutable(q) {
                    catch_all = true;
                    break;
                }
                if let Pattern::Constr { tag, args, .. } = q {
                    if variants.iter().any(|(t, arity)| t == tag && *arity == args.len()) && args.iter().all(irrefutable) {
                        // (Repeated binders impose equality, so cannot prove coverage.)
                        let names: Vec<&Rc<str>> = args.iter().filter_map(|x| match x {
                            Pattern::Var(n) if &**n != "_" => Some(n),
                            _ => None,
                        }).collect();
                        if names.iter().collect::<HashSet<_>>().len() == names.len() {
                            covered.insert(tag.clone());
                        }
                    }
                }
            }
            let missing: Vec<&str> = variants.iter().filter(|(t, _)| !covered.contains(t)).map(|(t, _)| &**t).collect();
            if let (false, false, Some((start, ..))) = (catch_all, missing.is_empty(), location(e)) {
                self.out.push(Found { start, end: start + 5, code: "non-exhaustive-match", message: format!("No unconditional alternative covers {} in {family}.", missing.join(", ")) });
            }
        }
    }
}
