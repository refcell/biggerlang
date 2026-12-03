---
title: Type System Overview
description: The shape of the BiggerLang type system — scalars, nominal data, parameter modes, checked arithmetic, refinements and comptime.
---

# Type System Overview

BiggerLang's type system is small, nominal and checked before anything runs. Every rule here exists so that a compiler, a verifier and a coding agent can all predict the outcome of a program from its text.

## Principles

- **No hidden conversions.** The only implicit conversions are literals taking their type from context, and reading a refinement as its base type.
- **No hidden control flow.** There are no exceptions, `null` or implicit drops. Failure is a must-use `T ! E` value.
- **No lifetimes.** Ownership is expressed by parameter modes, not references.
- **Decidable specs.** Specifications compute over `int` with widened exact arithmetic, encoded in linear integer arithmetic.

## The type families

| Family | Types | Page |
|---|---|---|
| Scalars | `bool`, `u8`–`u64`, `i8`–`i64`, `usize`, `f32`, `f64`, `void` | this page |
| Text | `str`, a validated UTF-8 view with `.len: usize` | [Data types](/specs/types/data-types) |
| Aggregates | `struct`, `linear struct`, `view struct`, `enum` | [Data types](/specs/types/data-types) |
| Sequences | `[T; N]` arrays and `[T]` slices | [Data types](/specs/types/data-types) |
| Sum types | `?T` and `T ! E` | [Data types](/specs/types/data-types) |
| Capabilities | `cap` declarations | [Data types](/specs/types/data-types) |

`usize` is a distinct 64-bit type that converts losslessly to and from `u64`. There is no `isize`, `u128` or `i128`. Character literals are untyped integers, and `b"…"` has type `[u8; N]`.

## Parameter modes

A parameter is passed in one of four ways. The mode is part of the call site, so a reader sees who may change what.

```bl
fn demo(a: u32, inout b: u32, take c: u32, cap clock: Clock) {
    b += a;
}
```

- Plain parameters are read-only.
- `inout` gives temporary exclusive write access.
- `take` transfers ownership.
- `cap` passes a sealed capability.

An `inout` argument must have exactly the parameter's type. Modes are not operators: `take` appears only in `Param` and `Arg`, `inout` in those and in return types and `with` bindings, and `cap` in those plus capability declarations and `scope`.

## Checked integer arithmetic

Integer operators are exact. If the result does not fit, that is a verification condition and a runtime trap.

| Op | Semantics | Obligation |
|---|---|---|
| `+ - *` | exact | the result must fit |
| `/ %` | unsigned floor; signed truncating | `b != 0`, not `MIN / -1` |
| `<<` | checked | `k < W`, no set bit lost |
| `>>` | logical if unsigned, arithmetic if signed | `k < W` |
| unary `-` | signed integers and floats | `a != MIN` |

Both operands must have the same type; a shift count may be any unsigned type. A literal out of range is T011.

```bl
fn widen(x: u8, y: u8) -> u16 {
    u16(x) + u16(y)
}

fn wrap(x: u8) -> u8 {
    @wrap_add(x, 200)
}
```

Conversions are spelled as calls:

| Spelling | Meaning |
|---|---|
| `T(x)` | must be lossless |
| `T.exact(x)` | checked, traps if lossy |
| `T.wrap(x)` | wraps modulo 2^W |
| `T.check(x)` | returns `?T` |

There is one wrapping spelling, `@wrap_*`. Every `+%` form is rejected (L010). Saturating arithmetic uses `@sat_add`, `@sat_sub` and `@sat_mul`.

## Canonical floats

Floats are IEEE-754 round-to-nearest-even with `FTZ=0`, `DAZ=0`, strict evaluation (no FMA, no reassociation) and canonical NaNs. `T(f)` traps on NaN or out-of-range values, and `f64(x)` is allowed only when exact (otherwise `f64.round(x)`). Floats are banned in specifications, `@derive(Eq, Ord, Hash)`, map keys and libm calls.

## Refinements

`type A = T;` is a transparent alias. `type R = T where P;` is a **nominal refinement**: `R(x)` checks `P`, `R.check(x)` returns `?R`, and every write re-checks `P`.

```bl
type Port = u16 where self > 0;
type Safe = u32 where self != 0 && 100 / self > 1;
```

`P` must be pure, executable, deterministic, float-free and defined on every base value, with partial operations guarded in a form checkable without a solver. `where 1 / self > 0` is rejected (T060).

## Loops and termination

A `for` loop is bounded by its frozen iterable. A `while` loop needs `decreases m`, `bound n`, or both, and traps (a verification condition) if the guard holds when fuel is zero. Executable recursion is banned.

```bl
fn sum_to(n: u32) -> u64 {
    var acc: u64 = 0;
    var i: u32 = 0;
    while i < n
        invariant i <= n
        decreases n - i
    {
        acc += u64(i);
        i += 1;
    }
    acc
}
```

## Traits and comptime

Traits hold only `fn`, `ghost fn` and `lemma` signatures: no generic traits, associated types or default bodies. Impls are coherent, with at most one per (trait, type) in the package of one or the other. `comptime` code is typed and hermetic, with quotas `comptime_steps` (10^7) and `comptime_mem` (64 MiB); exceeding either is C001.

```bl
comptime fn double(n: u32) -> u32 {
    n * 2
}

const WIDTH: u32 = double(16);
```

Next: [Data types](/specs/types/data-types).
