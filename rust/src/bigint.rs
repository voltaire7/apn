// Exact integers of any size: a sign and a magnitude in base 2^32, least
// significant limb first, with no trailing zero limbs (zero has none).
use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

fn trim(mut v: Vec<u32>) -> Vec<u32> {
    while v.last() == Some(&0) {
        v.pop();
    }
    v
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for i in 0..a.len() {
        let s = a[i] as u64 + *b.get(i).unwrap_or(&0) as u64 + carry;
        out.push(s as u32);
        carry = s >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

// a - b where |a| >= |b|.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let mut d = a[i] as i64 - *b.get(i).unwrap_or(&0) as i64 - borrow;
        if d < 0 {
            d += 1 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(d as u32);
    }
    trim(out)
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u64 * y as u64 + out[i + j] as u64 + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        let mut k = i + b.len();
        while carry > 0 {
            let t = out[k] as u64 + carry;
            out[k] = t as u32;
            carry = t >> 32;
            k += 1;
        }
    }
    trim(out)
}

fn divmod_small(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    let mut out = vec![0u32; a.len()];
    let mut rem = 0u64;
    for i in (0..a.len()).rev() {
        let cur = (rem << 32) | a[i] as u64;
        out[i] = (cur / d as u64) as u32;
        rem = cur % d as u64;
    }
    (trim(out), rem as u32)
}

fn shl_mag(a: &[u32], bits: usize) -> Vec<u32> {
    if a.is_empty() {
        return vec![];
    }
    let (limbs, bits) = (bits / 32, bits % 32);
    let mut out = vec![0u32; limbs];
    if bits == 0 {
        out.extend_from_slice(a);
    } else {
        let mut carry = 0u32;
        for &x in a {
            out.push((x << bits) | carry);
            carry = x >> (32 - bits);
        }
        if carry > 0 {
            out.push(carry);
        }
    }
    out
}

fn shr_mag(a: &[u32], bits: usize) -> Vec<u32> {
    let (limbs, bits) = (bits / 32, bits % 32);
    if limbs >= a.len() {
        return vec![];
    }
    let a = &a[limbs..];
    if bits == 0 {
        return a.to_vec();
    }
    let mut out = Vec::with_capacity(a.len());
    for i in 0..a.len() {
        let hi = if i + 1 < a.len() { a[i + 1] << (32 - bits) } else { 0 };
        out.push((a[i] >> bits) | hi);
    }
    trim(out)
}

// Knuth's algorithm D: quotient and remainder of magnitudes, b nonzero.
fn divmod_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (vec![], a.to_vec());
    }
    if b.len() == 1 {
        let (q, r) = divmod_small(a, b[0]);
        return (q, trim(vec![r]));
    }
    let s = b[b.len() - 1].leading_zeros() as usize;
    let v = shl_mag(b, s);
    let mut u = shl_mag(a, s);
    if u.len() == a.len() {
        u.push(0);
    }
    let n = v.len();
    let m = u.len() - n;
    let mut q = vec![0u32; m];
    let base = 1u64 << 32;
    for j in (0..m).rev() {
        let num = ((u[j + n] as u64) << 32) | u[j + n - 1] as u64;
        let mut qhat = num / v[n - 1] as u64;
        let mut rhat = num % v[n - 1] as u64;
        while qhat >= base || qhat * v[n - 2] as u64 > ((rhat << 32) | u[j + n - 2] as u64) {
            qhat -= 1;
            rhat += v[n - 1] as u64;
            if rhat >= base {
                break;
            }
        }
        let mut borrow = 0i64;
        let mut carry = 0u64;
        for i in 0..n {
            let p = qhat * v[i] as u64 + carry;
            carry = p >> 32;
            let t = u[i + j] as i64 - (p & 0xffff_ffff) as i64 - borrow;
            u[i + j] = t as u32;
            borrow = if t < 0 { 1 } else { 0 };
        }
        let t = u[j + n] as i64 - carry as i64 - borrow;
        u[j + n] = t as u32;
        if t < 0 {
            qhat -= 1;
            let mut c = 0u64;
            for i in 0..n {
                let s = u[i + j] as u64 + v[i] as u64 + c;
                u[i + j] = s as u32;
                c = s >> 32;
            }
            u[j + n] = u[j + n].wrapping_add(c as u32);
        }
        q[j] = qhat as u32;
    }
    u.truncate(n);
    (trim(q), shr_mag(&trim(u), s))
}

impl BigInt {
    pub fn zero() -> BigInt {
        BigInt { neg: false, mag: vec![] }
    }
    fn make(neg: bool, mag: Vec<u32>) -> BigInt {
        let mag = trim(mag);
        BigInt { neg: neg && !mag.is_empty(), mag }
    }
    pub fn from_i64(n: i64) -> BigInt {
        let u = n.unsigned_abs();
        BigInt::make(n < 0, vec![u as u32, (u >> 32) as u32])
    }
    pub fn from_u64(u: u64) -> BigInt {
        BigInt::make(false, vec![u as u32, (u >> 32) as u32])
    }
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }
    pub fn is_negative(&self) -> bool {
        self.neg
    }
    pub fn signum(&self) -> i32 {
        if self.is_zero() { 0 } else if self.neg { -1 } else { 1 }
    }
    pub fn abs(&self) -> BigInt {
        BigInt { neg: false, mag: self.mag.clone() }
    }
    pub fn neg(&self) -> BigInt {
        BigInt::make(!self.neg, self.mag.clone())
    }
    pub fn to_i64(&self) -> Option<i64> {
        if self.mag.len() > 2 {
            return None;
        }
        let u = self.mag.first().copied().unwrap_or(0) as u64 | (self.mag.get(1).copied().unwrap_or(0) as u64) << 32;
        if self.neg {
            if u <= 1u64 << 63 { Some((u as i64).wrapping_neg()) } else { None }
        } else if u < 1u64 << 63 {
            Some(u as i64)
        } else {
            None
        }
    }
    pub fn is_odd(&self) -> bool {
        self.mag.first().is_some_and(|x| x & 1 == 1)
    }
    pub fn bit_length(&self) -> usize {
        match self.mag.last() {
            None => 0,
            Some(top) => self.mag.len() * 32 - top.leading_zeros() as usize,
        }
    }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            return BigInt::make(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Equal => BigInt::zero(),
            Ordering::Greater => BigInt::make(self.neg, sub_mag(&self.mag, &o.mag)),
            Ordering::Less => BigInt::make(o.neg, sub_mag(&o.mag, &self.mag)),
        }
    }
    pub fn sub(&self, o: &BigInt) -> BigInt {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &BigInt) -> BigInt {
        BigInt::make(self.neg != o.neg, mul_mag(&self.mag, &o.mag))
    }
    // Truncating division (toward zero), as JavaScript's bigint `/` and `%`.
    pub fn divrem_trunc(&self, o: &BigInt) -> Option<(BigInt, BigInt)> {
        if o.is_zero() {
            return None;
        }
        let (q, r) = divmod_mag(&self.mag, &o.mag);
        Some((BigInt::make(self.neg != o.neg, q), BigInt::make(self.neg, r)))
    }
    // Floor division: the remainder takes the divisor's sign.
    pub fn divmod_floor(&self, o: &BigInt) -> Option<(BigInt, BigInt)> {
        let (q, r) = self.divrem_trunc(o)?;
        if !r.is_zero() && r.neg != o.neg {
            Some((q.sub(&BigInt::from_i64(1)), r.add(o)))
        } else {
            Some((q, r))
        }
    }
    pub fn pow(&self, mut e: u64) -> BigInt {
        let mut base = self.clone();
        let mut acc = BigInt::from_i64(1);
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        acc
    }
    pub fn gcd(&self, o: &BigInt) -> BigInt {
        let (mut a, mut b) = (self.abs(), o.abs());
        while !b.is_zero() {
            let r = a.divrem_trunc(&b).unwrap().1;
            a = b;
            b = r;
        }
        a
    }
    pub fn shl(&self, bits: usize) -> BigInt {
        BigInt::make(self.neg, shl_mag(&self.mag, bits))
    }
    // Arithmetic shift right (floor), as JavaScript's bigint `>>`.
    pub fn shr(&self, bits: usize) -> BigInt {
        if !self.neg {
            return BigInt::make(false, shr_mag(&self.mag, bits));
        }
        let q = BigInt::make(false, shr_mag(&self.mag, bits));
        let back = q.shl(bits);
        let q = q.neg();
        if back.mag != self.mag { q.sub(&BigInt::from_i64(1)) } else { q }
    }
    // Two's complement limbs of `len` limbs (len large enough).
    fn twos(&self, len: usize) -> Vec<u32> {
        let mut v = self.mag.clone();
        v.resize(len, 0);
        if self.neg {
            for x in v.iter_mut() {
                *x = !*x;
            }
            let mut i = 0;
            loop {
                let (s, c) = v[i].overflowing_add(1);
                v[i] = s;
                if !c {
                    break;
                }
                i += 1;
            }
        }
        v
    }
    fn from_twos(mut v: Vec<u32>) -> BigInt {
        let neg = v.last().is_some_and(|x| x >> 31 == 1);
        if neg {
            for x in v.iter_mut() {
                *x = !*x;
            }
            let mut i = 0;
            loop {
                let (s, c) = v[i].overflowing_add(1);
                v[i] = s;
                if !c {
                    break;
                }
                i += 1;
            }
        }
        BigInt::make(neg, v)
    }
    pub fn bitop(&self, o: &BigInt, f: impl Fn(u32, u32) -> u32) -> BigInt {
        let len = self.mag.len().max(o.mag.len()) + 1;
        let (a, b) = (self.twos(len), o.twos(len));
        BigInt::from_twos(a.iter().zip(&b).map(|(x, y)| f(*x, *y)).collect())
    }
    pub fn not(&self) -> BigInt {
        self.neg().sub(&BigInt::from_i64(1))
    }
    pub fn parse_radix(digits: &str, radix: u32) -> Option<BigInt> {
        let (neg, digits) = match digits.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, digits),
        };
        if digits.is_empty() {
            return None;
        }
        let mut mag: Vec<u32> = vec![];
        for c in digits.chars() {
            let d = c.to_digit(radix)?;
            let mut carry = d as u64;
            for x in mag.iter_mut() {
                let t = *x as u64 * radix as u64 + carry;
                *x = t as u32;
                carry = t >> 32;
            }
            if carry > 0 {
                mag.push(carry as u32);
            }
        }
        Some(BigInt::make(neg, mag))
    }
    pub fn to_string_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".into();
        }
        // Peel off chunks of digits that fit in one limb division.
        let mut chunk = radix;
        let mut width = 1;
        while (chunk as u64) * (radix as u64) <= u32::MAX as u64 {
            chunk *= radix;
            width += 1;
        }
        let mut parts = vec![];
        let mut mag = self.mag.clone();
        while !mag.is_empty() {
            let (q, r) = divmod_small(&mag, chunk);
            parts.push(r);
            mag = q;
        }
        let digit = |n: u32| std::char::from_digit(n, radix).unwrap();
        let mut out = String::new();
        if self.neg {
            out.push('-');
        }
        for (i, part) in parts.iter().rev().enumerate() {
            let mut s = String::new();
            let mut p = *part;
            while p > 0 {
                s.insert(0, digit(p % radix));
                p /= radix;
            }
            if i > 0 {
                while s.len() < width {
                    s.insert(0, '0');
                }
            } else if s.is_empty() {
                s.push('0');
            }
            out.push_str(&s);
        }
        out
    }
    // The nearest double (ties to even), as JavaScript's Number(bigint).
    pub fn to_f64(&self) -> f64 {
        let bits = self.bit_length();
        if bits <= 64 {
            let u = self.mag.first().copied().unwrap_or(0) as u64 | (self.mag.get(1).copied().unwrap_or(0) as u64) << 32;
            let f = u as f64;
            return if self.neg { -f } else { f };
        }
        if bits > 1100 {
            return if self.neg { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        // Keep 64 significant bits plus a sticky bit; u64 -> f64 rounds to even.
        let shift = bits - 64;
        let top = shr_mag(&self.mag, shift);
        let mut u = top.first().copied().unwrap_or(0) as u64 | (top.get(1).copied().unwrap_or(0) as u64) << 32;
        let rest = shl_mag(&top, shift);
        if cmp_mag(&rest, &self.mag) != Ordering::Equal {
            u |= 1;
        }
        let f = (u as f64) * 2f64.powi(shift as i32);
        if self.neg { -f } else { f }
    }
    // The exact integer a finite, integral double is.
    pub fn from_f64(f: f64) -> Option<BigInt> {
        if !f.is_finite() || f.fract() != 0.0 {
            return None;
        }
        let bits = f.to_bits();
        let exp = ((bits >> 52) & 0x7ff) as i64;
        let mant = if exp == 0 { (bits & ((1 << 52) - 1)) << 1 } else { (bits & ((1 << 52) - 1)) | (1 << 52) };
        let e = exp - 1075;
        let m = BigInt::from_u64(mant);
        let r = if e >= 0 { m.shl(e as usize) } else { m.shr((-e) as usize) };
        Some(if f < 0.0 { r.neg() } else { r })
    }
}

impl Ord for BigInt {
    fn cmp(&self, o: &BigInt) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            (true, true) => cmp_mag(&o.mag, &self.mag),
        }
    }
}
impl PartialOrd for BigInt {
    fn partial_cmp(&self, o: &BigInt) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.to_string_radix(10))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b(s: &str) -> BigInt {
        BigInt::parse_radix(s, 10).unwrap()
    }
    #[test]
    fn arithmetic() {
        assert_eq!(b("123456789012345678901234567890").mul(&b("987654321098765432109876543210")).to_string(),
            "121932631137021795226185032733622923332237463801111263526900");
        let (q, r) = b("121932631137021795226185032733622923332237463801111263526901")
            .divrem_trunc(&b("987654321098765432109876543210")).unwrap();
        assert_eq!((q.to_string(), r.to_string()), ("123456789012345678901234567890".into(), "1".into()));
        assert_eq!(b("-7").divmod_floor(&b("2")).unwrap(), (b("-4"), b("1")));
        assert_eq!(b("-7").divrem_trunc(&b("2")).unwrap(), (b("-3"), b("-1")));
        assert_eq!(b("2").pow(100).to_string(), "1267650600228229401496703205376");
        assert_eq!(b("-5").shr(1), b("-3"));
        assert_eq!(b("-6").bitop(&b("3"), |x, y| x & y), b("2"));
        assert_eq!(b("12").gcd(&b("-18")), b("6"));
        assert_eq!(BigInt::parse_radix("ff", 16).unwrap(), b("255"));
        assert_eq!(b("-255").to_string_radix(16), "-ff");
        assert_eq!(b("9007199254740993").to_f64(), 9007199254740992.0);
        assert_eq!(BigInt::from_f64(1e20).unwrap().to_string(), "100000000000000000000");
        assert_eq!(b("-9223372036854775808").to_i64(), Some(i64::MIN));
    }
    #[test]
    fn division_matches_multiplication() {
        let mut x = b("3");
        for i in 1..60 {
            x = x.mul(&b("7")).add(&BigInt::from_i64(i));
            let d = b("4294967311").pow((i % 5 + 1) as u64);
            let (q, r) = x.divrem_trunc(&d).unwrap();
            assert_eq!(q.mul(&d).add(&r), x);
            assert!(r.abs() < d);
        }
    }
}
