// The checker's prover: whether the facts a path learned show a condition on
// values only the run knows. Comparisons are linear constraints over terms
// (each term the arithmetic does not take apart is a variable, a list's
// length among them), and a condition holds where its negation and the facts
// have no solution, found by eliminating the variables one at a time
// (Fourier-Motzkin) over exact rationals. It proves, or says it cannot: a
// limit reached (too many constraints, a number too large) is "cannot".
use super::typed::{Range, Term};
use std::rc::Rc;

// A rational, its denominator positive.
#[derive(Clone, Copy, PartialEq)]
struct Q(i128, i128);

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}
impl Q {
    fn new(n: i128, d: i128) -> Option<Q> {
        if d == 0 {
            return None;
        }
        if d == 1 {
            return Some(Q(n, 1));
        }
        let g = gcd(n, d);
        let s = if d < 0 { -1 } else { 1 };
        Some(Q(s * n / g, s * d / g))
    }
    fn int(n: i128) -> Q {
        Q(n, 1)
    }
    fn add(self, o: Q) -> Option<Q> {
        Q::new(self.0.checked_mul(o.1)?.checked_add(o.0.checked_mul(self.1)?)?, self.1.checked_mul(o.1)?)
    }
    fn mul(self, o: Q) -> Option<Q> {
        Q::new(self.0.checked_mul(o.0)?, self.1.checked_mul(o.1)?)
    }
    fn neg(self) -> Q {
        Q(-self.0, self.1)
    }
    fn sign(self) -> i128 {
        self.0.signum()
    }
}

// A sum of rational multiples of terms and a constant.
#[derive(Clone)]
struct Lin {
    parts: Vec<(Rc<Term>, Q)>,
    constant: Q,
}
impl Lin {
    fn constant(q: Q) -> Lin {
        Lin { parts: vec![], constant: q }
    }
    fn var(t: Rc<Term>) -> Lin {
        Lin { parts: vec![(t, Q::int(1))], constant: Q::int(0) }
    }
    fn scaled(&self, k: Q) -> Option<Lin> {
        let mut parts = vec![];
        for (t, q) in &self.parts {
            parts.push((t.clone(), q.mul(k)?));
        }
        Some(Lin { parts, constant: self.constant.mul(k)? })
    }
    fn plus(&self, o: &Lin) -> Option<Lin> {
        let mut parts = self.parts.clone();
        for (t, q) in &o.parts {
            match parts.iter_mut().find(|(u, _)| **u == **t) {
                Some((_, p)) => *p = p.add(*q)?,
                None => parts.push((t.clone(), *q)),
            }
        }
        parts.retain(|(_, q)| q.0 != 0);
        Some(Lin { parts, constant: self.constant.add(o.constant)? })
    }
    fn coefficient(&self, t: &Term) -> Q {
        self.parts.iter().find(|(u, _)| **u == *t).map_or(Q::int(0), |(_, q)| *q)
    }
}

// lin >= 0, or lin > 0 when strict.
#[derive(Clone)]
struct Constraint {
    lin: Lin,
    strict: bool,
}

fn number(text: &str) -> Option<Q> {
    if let Some((n, d)) = text.split_once('/') {
        return Q::new(n.trim().parse().ok()?, d.trim().parse().ok()?);
    }
    if let Ok(n) = text.parse::<i128>() {
        return Some(Q::int(n));
    }
    let (whole, frac) = text.split_once('.')?;
    let digits = frac.len() as u32;
    if digits > 18 || frac.contains(|c: char| !c.is_ascii_digit()) {
        return None;
    }
    let scale = 10i128.checked_pow(digits)?;
    let negative = whole.starts_with('-');
    let w: i128 = whole.trim_start_matches('-').parse().ok()?;
    let f: i128 = frac.parse().ok()?;
    let n = w.checked_mul(scale)?.checked_add(f)?;
    Q::new(if negative { -n } else { n }, scale)
}

// The whole numbers a number written is between.
pub(super) fn around(text: &str) -> Range {
    number(text).map_or((None, None), |q| (Some(q.0.div_euclid(q.1)), Some(-(-q.0).div_euclid(q.1))))
}

// A term as a linear sum: what the arithmetic natives make of their parts,
// any other term a variable of its own.
fn linear(t: &Rc<Term>) -> Option<Lin> {
    match &**t {
        Term::Known(text) => Some(Lin::constant(number(text)?)),
        Term::Call(op, args) => match (&**op, args.as_slice()) {
            ("intrinsics.add", [a, b]) => linear(a)?.plus(&linear(b)?),
            ("intrinsics.sub", [a, b]) => linear(a)?.plus(&linear(b)?.scaled(Q::int(-1))?),
            ("intrinsics.negate", [a]) => linear(a)?.scaled(Q::int(-1)),
            ("intrinsics.mul", [a, b]) => {
                let (x, y) = (linear(a)?, linear(b)?);
                match (x.parts.is_empty(), y.parts.is_empty()) {
                    (true, _) => y.scaled(x.constant),
                    (_, true) => x.scaled(y.constant),
                    _ => Some(Lin::var(t.clone())),
                }
            }
            ("intrinsics.div", [a, b]) => match (linear(a)?, linear(b)?) {
                (x, y) if y.parts.is_empty() && y.constant.0 != 0 => x.scaled(Q::new(y.constant.1, y.constant.0)?),
                _ => Some(Lin::var(t.clone())),
            },
            _ => Some(Lin::var(t.clone())),
        },
        Term::Atom(_) => Some(Lin::var(t.clone())),
    }
}

fn is_length(t: &Term) -> bool {
    matches!(t, Term::Call(op, args) if &**op == "length" && args.len() == 1)
}
fn length_of(t: &Rc<Term>) -> Rc<Term> {
    super::typed::call_term("length", vec![t.clone()])
}

// What a fact (a term taken as true or false) says as constraints; nothing,
// for one that says no linear thing.
fn constraints(t: &Rc<Term>, truth: bool) -> Option<Vec<Constraint>> {
    let Term::Call(op, args) = &**t else { return Some(vec![]) };
    let ge = |l: Lin| Constraint { lin: l, strict: false };
    let gt = |l: Lin| Constraint { lin: l, strict: true };
    if let ("null", [x]) = (&**op, args.as_slice()) {
        let n = Lin::var(length_of(x));
        return Some(if truth { vec![ge(n.scaled(Q::int(-1))?)] } else { vec![gt(n)] });
    }
    let [a, b] = args.as_slice() else { return Some(vec![]) };
    let (Some(a), Some(b)) = (linear(a), linear(b)) else { return Some(vec![]) };
    let a_b = a.plus(&b.scaled(Q::int(-1))?)?;
    let b_a = a_b.scaled(Q::int(-1))?;
    Some(match (&**op, truth) {
        ("intrinsics.gt", true) | ("intrinsics.le", false) => vec![gt(a_b)],
        ("intrinsics.gt", false) | ("intrinsics.le", true) => vec![ge(b_a)],
        ("intrinsics.lt", true) | ("intrinsics.ge", false) => vec![gt(b_a)],
        ("intrinsics.lt", false) | ("intrinsics.ge", true) => vec![ge(a_b)],
        ("intrinsics.eq", true) | ("intrinsics.ne", false) => vec![ge(a_b), ge(b_a)],
        _ => vec![],
    })
}

// What a native that makes a list says of its length, as constraints (the
// measures of Liquid Haskell): tail xs has one less than xs (it is given a
// list not empty), map f xs as many, filter p xs no more, take n xs no more
// than n or xs, drop n xs at least xs's less n, xs ++ ys the two's sum.
fn measures(t: &Rc<Term>) -> Option<Vec<Constraint>> {
    let Term::Call(op, args) = &**t else { return Some(vec![]) };
    let len = |x: &Rc<Term>| Lin::var(length_of(x));
    let me = len(t);
    let ge = |l: Lin| Constraint { lin: l, strict: false };
    let minus = |a: &Lin, b: &Lin| -> Option<Lin> { a.plus(&b.scaled(Q::int(-1))?) };
    Some(match (&**op, args.as_slice()) {
        ("tail", [xs]) => {
            let d = minus(&me, &len(xs).plus(&Lin::constant(Q::int(-1)))?)?;
            vec![ge(d.clone()), ge(d.scaled(Q::int(-1))?)]
        }
        ("map", [_, xs]) => {
            let d = minus(&me, &len(xs))?;
            vec![ge(d.clone()), ge(d.scaled(Q::int(-1))?)]
        }
        ("filter", [_, xs]) => vec![ge(minus(&len(xs), &me)?)],
        ("$sized", [n, ..]) => {
            let d = minus(&me, &linear(n)?)?;
            vec![ge(d.clone()), ge(d.scaled(Q::int(-1))?)]
        }
        ("take", [n, xs]) => vec![ge(minus(&linear(n)?, &me)?), ge(minus(&len(xs), &me)?)],
        ("drop", [n, xs]) => vec![ge(minus(&me, &minus(&len(xs), &linear(n)?)?)?), ge(minus(&len(xs), &me)?)],
        ("intrinsics.append", [xs, ys]) => {
            let d = minus(&me, &len(xs).plus(&len(ys))?)?;
            vec![ge(d.clone()), ge(d.scaled(Q::int(-1))?)]
        }
        _ => vec![],
    })
}

// What a goal's negation says: a list not empty, its length below 1; a value
// not zero, it equal to 0.
pub(super) enum Goal {
    NotEmpty(Rc<Term>),
    NotZero(Rc<Term>),
    // A condition taken as true, or as false.
    Is(Rc<Term>, bool),
}

// Whether the facts show the goal. ranges: what a whole number is between,
// None for one that may not be whole.
pub(super) fn proves(facts: &[(Rc<Term>, bool)], goal: &Goal, ranges: &dyn Fn(&Rc<Term>) -> Option<Range>) -> bool {
    // (Equal: neither more nor less.)
    if let Goal::Is(t, truth) = goal {
        if let Term::Call(op, args) = &**t {
            if matches!((&**op, truth), ("intrinsics.eq", true) | ("intrinsics.ne", false)) {
                return ["intrinsics.gt", "intrinsics.lt"].iter().all(|op| proves(facts, &Goal::Is(super::typed::call_term(op, args.clone()), false), ranges));
            }
        }
    }
    // (A value shown unequal to zero, the fact itself: d == 0 taken false.)
    if let Goal::NotZero(x) = goal {
        if let Some(lx) = linear(x) {
            for (t, truth) in facts {
                let Term::Call(op, args) = &**t else { continue };
                let unequal = matches!((&**op, truth), ("intrinsics.eq", false) | ("intrinsics.ne", true));
                if let ([a, b], true) = (args.as_slice(), unequal) {
                    let (Some(a), Some(b)) = (linear(a), linear(b)) else { continue };
                    let Some(d) = b.scaled(Q::int(-1)).and_then(|nb| a.plus(&nb)) else { continue };
                    let Some(nx) = lx.scaled(Q::int(-1)) else { continue };
                    if [d.plus(&nx), d.plus(&lx)].iter().any(|r| r.as_ref().is_some_and(|r| r.parts.is_empty() && r.constant.0 == 0)) {
                        return true;
                    }
                }
            }
        }
    }
    let negation = match goal {
        Goal::NotEmpty(x) => {
            let Some(l) = Lin::var(length_of(x)).scaled(Q::int(-1)) else { return false };
            vec![Constraint { lin: l, strict: false }]
        }
        Goal::NotZero(x) => {
            let Some(l) = linear(x) else { return false };
            let Some(m) = l.scaled(Q::int(-1)) else { return false };
            vec![Constraint { lin: l, strict: false }, Constraint { lin: m, strict: false }]
        }
        Goal::Is(t, truth) => match constraints(t, !*truth) {
            Some(c) if !c.is_empty() => c,
            _ => return false,
        },
    };
    let mut others = vec![];
    for (t, truth) in facts {
        match constraints(t, *truth) {
            Some(c) => others.push(measured(c)),
            None => return false,
        }
    }
    // (Only the facts that share a term with the goal, or with one that does,
    // bear on it.)
    let mut all = measured(negation);
    let mut at = 0;
    while at < all.len() {
        let terms: Vec<Rc<Term>> = all[at].lin.parts.iter().map(|(t, _)| t.clone()).collect();
        at += 1;
        let (shared, rest) = others.into_iter().partition(|c| c.iter().any(|c| c.lin.parts.iter().any(|(t, _)| terms.contains(t))));
        others = rest;
        all.extend(shared.into_iter().flatten());
    }
    infeasible(all, ranges)
}

// Constraints, and what the natives that make lists say of the lengths they
// name, which name more lengths, a few rounds deep.
fn measured(mut all: Vec<Constraint>) -> Vec<Constraint> {
    let mut seen: Vec<Rc<Term>> = vec![];
    let mut at = 0;
    while at < all.len() && seen.len() < 64 {
        let lengths: Vec<Rc<Term>> = all[at].lin.parts.iter().map(|(t, _)| t).filter(|t| is_length(t) && !seen.contains(t)).cloned().collect();
        at += 1;
        for t in lengths {
            if let Term::Call(_, of) = &*t {
                all.extend(of.first().and_then(measures).unwrap_or_default());
            }
            seen.push(t);
        }
    }
    all
}

// Whether constraints have no solution: a whole number is in its range (a
// length not negative), and a strict one over whole numbers alone holds by
// one at least; then each variable is eliminated, and a constraint on
// constants alone that fails shows none.
fn infeasible(mut all: Vec<Constraint>, ranges: &dyn Fn(&Rc<Term>) -> Option<Range>) -> bool {
    let mut terms: Vec<(Rc<Term>, Option<Range>)> = vec![];
    for (t, _) in all.iter().flat_map(|c| &c.lin.parts) {
        if !terms.iter().any(|(u, _)| u == t) {
            terms.push((t.clone(), ranges(t)));
        }
    }
    for (t, range) in &terms {
        let (low, high) = range.unwrap_or((None, None));
        if let Some(l) = low.and_then(|n| Lin::var(t.clone()).plus(&Lin::constant(Q::int(n.checked_neg()?)))) {
            all.push(Constraint { lin: l, strict: false });
        }
        if let Some(l) = high.and_then(|n| Lin::var(t.clone()).scaled(Q::int(-1))?.plus(&Lin::constant(Q::int(n)))) {
            all.push(Constraint { lin: l, strict: false });
        }
    }
    let whole = |t: &Term| terms.iter().any(|(u, r)| **u == *t && r.is_some());
    let mut tightened = vec![];
    for c in all {
        let integral = c.lin.parts.iter().all(|(t, q)| whole(t) && q.1 == 1) && c.lin.constant.1 == 1;
        if c.strict && integral {
            let Some(l) = c.lin.plus(&Lin::constant(Q::int(-1))) else { return false };
            tightened.push(Constraint { lin: l, strict: false });
        } else {
            tightened.push(c);
        }
    }
    let mut all = tightened;
    loop {
        if all.iter().any(|c| c.lin.parts.is_empty() && (c.lin.constant.sign() < 0 || c.strict && c.lin.constant.sign() == 0)) {
            return true;
        }
        let Some(v) = all.iter().find_map(|c| c.lin.parts.first().map(|(t, _)| t.clone())) else { return false };
        let (mut pos, mut neg, mut rest) = (vec![], vec![], vec![]);
        for c in all {
            match c.lin.coefficient(&v).sign() {
                1 => pos.push(c),
                -1 => neg.push(c),
                _ => rest.push(c),
            }
        }
        for p in &pos {
            for n in &neg {
                let (a, b) = (p.lin.coefficient(&v), n.lin.coefficient(&v).neg());
                let (Some(x), Some(y)) = (p.lin.scaled(b), n.lin.scaled(a)) else { return false };
                let Some(sum) = x.plus(&y) else { return false };
                let mut sum = sum;
                sum.parts.retain(|(t, _)| **t != *v);
                rest.push(Constraint { lin: sum, strict: p.strict || n.strict });
            }
        }
        if rest.len() > 400 {
            return false;
        }
        all = rest;
    }
}
