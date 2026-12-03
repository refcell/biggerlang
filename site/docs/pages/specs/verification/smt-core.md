---
title: SMT Core & Arithmetic
description: The decidable verification core — exact int specs, LIA and @bits encodings, unsigned normalization, spec calls, @sum/@count axioms, bounded quantifiers, and recursive ghost proofs with @fuel.
---

# SMT Core & Arithmetic

## The decidable core

The verifier's logic is **quantifier-free linear integer arithmetic (LIA)** with arrays, uninterpreted functions and datatypes, plus the bounded forms on this page. There are **no triggers**. Each VC is one solver query under deterministic resource limits, and it ends as `proved`, `refuted` or `unproved`.

## Exact arithmetic

**Specs compute over mathematical `int`.** A machine value enters a spec together with its range facts. A `u64` `x` becomes an `int` with `0 <= x < 2^64`. Spec arithmetic never wraps and never traps.

**Executable operators keep their machine semantics.** Every overflow, shift and division VC from the type system remains, and so does every runtime trap. A spec such as

```ebnf
requires l.accounts[dst].balance + amount <= BALANCE_MAX
```

means the exact sum. At run time it is evaluated in statically widened arithmetic: here 65 bits, the width that interval analysis finds for `u64 + u64`. It cannot overflow, so the check and the proof agree.

## The default LIA encoding

| Construct | Encoding |
|---|---|
| `+`, `-`, comparison, multiplication by a constant | Exact LIA |
| Variable × variable | Uninterpreted, with **sign and monotonicity axioms only** |
| Signed `/`, `%` | **Truncating**, encoded by case splits on the operand signs |
| Signed `>>` | Floor division by `2^k` |
| Unsigned bit operations | Normalization, below; otherwise uninterpreted |

### Unsigned normalization

For **unsigned operands only** and a **constant** `k`:

| Source | Normal form | Side conditions |
|---|---|---|
| `x >> k` | `x div 2^k` | none |
| `x & (2^k-1)` | `x mod 2^k` | none |
| `(a << k) \| b` | `a*2^k + b` | `0 <= b < 2^k` and `a*2^k < 2^W` must be proved **first** |

A side condition that fails is reported as **V010**. Goals that depend on the rewrite are **suppressed**, so they do not also produce misleading V002 reports.

```bl
fn be16(hi: u8, lo: u8) -> usize
    ensures result <= 65_535
{
    (usize(hi) << 8) | usize(lo)
}
```

The packing VCs are `usize(lo) < 2^8` and `usize(hi) * 2^8 < 2^W`. Once they are proved, the result is `hi*256 + lo <= 65_535`. Changing `<< 8` to `<< 7` is **V010** on `usize(lo) < 2^7`.

### Whole-function bit-vectors: `@bits`

`@bits` encodes an entire function as bit-vectors, for widths **≤ 64**. Inside such a function, spec `int` terms use width `2W+2`. A function that needs more is **V012**.

```bl
@bits
fn rotl32(x: u32, k: u32) -> u32
    requires k > 0 && k < 32
{
    @wrap_shl(x, k) | (x >> (32 - k))
}
```

## Spec calls

A spec may call ghost functions, lemmas, and **pure executable functions**: functions that take only `in` parameters and no caps.

1. The call's argument ranges and the callee's `requires` are discharged **first**. If they are not, the call is **V009**, and it supplies **no** postcondition and **no** body.
2. Once they are discharged, the callee's certified **contract** may be used.
3. **Unfolding** the callee's body additionally requires that body's safety VCs.

## Reducers: `@sum` and `@count`

`@sum(i in lo..hi: e)` and `@count(i in lo..hi: p)` are spec-only and have type `int`. `e` and `p` may project fields, as in `l.accounts[i].balance`. Their axioms are **certified once** in the standard proof corpus:

| Axiom | Statement |
|---|---|
| **Empty** | An empty range gives `0` |
| **Split** | A range splits at any `m` in `lo..=hi` |
| **Point update** | After `a[k] = v` or `a[k].f = v`, and only once every summand except `k` is proved unchanged, the reducer changes by `new(k) - old(k)` if `lo <= k < hi` and by `0` otherwise. `@count` predicates count as 0/1 |
| **Disjoint-field frame** | Writing `a[k].g` leaves any reducer that reads only `a[_].f` unchanged, when `f != g` |
| **Repeat literal** | For a constant summand `c` over a valid repeated projection, the sum is `max(0, hi - lo) * c` |

```bl
pub ghost fn total(l: Ledger) -> int {
    @sum(i in 0..ACCOUNTS_MAX: l.accounts[i].balance)
}

fn apply(inout l: Ledger, src: usize, dst: usize, amount: u64)
    requires src < ACCOUNTS_MAX && dst < ACCOUNTS_MAX && src != dst
    requires l.accounts[src].balance >= amount
    requires l.accounts[dst].balance + amount <= BALANCE_MAX
    ensures total(l) == old(total(l))
{
    l.accounts[src].balance -= amount;
    l.accounts[dst].balance += amount;
}
```

The two point updates change `total` by `-amount` and `+amount`. In `genesis`, the repeat-literal axiom gives a sum of 0 for `[Account { id: 0, balance: 0 }; ACCOUNTS_MAX]`, and the disjoint-field frame keeps that sum while the loop writes only `.id`.

`@count` uses the same axioms:

```bl
ghost fn zeros(a: [u32], n: usize) -> int
    requires n <= a.len
{
    @count(i in 0..n: a[i] == 0)
}
```

## Bounded quantifiers

`forall(k in r: p)` and `exists(k in r: p)` are always delimited and always range over a bounded `r`. The undelimited form `forall k in r: p` is a parse error.

- **Goals** are skolemized.
- **Hypotheses** get exactly **one round** of instantiation, at the ground index terms of the VC.
- An **`exists` goal** needs a ground witness.

Because instantiation happens once, at the indices the VC actually mentions, the verifier always terminates and its verdicts are reproducible. When one round is not enough, write a `lemma`.

## Recursive ghost functions and fuel

Executable recursion is banned. A recursive `ghost fn` or `lemma` cycle is allowed, but it needs a **proved well-founded `decreases` measure**.

`@fuel(k)` limits **SMT unfolding only**. After `k` unfoldings per VC, the function becomes uninterpreted. Fuel never replaces the termination proof.

```bl
@fuel(4)
ghost fn tri(n: int) -> int
    requires n >= 0
    decreases n
{
    if n == 0 { 0 } else { n + tri(n - 1) }
}
```

At run time, a ghost function without `@fuel` that appears in a checked clause runs as a bounded loop.
