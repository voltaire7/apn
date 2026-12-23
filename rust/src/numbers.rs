// The numeric tower: exact integers and rationals,
// floats, and complex numbers of them. Exact values are never rounded.
use crate::bigint::BigInt;
use crate::error::{runtime, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Numeric {
    Int(BigInt),
    // In lowest terms, the denominator positive and not 1.
    Rat(BigInt, BigInt),
    Float(f64),
    // Parts are real (never Complex).
    Complex(Box<Numeric>, Box<Numeric>),
}
use Numeric::*;

fn fail<T>(message: &str) -> Result<T> {
    Err(runtime(message))
}
fn int(n: i64) -> Numeric {
    Int(BigInt::from_i64(n))
}
pub fn integer(v: BigInt) -> Numeric {
    Int(v)
}

pub fn rational(n: BigInt, d: BigInt) -> Result<Numeric> {
    if d.is_zero() {
        return fail("division by zero");
    }
    let (n, d) = if d.is_negative() { (n.neg(), d.neg()) } else { (n, d) };
    let g = n.gcd(&d);
    let (n, d) = (n.divrem_trunc(&g).unwrap().0, d.divrem_trunc(&g).unwrap().0);
    Ok(if d == BigInt::from_i64(1) { Int(n) } else { Rat(n, d) })
}

pub fn exact(v: &Numeric) -> bool {
    match v {
        Complex(a, b) => exact(a) && exact(b),
        Float(_) => false,
        _ => true,
    }
}
pub fn is_zero(v: &Numeric) -> bool {
    match v {
        Complex(a, b) => is_zero(a) && is_zero(b),
        Rat(n, _) => n.is_zero(),
        Int(n) => n.is_zero(),
        Float(f) => *f == 0.0,
    }
}
pub fn to_real(v: &Numeric) -> Result<Numeric> {
    match v {
        Complex(re, im) => {
            if is_zero(im) {
                Ok((**re).clone())
            } else {
                fail("expected a real number")
            }
        }
        _ => Ok(v.clone()),
    }
}

// The nearest double to an exact real, ties to even.
pub fn as_float(v: &Numeric) -> f64 {
    match v {
        Int(n) => n.to_f64(),
        Float(f) => *f,
        Rat(n, d) => {
            let negative = n.is_negative();
            let n = n.abs();
            if n.is_zero() {
                return if negative { -0.0 } else { 0.0 };
            }
            let mut exponent = n.bit_length() as i64 - d.bit_length() as i64;
            let below = if exponent >= 0 { n < d.shl(exponent as usize) } else { n.shl((-exponent) as usize) < *d };
            if below {
                exponent -= 1;
            }
            let shift = (exponent - 52).max(-1074);
            let num = if shift < 0 { n.shl((-shift) as usize) } else { n.clone() };
            let den = if shift > 0 { d.shl(shift as usize) } else { d.clone() };
            let (mut q, rem) = num.divrem_trunc(&den).unwrap();
            let twice = rem.shl(1);
            if twice > den || (twice == den && q.is_odd()) {
                q = q.add(&BigInt::from_i64(1));
            }
            // (Scaled in two steps: 2^-1074 alone is below what powi reaches.)
            let half = shift as i32 / 2;
            let f = q.to_f64() * 2f64.powi(half) * 2f64.powi(shift as i32 - half);
            if negative { -f } else { f }
        }
        Complex(re, _) => as_float(re),
    }
}

pub fn to_exact(v: &Numeric) -> Result<Numeric> {
    match v {
        Complex(a, b) => complex(to_exact(a)?, to_exact(b)?),
        Float(f) => {
            if !f.is_finite() {
                return fail("cannot make infinity or NaN exact");
            }
            if *f == 0.0 {
                return Ok(int(0));
            }
            let bits = f.to_bits();
            let exp = ((bits >> 52) & 2047) as i64;
            let mut mantissa = BigInt::from_u64(bits & ((1 << 52) - 1));
            if exp != 0 {
                mantissa = mantissa.add(&BigInt::from_i64(1).shl(52));
            }
            if bits >> 63 == 1 {
                mantissa = mantissa.neg();
            }
            let power = exp.max(1) - 1023 - 52;
            if power >= 0 {
                Ok(Int(mantissa.shl(power as usize)))
            } else {
                rational(mantissa, BigInt::from_i64(1).shl((-power) as usize))
            }
        }
        _ => Ok(v.clone()),
    }
}
pub fn to_inexact(v: &Numeric) -> Numeric {
    match v {
        Complex(a, b) => Complex(Box::new(Float(as_float(a))), Box::new(Float(as_float(b)))),
        _ => Float(as_float(v)),
    }
}
pub fn complex(re: Numeric, im: Numeric) -> Result<Numeric> {
    if exact(&re) && exact(&im) {
        return Ok(if is_zero(&im) { re } else { Complex(Box::new(re), Box::new(im)) });
    }
    Ok(Complex(Box::new(Float(as_float(&re))), Box::new(Float(as_float(&im)))))
}
pub fn parts(v: &Numeric) -> (Numeric, Numeric) {
    match v {
        Complex(a, b) => ((**a).clone(), (**b).clone()),
        _ => (v.clone(), if exact(v) { int(0) } else { Float(0.0) }),
    }
}
fn fraction(v: &Numeric) -> Result<(BigInt, BigInt)> {
    match to_exact(v)? {
        Int(n) => Ok((n, BigInt::from_i64(1))),
        Rat(n, d) => Ok((n, d)),
        _ => fail("expected finite rational"),
    }
}
pub fn negate(v: &Numeric) -> Numeric {
    match v {
        Complex(a, b) => complex(negate(a), negate(b)).unwrap(),
        Rat(n, d) => Rat(n.neg(), d.clone()),
        Int(n) => Int(n.neg()),
        Float(f) => Float(-f),
    }
}

// n/d times m/e, each in lowest terms with a positive denominator.
fn times(n: &BigInt, d: &BigInt, m: &BigInt, e: &BigInt) -> Numeric {
    if n.is_zero() || m.is_zero() {
        return int(0);
    }
    let (g, h) = (n.gcd(e), m.gcd(d));
    let den = d.divrem_trunc(&h).unwrap().0.mul(&e.divrem_trunc(&g).unwrap().0);
    let num = n.divrem_trunc(&g).unwrap().0.mul(&m.divrem_trunc(&h).unwrap().0);
    if den == BigInt::from_i64(1) { Int(num) } else { Rat(num, den) }
}

pub fn arithmetic(op: &str, a: &Numeric, b: &Numeric) -> Result<Numeric> {
    if matches!(a, Complex(..)) || matches!(b, Complex(..)) {
        let ((x, y), (u, v)) = (parts(a), parts(b));
        let calc = |op: &str, a: &Numeric, b: &Numeric| arithmetic(op, a, b);
        return match op {
            "+" | "-" => complex(calc(op, &x, &u)?, calc(op, &y, &v)?),
            "*" => complex(calc("-", &calc("*", &x, &u)?, &calc("*", &y, &v)?)?, calc("+", &calc("*", &x, &v)?, &calc("*", &y, &u)?)?),
            "/" => {
                if !exact(a) || !exact(b) {
                    let (ar, ai, br, bi) = (as_float(&x), as_float(&y), as_float(&u), as_float(&v));
                    let scale = br.abs().max(bi.abs());
                    if scale > 0.0 && scale.is_finite() {
                        let (c, d) = (br / scale, bi / scale);
                        let norm = c * c + d * d;
                        return complex(Float(((ar / scale) * c + (ai / scale) * d) / norm), Float(((ai / scale) * c - (ar / scale) * d) / norm));
                    }
                }
                let d = calc("+", &calc("*", &u, &u)?, &calc("*", &v, &v)?)?;
                complex(
                    calc("/", &calc("+", &calc("*", &x, &u)?, &calc("*", &y, &v)?)?, &d)?,
                    calc("/", &calc("-", &calc("*", &y, &u)?, &calc("*", &x, &v)?)?, &d)?,
                )
            }
            _ => fail("remainder requires real integers"),
        };
    }
    if op == "%" {
        return integer_division("remainder", a, b);
    }
    if matches!(a, Float(_)) || matches!(b, Float(_)) {
        let (x, y) = (as_float(a), as_float(b));
        return Ok(Float(match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            _ => x / y,
        }));
    }
    if let (Int(x), Int(y)) = (a, b) {
        match op {
            "+" => return Ok(Int(x.add(y))),
            "-" => return Ok(Int(x.sub(y))),
            "*" => return Ok(Int(x.mul(y))),
            _ => {}
        }
    }
    let ((n, d), (m, e)) = (fraction(a)?, fraction(b)?);
    match op {
        "+" => rational(n.mul(&e).add(&m.mul(&d)), d.mul(&e)),
        "-" => rational(n.mul(&e).sub(&m.mul(&d)), d.mul(&e)),
        "*" => Ok(times(&n, &d, &m, &e)),
        _ => {
            if m.is_zero() {
                return fail("division by zero");
            }
            Ok(if m.is_negative() { times(&n, &d, &e.neg(), &m.neg()) } else { times(&n, &d, &e, &m) })
        }
    }
}

// -1, 0, 1, or None where NaN takes part.
pub fn compare(a: &Numeric, b: &Numeric) -> Result<Option<std::cmp::Ordering>> {
    use std::cmp::Ordering;
    let (x, y) = (to_real(a)?, to_real(b)?);
    let max_safe = BigInt::from_i64(9007199254740991);
    let plain = |v: &Numeric| match v {
        Float(f) => Some(*f),
        Int(n) if n.abs() <= max_safe => Some(n.to_f64()),
        _ => None,
    };
    let floats = |l: f64, r: f64| if l.is_nan() || r.is_nan() { None } else { l.partial_cmp(&r) };
    if matches!(x, Float(_)) || matches!(y, Float(_)) {
        if let (Some(l), Some(r)) = (plain(&x), plain(&y)) {
            return Ok(floats(l, r));
        }
    } else if let (Int(l), Int(r)) = (&x, &y) {
        return Ok(Some(l.cmp(r)));
    }
    if matches!(x, Float(f) if !f.is_finite()) || matches!(y, Float(f) if !f.is_finite()) {
        return Ok(floats(as_float(&x), as_float(&y)));
    }
    let ((n, d), (m, e)) = (fraction(&x)?, fraction(&y)?);
    Ok(Some(n.mul(&e).cmp(&m.mul(&d)).then(Ordering::Equal)))
}
pub fn equal(a: &Numeric, b: &Numeric) -> bool {
    let ((x, y), (u, v)) = (parts(a), parts(b));
    let same = |p: &Numeric, q: &Numeric| matches!(compare(p, q), Ok(Some(std::cmp::Ordering::Equal)));
    same(&x, &u) && same(&y, &v)
}
// A number every number equal to this one has too; none for a fraction too
// large to divide exactly, and for a Complex.
pub fn hash(n: &Numeric) -> Option<u64> {
    let whole = |n: &BigInt| n.to_i64().filter(|i| i.unsigned_abs() < 1 << 53).map(|i| i as f64);
    let f = match n {
        Complex(re, im) if is_zero(im) => return hash(re),
        Complex(..) => return None,
        Int(i) => i.to_f64(),
        Rat(p, q) => whole(p)? / whole(q)?,
        Float(f) => *f,
    };
    Some((f + 0.0).to_bits())
}
pub fn is_integer(v: &Numeric) -> bool {
    match v {
        Complex(re, im) => is_zero(im) && is_integer(re),
        Int(_) => true,
        Float(f) => f.is_finite() && f.fract() == 0.0,
        Rat(..) => false,
    }
}
pub fn integer_division(name: &str, a: &Numeric, b: &Numeric) -> Result<Numeric> {
    if !is_integer(a) || !is_integer(b) {
        return fail(&format!("{} expects integers", name));
    }
    let (n, _) = fraction(&to_real(a)?)?;
    let (d, _) = fraction(&to_real(b)?)?;
    if d.is_zero() {
        return fail(if name == "quotient" { "division by zero" } else { "remainder by zero" });
    }
    let (q, r) = n.divrem_trunc(&d).unwrap();
    let mut result = if name == "quotient" { q } else { r };
    if name == "modulo" && !result.is_zero() && result.is_negative() != d.is_negative() {
        result = result.add(&d);
    }
    Ok(if exact(a) && exact(b) { Int(result) } else { Float(result.to_f64()) })
}
pub fn rounding(name: &str, value: &Numeric) -> Result<Numeric> {
    let v = to_real(value)?;
    if matches!(v, Float(f) if !f.is_finite()) {
        return Ok(v);
    }
    let (n, d) = fraction(&v)?;
    let (mut q, mut rem) = n.divrem_trunc(&d).unwrap();
    let one = BigInt::from_i64(1);
    if name == "floor" && rem.is_negative() {
        q = q.sub(&one);
    }
    if name == "ceiling" && rem.signum() > 0 {
        q = q.add(&one);
    }
    if name == "round" {
        rem = rem.abs();
        let twice = rem.shl(1);
        if twice > d || (twice == d && q.is_odd()) {
            q = if n.is_negative() { q.sub(&one) } else { q.add(&one) };
        }
    }
    Ok(if exact(&v) {
        Int(q)
    } else if q.is_zero() && as_float(&v) < 0.0 {
        Float(-0.0)
    } else {
        Float(q.to_f64())
    })
}
fn integer_sqrt(n: &BigInt) -> BigInt {
    if *n < BigInt::from_i64(2) {
        return n.clone();
    }
    let mut x = BigInt::from_i64(1).shl(n.bit_length().div_ceil(2));
    loop {
        let y = x.add(&n.divrem_trunc(&x).unwrap().0).shr(1);
        if y >= x {
            return x;
        }
        x = y;
    }
}
pub fn sqrt(v: &Numeric) -> Result<Numeric> {
    if let Complex(..) = v {
        let (x, y) = parts(v);
        if is_zero(&y) {
            let result = sqrt(&x)?;
            return Ok(if exact(v) { result } else { to_inexact(&result) });
        }
        if !exact(v) {
            let (a, b) = (as_float(&x), as_float(&y));
            let scale = a.abs().max(b.abs());
            if scale.is_finite() && scale > 0.0 {
                let radius = (a / scale).hypot(b / scale);
                let t = scale.sqrt() * ((radius + (a / scale).abs()) / 2.0).sqrt();
                return if a >= 0.0 {
                    complex(Float(t), Float(b / (2.0 * t)))
                } else {
                    complex(Float(b.abs() / (2.0 * t)), Float(if b < 0.0 { -t } else { t }))
                };
            }
        }
        let magnitude = sqrt(&arithmetic("+", &arithmetic("*", &x, &x)?, &arithmetic("*", &y, &y)?)?)?;
        let re = sqrt(&arithmetic("/", &arithmetic("+", &magnitude, &x)?, &int(2))?)?;
        let im = arithmetic("/", &y, &arithmetic("*", &int(2), &re)?)?;
        return complex(re, im);
    }
    if compare(v, &int(0))? == Some(std::cmp::Ordering::Less) {
        return complex(if exact(v) { int(0) } else { Float(0.0) }, sqrt(&negate(v))?);
    }
    if exact(v) {
        let (n, d) = fraction(v)?;
        let (a, b) = (integer_sqrt(&n), integer_sqrt(&d));
        if a.mul(&a) == n && b.mul(&b) == d {
            return rational(a, b);
        }
        let half = (n.bit_length() as i64 - d.bit_length() as i64).div_euclid(2);
        let scaled = if half >= 0 { rational(n, d.shl((2 * half) as usize))? } else { rational(n.shl((-2 * half) as usize), d)? };
        return Ok(Float(as_float(&scaled).sqrt() * 2f64.powi(half as i32)));
    }
    Ok(Float(as_float(v).sqrt()))
}

// A double as JavaScript's String(number) writes it.
pub fn js_number(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "-Infinity".into() } else { "Infinity".into() };
    }
    if f == 0.0 {
        return "0".into();
    }
    // Shortest round-trip digits and exponent: d.ddde±x.
    let sci = format!("{:e}", f.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp + 1;
    let body = if k <= n && n <= 21 {
        format!("{}{}", digits, "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{}", "0".repeat((-n) as usize), digits)
    } else {
        let e = n - 1;
        let sign = if e < 0 { "-" } else { "+" };
        if k == 1 {
            format!("{}e{}{}", digits, sign, e.abs())
        } else {
            format!("{}.{}e{}{}", &digits[..1], &digits[1..], sign, e.abs())
        }
    };
    if f < 0.0 { format!("-{}", body) } else { body }
}

// A number's text: 1/2, 1+2i, 1.0, +inf.0 (float32: its shortest digits).
pub fn number_text(v: &Numeric, float32: bool) -> String {
    match v {
        Rat(n, d) => format!("{}/{}", n, d),
        Complex(re, im) => {
            let i = number_text(im, float32);
            format!("{}{}{}i", number_text(re, float32), if i.starts_with('-') || i.starts_with('+') { "" } else { "+" }, i)
        }
        Int(n) => n.to_string(),
        Float(f) => {
            if f.is_nan() {
                return "+nan.0".into();
            }
            if f.is_infinite() {
                return if *f < 0.0 { "-inf.0".into() } else { "+inf.0".into() };
            }
            if *f == 0.0 && f.is_sign_negative() {
                return "-0.0".into();
            }
            let mut text = js_number(*f);
            if float32 {
                for precision in 1..=9 {
                    let candidate: f64 = format!("{:.*e}", precision - 1, f).parse().unwrap();
                    if (candidate as f32) as f64 == *f {
                        text = js_number(candidate);
                        break;
                    }
                }
            }
            if text.contains('.') || text.contains('e') { text } else { text + ".0" }
        }
    }
}

pub fn make_polar(radius: &Numeric, angle: &Numeric) -> Result<Numeric> {
    let (real, other) = (to_real(radius)?, to_real(angle)?);
    if exact(&other) && is_zero(&other) {
        return Ok(real);
    }
    complex(Float(as_float(&real) * as_float(&other).cos()), Float(as_float(&real) * as_float(&other).sin()))
}

// A number written as text (never evaluated as APN source): an integer
// (radix too), a ratio, a decimal, +inf.0 and +nan.0, r@a, a+bi.
pub fn parse_number_text(text: &str) -> Option<Numeric> {
    let s = text.trim();
    match s.to_ascii_lowercase().as_str() {
        "+inf.0" => return Some(Float(f64::INFINITY)),
        "-inf.0" => return Some(Float(f64::NEG_INFINITY)),
        "+nan.0" | "-nan.0" => return Some(Float(f64::NAN)),
        _ => {}
    }
    let (sign, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let radix = |b: &str| -> Option<BigInt> {
        let (r, digits) = if let Some(d) = b.strip_prefix("0x").or(b.strip_prefix("0X")) { (16, d) }
            else if let Some(d) = b.strip_prefix("0b").or(b.strip_prefix("0B")) { (2, d) }
            else if let Some(d) = b.strip_prefix("0o").or(b.strip_prefix("0O")) { (8, d) }
            else { (10, b) };
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(r)) {
            return None;
        }
        BigInt::parse_radix(digits, r)
    };
    if let Some(n) = radix(body) {
        return Some(Int(if sign { n.neg() } else { n }));
    }
    if let Some((n, d)) = s.split_once('/') {
        let int = |t: &str| { let t = t.strip_prefix('+').unwrap_or(t); let (neg, t) = match t.strip_prefix('-') { Some(x) => (true, x), None => (false, t) }; if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) { None } else { BigInt::parse_radix(t, 10).map(|v| if neg { v.neg() } else { v }) } };
        // (Else, 1/2+3i, a complex number's parts.)
        if let (Some(n), Some(d)) = (int(n), int(d)) {
            return rational(n, d).ok();
        }
    }
    let decimal = |t: &str| -> bool {
        let t = t.strip_prefix(['+', '-']).unwrap_or(t);
        let (mantissa, exp) = match t.find(['e', 'E']) { Some(i) => (&t[..i], Some(&t[i + 1..])), None => (t, None) };
        let digits = mantissa.replacen('.', "", 1);
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) && mantissa.matches('.').count() <= 1
            && exp.is_none_or(|e| { let e = e.strip_prefix(['+', '-']).unwrap_or(e); !e.is_empty() && e.chars().all(|c| c.is_ascii_digit()) })
    };
    if decimal(s) {
        let t = if s.starts_with('.') || s.starts_with("-.") || s.starts_with("+.") { s.replacen('.', "0.", 1) } else { s.to_string() };
        let t = t.replace(".e", ".0e").replace(".E", ".0E");
        let t = if t.ends_with('.') { t + "0" } else { t };
        return t.parse::<f64>().ok().map(Float);
    }
    if let Some((r, a)) = s.split_once('@') {
        let (r, a) = (parse_number_text(r)?, parse_number_text(a)?);
        if matches!(r, Complex(..)) || matches!(a, Complex(..)) {
            return None;
        }
        return make_polar(&r, &a).ok();
    }
    if let Some(b) = s.strip_suffix('i') {
        let chars: Vec<char> = b.chars().collect();
        for i in 1..chars.len() {
            if !"+-".contains(chars[i]) || "eE/".contains(chars[i - 1]) {
                continue;
            }
            let (re, im): (String, String) = (chars[..i].iter().collect(), chars[i..].iter().collect());
            if let (Some(re), Some(im)) = (parse_number_text(&re), parse_number_text(&im)) {
                if !matches!(re, Complex(..)) && !matches!(im, Complex(..)) {
                    return complex(re, im).ok();
                }
            }
        }
    }
    None
}

// ---- the numeric types

pub const NUMERIC_CLASSES: [&str; 5] = ["Number", "Real", "Integer", "Exact", "Inexact"];
pub fn numeric_type_name(name: &str) -> bool {
    let sized = |p: &str| name.strip_prefix(p).is_some_and(|b| ["", "8", "16", "32", "64", "128"].contains(&b));
    sized("Int") || sized("UInt") || ["Char", "Float", "Float32", "Float64", "Fraction", "Complex", "ComplexExact"].contains(&name) || NUMERIC_CLASSES.contains(&name)
}
fn canonical(name: &str) -> &str {
    if name == "Float64" { "Float" } else { name }
}
// The type a number has: the one it was made as, else its kind's.
pub fn numeric_type<'a>(value: &Numeric, name: Option<&'a str>) -> &'a str {
    name.unwrap_or(match value {
        Int(_) => "Int",
        Float(_) => "Float",
        Rat(..) => "Fraction",
        Complex(..) => "Complex",
    })
}
pub fn matches_type(name: &str, value: &Numeric, given: Option<&str>) -> bool {
    match name {
        "Number" => true,
        "Real" => match value {
            Complex(_, im) => is_zero(im),
            _ => true,
        },
        "Integer" => is_integer(value),
        "Exact" => exact(value),
        "Inexact" => !exact(value),
        _ => canonical(name) == canonical(numeric_type(value, given)),
    }
}
fn sized_integer(name: Option<&str>) -> Option<&str> {
    let n = name?;
    let sized = |p: &str| n.strip_prefix(p).is_some_and(|b| ["", "8", "16", "32", "64", "128"].contains(&b));
    (n != "Int" && (sized("Int") || sized("UInt") || n == "Char")).then_some(n)
}
fn fixed_width(name: Option<&str>) -> Option<&str> {
    sized_integer(name).or(name.filter(|n| *n == "Float32" || *n == "Float64"))
}

// A number as a numeric type: a sized integer in its range (exact, unless
// explicit, which truncates), a float rounded to its precision (without loss
// unless explicit), a class it must belong to.
pub fn cast_numeric(name: &str, value: &Numeric, explicit: bool) -> Result<Numeric> {
    let canon = canonical(name);
    if NUMERIC_CLASSES.contains(&canon) {
        if !matches_type(canon, value, None) {
            return fail(&format!("value does not belong to {}", canon));
        }
        return Ok(value.clone());
    }
    let int = if canon == "Char" { Some(("UInt", "")) } else {
        canon.strip_prefix("UInt").map(|b| ("UInt", b)).or(canon.strip_prefix("Int").map(|b| ("Int", b)))
            .filter(|(_, b)| ["", "8", "16", "32", "64", "128"].contains(b))
    };
    if let Some((kind, bits)) = int {
        let real = to_real(value)?;
        if !is_integer(&real) && !explicit {
            return Err(crate::error::misvalued(format!("lossy conversion to {}; round explicitly before applying the type", canon)));
        }
        let converted = to_exact(&if explicit { rounding("truncate", &real)? } else { real })?;
        let Int(n) = converted else { return fail(&format!("{} requires a finite integer", canon)) };
        let unsigned = kind == "UInt";
        if unsigned && n.is_negative() {
            return Err(crate::error::misvalued(format!("{} cannot represent a negative integer", canon)));
        }
        if !bits.is_empty() {
            let b: usize = bits.parse().unwrap();
            let one = BigInt::from_i64(1);
            let (min, max) = if unsigned { (BigInt::zero(), one.shl(b).sub(&one)) } else { (one.shl(b - 1).neg(), one.shl(b - 1).sub(&one)) };
            if n < min || n > max {
                return Err(crate::error::misvalued(format!("value out of range for {}", canon)));
            }
        }
        if canon == "Char" && (n > BigInt::from_i64(1114111) || (n >= BigInt::from_i64(55296) && n <= BigInt::from_i64(57343))) {
            return fail(&format!("{} is no Char: a Char is a Unicode scalar value", n));
        }
        return Ok(Int(n));
    }
    match canon {
        "Float" | "Float32" => {
            let real = to_real(value)?;
            let v = as_float(&real);
            let result = Float(if canon == "Float32" { (v as f32) as f64 } else { v });
            let lossless = (canon == "Float" && matches!(real, Float(_))) || equal(&real, &result) || (v.is_nan());
            if !explicit && !lossless {
                return Err(crate::error::misvalued(format!("lossy conversion to {}; round explicitly before applying the type", canon)));
            }
            Ok(result)
        }
        "Fraction" => to_exact(&to_real(value)?),
        "Complex" => Ok(value.clone()),
        "ComplexExact" => to_exact(value),
        _ => fail(&format!("unknown numeric type {}", canon)),
    }
}

// Whether every value of numeric type a is one of b: Int within Integer,
// Real and Exact; Integer within Real.
pub fn numeric_within(a: &str, b: &str) -> bool {
    let (a, b) = (canonical(a), canonical(b));
    if a == b || b == "Number" {
        return true;
    }
    let holds = |holder: &str, name: &str| -> Option<bool> {
        let int = (name.starts_with("Int") || name.starts_with("UInt")) && name.trim_start_matches('U').trim_start_matches("Int").chars().all(|c| c.is_ascii_digit());
        Some(match holder {
            "Number" => true,
            "Real" => name != "Complex" && name != "ComplexExact",
            "Integer" => int || name == "Char",
            "Exact" => !(name.starts_with("Float") || name == "Complex"),
            "Inexact" => name.starts_with("Float") || name == "Complex",
            _ => return None,
        })
    };
    if NUMERIC_CLASSES.contains(&a) {
        let concrete = ["Int", "UInt", "Int8", "UInt8", "Int16", "UInt16", "Int32", "UInt32", "Int64", "UInt64", "Int128", "UInt128", "Char", "Float", "Float32", "Fraction", "Complex", "ComplexExact"];
        return concrete.iter().filter(|n| holds(a, n) == Some(true)).all(|n| numeric_within(n, b));
    }
    holds(b, a) == Some(true)
}

fn implicit_operands(a: &Numeric, b: &Numeric) -> Result<(Numeric, Numeric)> {
    if exact(a) == exact(b) {
        return Ok((a.clone(), b.clone()));
    }
    let convert = |v: &Numeric| -> Result<Numeric> {
        let r = to_inexact(v);
        if !equal(v, &r) {
            return fail("lossy implicit numeric conversion; use inexact explicitly");
        }
        Ok(r)
    };
    Ok(if exact(a) { (convert(a)?, b.clone()) } else { (a.clone(), convert(b)?) })
}

// Whether two numeric types' values may meet in arithmetic: two fixed
// widths do not mix (Float32 and Float64, Int8 and Int16).
pub fn widths_mix(an: Option<&str>, bn: Option<&str>) -> Result<()> {
    if let (Some(l), Some(r)) = (fixed_width(an), fixed_width(bn)) {
        if l != r {
            return Err(crate::error::mistyped(format!("cannot combine {} and {}", l, r)).hint(format!("convert one explicitly, as in `(x : {})`", r)));
        }
    }
    Ok(())
}

// Arithmetic of typed numbers: a sized type with itself or a plain number
// keeps it (its result checked), two fixed widths do not mix, floats take
// the fixed precision either has.
pub fn typed_arithmetic(op: &str, a: &Numeric, an: Option<&str>, b: &Numeric, bn: Option<&str>) -> Result<(Numeric, Option<String>)> {
    widths_mix(an, bn)?;
    let calc = |x: &Numeric, y: &Numeric| -> Result<Numeric> {
        if op == "^" { crate::engine::power(x, y) } else { arithmetic(op, x, y) }
    };
    if let (Float(_), Float(_)) = (a, b) {
        fn fixed(n: Option<&str>) -> Option<&str> {
            n.filter(|n| *n == "Float32" || *n == "Float64")
        }
        let target = fixed(an).or(fixed(bn)).unwrap_or("Float");
        let r = calc(&cast_numeric(target, a, true)?, &cast_numeric(target, b, true)?)?;
        return Ok((cast_numeric(target, &r, true)?, (target != "Float" || an.is_some() || bn.is_some()).then(|| target.to_string())));
    }
    if let Some(sized) = sized_integer(an).or(sized_integer(bn)) {
        let (l, r) = implicit_operands(a, b)?;
        let result = calc(&l, &r)?;
        if !matches!(a, Int(_)) || !matches!(b, Int(_)) {
            return Ok((result, None));
        }
        return Ok(match result {
            Int(_) => (cast_numeric(sized, &result, false)?, Some(sized.to_string())),
            Rat(..) => (result, Some("Fraction".into())),
            other => (other, Some("Float".into())),
        });
    }
    let target = match (an, bn) {
        (Some(x), Some(y)) if x == y => Some(x),
        (Some(x), Some(y)) if canonical(x) == canonical(y) => Some(canonical(x)),
        (Some(_), Some(_)) => None,
        (x, y) => x.or(y),
    }.filter(|t| !NUMERIC_CLASSES.contains(t));
    let (a2, b2, target) = match target {
        Some(t) => match (cast_numeric(t, a, false), cast_numeric(t, b, false)) {
            (Ok(x), Ok(y)) => (x, y, Some(t)),
            _ => (a.clone(), b.clone(), None),
        },
        None => (a.clone(), b.clone(), None),
    };
    let (l, r) = implicit_operands(&a2, &b2)?;
    let result = calc(&l, &r)?;
    match target {
        Some(t) if (t.starts_with("Int") || t.starts_with("UInt")) && !matches!(result, Int(_)) => {
            Ok((result.clone(), Some(if matches!(result, Rat(..)) { "Fraction" } else { "Float" }.into())))
        }
        Some(t) => Ok((cast_numeric(t, &result, ["Float", "Float32", "Float64"].contains(&t))?, Some(t.to_string()))),
        None => Ok((result, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text() {
        assert_eq!(js_number(1e21), "1e+21");
        assert_eq!(js_number(123456789012345680000.0), "123456789012345680000");
        assert_eq!(js_number(1e-7), "1e-7");
        assert_eq!(js_number(0.000001), "0.000001");
        assert_eq!(js_number(1.5), "1.5");
        assert_eq!(js_number(-2.5e-10), "-2.5e-10");
        assert_eq!(number_text(&Float(2.0), false), "2.0");
        assert_eq!(number_text(&Float(0.1 + 0.2), false), "0.30000000000000004");
        assert_eq!(number_text(&rational(BigInt::from_i64(2), BigInt::from_i64(-4)).unwrap(), false), "-1/2");
        assert_eq!(as_float(&rational(BigInt::from_i64(1), BigInt::from_i64(3)).unwrap()), 1.0 / 3.0);
        assert_eq!(number_text(&sqrt(&int(-4)).unwrap(), false), "0+2i");
        assert_eq!(number_text(&arithmetic("/", &int(1), &int(3)).unwrap(), false), "1/3");
    }
}

// The numeric natives: each name with its
// arity, and what it gives, a number or a Bool. An argument that is no
// number is None.
pub const NUMBER_NATIVES: &[(&str, usize)] = &[
    ("isNumber", 1), ("isComplex", 1), ("isReal", 1), ("isRational", 1), ("isInteger", 1), ("isExact", 1), ("isInexact", 1),
    ("isZero", 1), ("isPositive", 1), ("isNegative", 1), ("isOdd", 1), ("isEven", 1), ("isFinite", 1), ("isInfinite", 1),
    ("isNaN", 1), ("exact", 1), ("inexact", 1), ("numerator", 1), ("denominator", 1), ("floor", 1), ("ceiling", 1),
    ("truncate", 1), ("round", 1), ("sqrt", 1), ("abs", 1), ("realPart", 1), ("imagPart", 1), ("magnitude", 1), ("angle", 1),
    ("conjugate", 1), ("exp", 1), ("log", 1), ("sin", 1), ("cos", 1), ("tan", 1), ("asin", 1), ("acos", 1), ("atan", 1),
    ("quotient", 2), ("remainder", 2), ("modulo", 2), ("gcd", 2), ("lcm", 2), ("min", 2), ("max", 2), ("expt", 2),
    ("makeRectangular", 2), ("makePolar", 2), ("atan2", 2), ("rationalize", 2),
];
pub enum NumOrBool {
    Num(Numeric),
    Bool(bool),
}
pub fn numeric_native(name: &str, args: &[Option<Numeric>]) -> Result<NumOrBool> {
    use NumOrBool::{Bool as B, Num as N};
    if ["isNumber", "isComplex", "isReal", "isRational", "isInteger"].contains(&name) {
        let Some(a) = &args[0] else { return Ok(B(false)) };
        if name == "isNumber" || name == "isComplex" {
            return Ok(B(true));
        }
        if name == "isInteger" {
            return Ok(B(is_integer(a)));
        }
        if let Complex(_, im) = a {
            if !is_zero(im) {
                return Ok(B(false));
            }
        }
        return Ok(B(name == "isReal" || as_float(&to_real(a)?).is_finite() || exact(a)));
    }
    let Some(numbers) = args.iter().cloned().collect::<Option<Vec<Numeric>>>() else {
        return fail(&format!("{name} expects numbers"));
    };
    let mut numbers = numbers;
    if numbers.len() == 2 && ["min", "max", "gcd", "lcm", "quotient", "remainder", "modulo", "makeRectangular"].contains(&name) {
        let (a, b) = implicit_operands(&numbers[0], &numbers[1])?;
        numbers = vec![a, b];
    }
    let x = &numbers[0];
    let y = numbers.get(1);
    Ok(match name {
        "isExact" => B(exact(x)),
        "isInexact" => B(!exact(x)),
        "isZero" => B(is_zero(x)),
        "exact" => N(to_exact(x)?),
        "inexact" => N(to_inexact(x)),
        "makeRectangular" => N(complex(to_real(x)?, to_real(y.unwrap())?)?),
        "realPart" => N(parts(x).0),
        "imagPart" => N(parts(x).1),
        "conjugate" => {
            let (a, b) = parts(x);
            N(complex(a, negate(&b))?)
        }
        "sqrt" => N(sqrt(x)?),
        "expt" => N(expt(x, y.unwrap())?),
        "magnitude" => {
            let (a, b) = parts(x);
            N(sqrt(&arithmetic("+", &arithmetic("*", &a, &a)?, &arithmetic("*", &b, &b)?)?)?)
        }
        "angle" => {
            let (a, b) = parts(x);
            N(Float(as_float(&b).atan2(as_float(&a))))
        }
        "exp" | "log" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" => N(transcendental(name, x)?),
        "isFinite" | "isInfinite" | "isNaN" => {
            let (a, b) = parts(x);
            let fs = [a, b].map(|v| if exact(&v) { 0.0 } else { as_float(&v) });
            B(match name {
                "isFinite" => fs.iter().all(|f| f.is_finite()),
                "isNaN" => fs.iter().any(|f| f.is_nan()),
                _ => fs.iter().any(|f| f.is_infinite()),
            })
        }
        "quotient" | "remainder" | "modulo" => N(integer_division(name, x, y.unwrap())?),
        _ => {
            let real = to_real(x)?;
            let zero = int(0);
            let less = |a: &Numeric, b: &Numeric| -> Result<bool> { Ok(compare(a, b)? == Some(std::cmp::Ordering::Less)) };
            match name {
                "abs" => N(match real {
                    Float(f) => Float(f.abs()),
                    _ if less(&real, &zero)? => negate(&real),
                    _ => real,
                }),
                "isPositive" => B(compare(&real, &zero)? == Some(std::cmp::Ordering::Greater)),
                "isNegative" => B(less(&real, &zero)?),
                "isOdd" | "isEven" => {
                    if !is_integer(&real) {
                        return fail(&format!("{name} expects an integer"));
                    }
                    B(!fraction(&real)?.0.is_odd() == (name == "isEven"))
                }
                "floor" | "ceiling" | "truncate" | "round" => N(rounding(name, &real)?),
                "numerator" | "denominator" => {
                    let (n, d) = fraction(&real)?;
                    let part = if name == "numerator" { n } else { d };
                    N(if exact(&real) { Int(part) } else { Float(part.to_f64()) })
                }
                _ => {
                    let y = y.unwrap();
                    let other = to_real(y)?;
                    let both_exact = exact(x) && exact(y);
                    match name {
                        "gcd" | "lcm" => {
                            if !is_integer(&real) || !is_integer(&other) {
                                return fail(&format!("{name} expects integers"));
                            }
                            let (n, d) = (fraction(&real)?.0, fraction(&other)?.0);
                            let g = n.gcd(&d);
                            let result = if name == "gcd" {
                                g
                            } else if g.is_zero() {
                                BigInt::zero()
                            } else {
                                n.divrem_trunc(&g).unwrap().0.mul(&d)
                            }
                            .abs();
                            N(if both_exact { Int(result) } else { Float(result.to_f64()) })
                        }
                        "min" | "max" => {
                            let Some(o) = compare(&real, &other)? else { return Ok(N(Float(f64::NAN))) };
                            let first = if name == "min" { o != std::cmp::Ordering::Greater } else { o != std::cmp::Ordering::Less };
                            let result = if first { real } else { other };
                            N(if both_exact { result } else { to_inexact(&result) })
                        }
                        "atan2" => N(Float(as_float(&real).atan2(as_float(&other)))),
                        "makePolar" => N(make_polar(&real, &other)?),
                        "rationalize" => {
                            let tolerance = if less(&other, &zero)? { negate(&other) } else { other };
                            let lo = arithmetic("-", &to_exact(&real)?, &to_exact(&tolerance)?)?;
                            let hi = arithmetic("+", &to_exact(&real)?, &to_exact(&tolerance)?)?;
                            let result = simplest(&lo, &hi)?;
                            N(if both_exact { result } else { to_inexact(&result) })
                        }
                        _ => return fail(&format!("unknown numeric function {name}")),
                    }
                }
            }
        }
    })
}
// The simplest rational within [lo, hi] (Scheme's rationalize).
fn simplest(lo: &Numeric, hi: &Numeric) -> Result<Numeric> {
    use std::cmp::Ordering::*;
    let zero = int(0);
    if compare(lo, hi)? == Some(Equal) {
        return Ok(lo.clone());
    }
    if compare(lo, &zero)? != Some(Greater) && compare(hi, &zero)? != Some(Less) {
        return Ok(zero);
    }
    if compare(hi, &zero)? == Some(Less) {
        return Ok(negate(&simplest(&negate(hi), &negate(lo))?));
    }
    let floor = rounding("floor", lo)?;
    let ceiling = rounding("ceiling", lo)?;
    if compare(&ceiling, hi)? != Some(Greater) {
        return Ok(ceiling);
    }
    let one = int(1);
    let next = simplest(&arithmetic("/", &one, &arithmetic("-", hi, &floor)?)?, &arithmetic("/", &one, &arithmetic("-", lo, &floor)?)?)?;
    arithmetic("+", &floor, &arithmetic("/", &one, &next)?)
}
fn transcendental(name: &str, z: &Numeric) -> Result<Numeric> {
    let (re, im) = parts(z);
    let (x, y) = (as_float(&re), as_float(&im));
    if is_zero(&im) {
        if exact(z) && ((is_zero(&re) && ["sin", "tan", "asin", "atan"].contains(&name)) || (equal(&re, &int(1)) && ["log", "acos"].contains(&name))) {
            return Ok(int(0));
        }
        if exact(z) && is_zero(&re) && ["exp", "cos"].contains(&name) {
            return Ok(int(1));
        }
        if name != "log" || x >= 0.0 {
            let result = match name {
                "exp" => x.exp(),
                "log" => x.ln(),
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                _ => x.atan(),
            };
            if !result.is_nan() || x.is_nan() {
                return Ok(Float(result));
            }
        }
    }
    let f = |v: f64| Float(v);
    match name {
        "exp" => complex(f(x.exp() * y.cos()), f(x.exp() * y.sin())),
        "log" => complex(f(x.hypot(y).ln()), f(y.atan2(x))),
        "sin" => complex(f(x.sin() * y.cosh()), f(x.cos() * y.sinh())),
        "cos" => complex(f(x.cos() * y.cosh()), f(-x.sin() * y.sinh())),
        "tan" => arithmetic("/", &transcendental("sin", z)?, &transcendental("cos", z)?),
        _ => {
            let i = complex(int(0), int(1))?;
            let one = int(1);
            let iz = arithmetic("*", &i, z)?;
            match name {
                "asin" => {
                    let root = sqrt(&arithmetic("-", &one, &arithmetic("*", z, z)?)?)?;
                    arithmetic("*", &negate(&i), &transcendental("log", &arithmetic("+", &iz, &root)?)?)
                }
                "acos" => arithmetic("-", &Float(std::f64::consts::PI / 2.0), &transcendental("asin", z)?),
                _ => {
                    let a = transcendental("log", &arithmetic("-", &one, &iz)?)?;
                    let b = transcendental("log", &arithmetic("+", &one, &iz)?)?;
                    arithmetic("*", &arithmetic("/", &i, &int(2))?, &arithmetic("-", &a, &b)?)
                }
            }
        }
    }
}
// x to the power y: exact for an integer power, a square root's for a half.
pub fn expt(x: &Numeric, y: &Numeric) -> Result<Numeric> {
    match y {
        Int(n) => {
            let mut count = n.abs();
            let mut base = x.clone();
            let mut result = int(1);
            while !count.is_zero() {
                if count.is_odd() {
                    result = arithmetic("*", &result, &base)?;
                }
                count = count.shr(1);
                if !count.is_zero() {
                    base = arithmetic("*", &base, &base)?;
                }
            }
            if n.is_negative() { arithmetic("/", &int(1), &result) } else { Ok(result) }
        }
        Rat(n, d) if *d == BigInt::from_i64(2) => expt(&sqrt(x)?, &Int(n.clone())),
        _ if !matches!(x, Complex(..)) && !matches!(y, Complex(..)) && (as_float(x) >= 0.0 || is_integer(y)) => Ok(Float(as_float(x).powf(as_float(y)))),
        _ => transcendental("exp", &arithmetic("*", y, &transcendental("log", x)?)?),
    }
}
