use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Sub};

const BASE: u64 = 1_000_000_000;

/// Exact arbitrary-precision signed integer for overflow-free Simplex pivoting.
#[derive(Clone, Eq, PartialEq)]
pub struct BigInt {
    neg: bool,
    limbs: Vec<u32>, // little-endian base 10^9
}

impl BigInt {
    pub fn zero() -> Self {
        Self {
            neg: false,
            limbs: Vec::new(),
        }
    }

    pub fn one() -> Self {
        Self {
            neg: false,
            limbs: vec![1],
        }
    }

    pub fn from_i128(v: i128) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let neg = v < 0;
        let mut mag = v.unsigned_abs();
        let mut limbs = Vec::new();
        while mag > 0 {
            limbs.push((mag % (BASE as u128)) as u32);
            mag /= BASE as u128;
        }
        Self { neg, limbs }
    }

    pub fn to_i128(&self) -> Option<i128> {
        let mut mag: u128 = 0;
        for &l in self.limbs.iter().rev() {
            mag = mag.checked_mul(BASE as u128)?.checked_add(l as u128)?;
        }
        if self.neg {
            if mag == (i128::MAX as u128) + 1 {
                Some(i128::MIN)
            } else if mag <= i128::MAX as u128 {
                Some(-(mag as i128))
            } else {
                None
            }
        } else if mag <= i128::MAX as u128 {
            Some(mag as i128)
        } else {
            None
        }
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub fn is_neg(&self) -> bool {
        self.neg && !self.is_zero()
    }

    pub fn is_pos(&self) -> bool {
        !self.neg && !self.is_zero()
    }

    pub fn abs(&self) -> Self {
        Self {
            neg: false,
            limbs: self.limbs.clone(),
        }
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.neg = false;
        }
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
        let n = a.len().max(b.len());
        let mut res = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let sum = carry
                + a.get(i).copied().unwrap_or(0) as u64
                + b.get(i).copied().unwrap_or(0) as u64;
            res.push((sum % BASE) as u32);
            carry = sum / BASE;
        }
        if carry > 0 {
            res.push(carry as u32);
        }
        res
    }

    // Assumes |a| >= |b|.
    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut res = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let mut diff =
                a[i] as i64 - b.get(i).copied().unwrap_or(0) as i64 - borrow;
            if diff < 0 {
                diff += BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            res.push(diff as u32);
        }
        while res.last() == Some(&0) {
            res.pop();
        }
        res
    }

    fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        if a.is_empty() || b.is_empty() {
            return Vec::new();
        }
        let mut res = vec![0u64; a.len() + b.len()];
        for (i, &ai) in a.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &bj) in b.iter().enumerate() {
                let prod = (ai as u64) * (bj as u64) + res[i + j] + carry;
                res[i + j] = prod % BASE;
                carry = prod / BASE;
            }
            if carry > 0 {
                res[i + b.len()] += carry;
            }
        }
        let mut out: Vec<u32> = res.into_iter().map(|x| x as u32).collect();
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    /// Returns (quotient, remainder) of non-negative magnitudes.
    fn div_rem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
        debug_assert!(!b.is_empty());
        if Self::cmp_mag(a, b) == Ordering::Less {
            return (Vec::new(), a.to_vec());
        }
        if b.len() == 1 {
            let d = b[0] as u64;
            let mut q = vec![0u32; a.len()];
            let mut rem = 0u64;
            for i in (0..a.len()).rev() {
                let cur = rem * BASE + a[i] as u64;
                q[i] = (cur / d) as u32;
                rem = cur % d;
            }
            while q.last() == Some(&0) {
                q.pop();
            }
            let r = if rem == 0 { Vec::new() } else { vec![rem as u32] };
            return (q, r);
        }
        // Long division in base 10^9 using binary search for each quotient digit.
        let mut q = vec![0u32; a.len()];
        let mut rem: Vec<u32> = Vec::new();
        for i in (0..a.len()).rev() {
            if !rem.is_empty() || a[i] != 0 {
                rem.insert(0, a[i]);
            }
            if Self::cmp_mag(&rem, b) == Ordering::Less {
                q[i] = 0;
                continue;
            }
            let mut lo = 1u32;
            let mut hi = (BASE - 1) as u32;
            let mut best = 1u32;
            while lo <= hi {
                let mid = lo + (hi - lo) / 2;
                let prod = Self::mul_mag(b, &[mid]);
                match Self::cmp_mag(&prod, &rem) {
                    Ordering::Less => {
                        best = mid;
                        lo = mid + 1;
                    }
                    Ordering::Equal => {
                        best = mid;
                        break;
                    }
                    Ordering::Greater => {
                        if mid == 0 {
                            break;
                        }
                        hi = mid - 1;
                    }
                }
            }
            q[i] = best;
            let prod = Self::mul_mag(b, &[best]);
            rem = Self::sub_mag(&rem, &prod);
        }
        while q.last() == Some(&0) {
            q.pop();
        }
        (q, rem)
    }

    pub fn div_rem(&self, rhs: &Self) -> (Self, Self) {
        let (ql, rl) = Self::div_rem_mag(&self.limbs, &rhs.limbs);
        let mut q = Self {
            neg: self.neg ^ rhs.neg,
            limbs: ql,
        };
        let mut r = Self {
            neg: self.neg,
            limbs: rl,
        };
        q.normalize();
        r.normalize();
        (q, r)
    }

    pub fn gcd(mut a: Self, mut b: Self) -> Self {
        a.neg = false;
        b.neg = false;
        while !b.is_zero() {
            let (_, r) = a.div_rem(&b);
            a = b;
            b = r;
        }
        a
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_neg(), other.is_neg()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.limbs, &other.limbs),
            (true, true) => Self::cmp_mag(&other.limbs, &self.limbs),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Neg for &BigInt {
    type Output = BigInt;
    fn neg(self) -> BigInt {
        let mut r = self.clone();
        if !r.is_zero() {
            r.neg = !r.neg;
        }
        r
    }
}

impl Add for &BigInt {
    type Output = BigInt;
    fn add(self, rhs: &BigInt) -> BigInt {
        if self.neg == rhs.neg {
            let mut r = BigInt {
                neg: self.neg,
                limbs: BigInt::add_mag(&self.limbs, &rhs.limbs),
            };
            r.normalize();
            r
        } else {
            match BigInt::cmp_mag(&self.limbs, &rhs.limbs) {
                Ordering::Greater | Ordering::Equal => {
                    let mut r = BigInt {
                        neg: self.neg,
                        limbs: BigInt::sub_mag(&self.limbs, &rhs.limbs),
                    };
                    r.normalize();
                    r
                }
                Ordering::Less => {
                    let mut r = BigInt {
                        neg: rhs.neg,
                        limbs: BigInt::sub_mag(&rhs.limbs, &self.limbs),
                    };
                    r.normalize();
                    r
                }
            }
        }
    }
}

impl Sub for &BigInt {
    type Output = BigInt;
    fn sub(self, rhs: &BigInt) -> BigInt {
        self + &(-rhs)
    }
}

impl Mul for &BigInt {
    type Output = BigInt;
    fn mul(self, rhs: &BigInt) -> BigInt {
        let mut r = BigInt {
            neg: self.neg ^ rhs.neg,
            limbs: BigInt::mul_mag(&self.limbs, &rhs.limbs),
        };
        r.normalize();
        r
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return write!(f, "0");
        }
        if self.neg {
            write!(f, "-")?;
        }
        let mut it = self.limbs.iter().rev();
        if let Some(first) = it.next() {
            write!(f, "{first}")?;
        }
        for l in it {
            write!(f, "{l:09}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Exact reduced rational number `num / den` (`den > 0`).
#[derive(Clone, Eq, PartialEq)]
pub struct BigRat {
    pub num: BigInt,
    pub den: BigInt,
}

impl BigRat {
    pub fn zero() -> Self {
        Self {
            num: BigInt::zero(),
            den: BigInt::one(),
        }
    }

    pub fn one() -> Self {
        Self {
            num: BigInt::one(),
            den: BigInt::one(),
        }
    }

    pub fn from_i128(v: i128) -> Self {
        Self {
            num: BigInt::from_i128(v),
            den: BigInt::one(),
        }
    }

    pub fn new(mut num: BigInt, mut den: BigInt) -> Self {
        debug_assert!(!den.is_zero());
        if num.is_zero() {
            return Self::zero();
        }
        if den.is_neg() {
            num = -&num;
            den = -&den;
        }
        let g = BigInt::gcd(num.clone(), den.clone());
        if g > BigInt::one() {
            num = num.div_rem(&g).0;
            den = den.div_rem(&g).0;
        }
        Self { num, den }
    }

    pub fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    pub fn is_pos(&self) -> bool {
        self.num.is_pos()
    }

    pub fn is_neg(&self) -> bool {
        self.num.is_neg()
    }

    pub fn is_int(&self) -> bool {
        self.den == BigInt::one()
    }

    pub fn floor(&self) -> BigInt {
        let (q, r) = self.num.div_rem(&self.den);
        if r.is_neg() {
            &q - &BigInt::one()
        } else {
            q
        }
    }

    pub fn ceil(&self) -> BigInt {
        let (q, r) = self.num.div_rem(&self.den);
        if r.is_pos() {
            &q + &BigInt::one()
        } else {
            q
        }
    }
}

impl Ord for BigRat {
    fn cmp(&self, other: &Self) -> Ordering {
        (&self.num * &other.den).cmp(&(&other.num * &self.den))
    }
}

impl PartialOrd for BigRat {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Neg for &BigRat {
    type Output = BigRat;
    fn neg(self) -> BigRat {
        BigRat {
            num: -&self.num,
            den: self.den.clone(),
        }
    }
}

impl Add for &BigRat {
    type Output = BigRat;
    fn add(self, rhs: &BigRat) -> BigRat {
        BigRat::new(&(&self.num * &rhs.den) + &(&rhs.num * &self.den), &self.den * &rhs.den)
    }
}

impl Sub for &BigRat {
    type Output = BigRat;
    fn sub(self, rhs: &BigRat) -> BigRat {
        BigRat::new(&(&self.num * &rhs.den) - &(&rhs.num * &self.den), &self.den * &rhs.den)
    }
}

impl Mul for &BigRat {
    type Output = BigRat;
    fn mul(self, rhs: &BigRat) -> BigRat {
        BigRat::new(&self.num * &rhs.num, &self.den * &rhs.den)
    }
}

impl Div for &BigRat {
    type Output = BigRat;
    fn div(self, rhs: &BigRat) -> BigRat {
        BigRat::new(&self.num * &rhs.den, &self.den * &rhs.num)
    }
}

impl fmt::Debug for BigRat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_int() {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}
