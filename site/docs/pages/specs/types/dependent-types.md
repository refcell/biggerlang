---
title: Dependent Types
description: Value-indexed type families (QTT-0 ghost indices), Pi-types (dependent functions), Sigma-types (dependent structs), telescope scoping, and V013 verification.
---

# Dependent Types

BiggerLang extends nominal refinements with **decidable dependent types** (R83). Types may depend on pure values via erased `ghost` index parameters, left-to-right dependent parameter telescopes (**Π-types**), and left-to-right dependent struct fields (**Σ-types**). The extension adds **zero new keywords**, remains **strictly LL(1)**, incurs **zero runtime layout bytes**, and keeps Tier-0 checking solver-free.

## Value-indexed type families (`ghost` parameters)

Any generic `type`, `struct`, `view struct`, `enum`, `impl`, `fn`, or `lemma` may declare a **ghost index parameter** `ghost id: Type` in its bracket parameter list. A ghost index has **quantity 0** (QTT-0): it exists exclusively in types, refinements, contracts, and proofs, and is completely erased before code generation.

```bl
type Fin[ghost n: usize] = usize where self < n;

pub fn get(xs: [u64], i: Fin[xs.len]) -> (r: u64 where r == xs[i]) {
    xs[i]
}

pub fn first(xs: [u64] where xs.len > 0) -> (r: u64 where r == xs[0]) {
    get(xs, 0)
}

pub fn widen[ghost n: usize](i: Fin[n]) -> Fin[n + 1]
    requires n < 1000
{
    i + 1
}
```

Index arguments in type position may be pure expressions referencing earlier bindings or fields, such as `Fin[xs.len]` or `Fin[n + 1]`. Because `Fin[xs.len]` carries `i < xs.len` in its type, `get` requires no separate `requires i < xs.len` clause, and callers prove the index is in range directly at the call site.

### Zero-byte erasure (QTT-0)

Ghost index parameters contribute **zero bytes** to struct layout and ABI, and cannot be read in executable expressions. Attempting to read an erased ghost index parameter in executable code is rejected in Tier 0 with **`T063`**:

```bl invalid
pub fn leak[ghost n: usize]() -> usize {
    n
}
```

## Π-types (dependent function signatures)

Function parameters form a left-to-right **telescope**: each parameter's type or `where` predicate may refer to any earlier parameter, as well as any enclosing type, `const`, or `ghost` parameter. Return types may name the return value with a binder `(r: T where P)` (or `(r: T where P) ! E` for fallible functions) or attach `where P` directly.

```bl
pub fn clamp(x: usize, lo: usize, hi: usize where lo <= hi) -> (r: usize where lo <= r && r <= hi) {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

pub fn safe_lookup(xs: [u64] where xs.len > 0, raw: usize) -> u64 {
    let idx: usize = clamp(raw, 0, xs.len - 1);
    xs[idx]
}
```

At a call to `clamp`, Tier-1 verification discharges `lo <= hi` (`V013`) and assumes `lo <= r && r <= hi` on the returned value, which in `safe_lookup` proves `idx < xs.len` without extra assertions.

## Σ-types (dependent structs and indexed views)

Struct and `view struct` fields also form a left-to-right telescope. A later field may carry a `where` predicate over earlier fields, or instantiate a value-indexed type family using an earlier field's value. Indexed views carry a `ghost` index tied to an invariant while keeping identical runtime representation to their underlying slice or buffer.

```bl
type Fin[ghost n: usize] = usize where self < n;

pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub struct BoundedIdx {
    pub len: usize,
    pub idx: Fin[len],
}

pub view struct SliceOf[T, ghost n: usize] {
    pub data: [T],
    invariant self.data.len == n;
}

pub fn range_span(r: Range) -> usize {
    r.hi - r.lo
}

pub fn read_bounded(xs: [u64], b: BoundedIdx where b.len == xs.len) -> u64 {
    xs[b.idx]
}

pub fn wrap_slice(xs: [u64]) -> SliceOf[u64, xs.len] from xs {
    SliceOf[u64, xs.len] { data: xs }
}
```

Here `SliceOf[u64, xs.len]` has the exact same layout and size as `[u64]` because `ghost n: usize` is QTT-0 erased.

## Static rules and diagnostics

Dependent types preserve the two-tier verification boundary: structural scoping, erasure, float-freedom, and definedness are checked in **Tier 0** (solver-free, during `bl check` and `bl build`), while value predicates are discharged in **Tier 1** (`bl verify`).

| Code | Phase | Rule |
|---|---|---|
| **T060** | Tier 0 | Every dependent `where` predicate must be pure, executable, and defined on all base values (e.g., partial division must be guarded). |
| **T061** | Tier 0 | Telescope scoping: a parameter, field, or index argument may reference only strictly earlier parameters/fields or enclosing generic parameters. Forward references are rejected. |
| **T063** | Tier 0 | QTT-0 erasure: an erased `ghost` index parameter cannot be read in executable code. |
| **T090** | Tier 0 | Floats (`f32`, `f64`) are forbidden in `ghost` index parameters, value-index arguments, and dependent `where` predicates. |
| **V013** | Tier 1 | Dependent type obligation failed or unproved (at a call site, `let` annotation, struct literal, or return path). |

A forward reference in a parameter or field telescope is rejected immediately in Tier 0 with **`T061`**:

```bl invalid
pub struct BadOrder {
    pub a: usize where a < b,
    pub b: usize,
}
```

Constructing a Σ-type or calling a Π-typed function with arguments that violate its dependent predicate is rejected in Tier 1 with **`V013`**:

```bl invalid
pub struct Range {
    pub lo: usize,
    pub hi: usize where lo <= hi,
}

pub fn bad_range() -> Range {
    Range { lo: 10, hi: 3 }
}
```

**Normative reference:** Constitution, Part 1 §§3.2–3.3, 4.4; Part 2 §9d; Adjudication R83.
