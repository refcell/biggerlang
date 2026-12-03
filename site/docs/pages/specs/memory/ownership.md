---
title: Ownership, Parameter Modes & Exclusivity
description: Normative specification of BiggerLang value semantics, parameter passing modes, zero-lifetime borrowing, and the static Law of Exclusivity.
---

# Ownership, Parameter Modes & Exclusivity

BiggerLang combines mutable value semantics with static alias control. Every value has a single logical owner, references are never first-class values, and the compiler enforces the **Law of Exclusivity** in a single forward intraprocedural pass during Tier 0 type checking (`bl check`) without invoking an SMT solver.

## Parameter Modes

Every function parameter and call-site argument is governed by an explicit passing mode. As specified in §1 and §3.2 of the Constitution, mode keywords (`inout`, `take`, `cap`) are grammatical markers that appear only in `Param`, `Arg`, `RetType`, and `WithBind`—never as general unary prefix operators.

| Mode | Parameter Syntax | Call-Site Syntax | Semantics |
| :--- | :--- | :--- | :--- |
| **`in`** (default) | `x: T` | `expr` | Immutable borrow for the duration of the call. |
| **`inout`** | `inout x: T` | `inout place` | Exclusive mutable borrow (logical copy-in/copy-out, passed by reference). |
| **`take`** | `take x: T` | `take expr` | Transfers ownership of the value into the callee. |
| **`cap`** | `cap c: CapType` | `cap path` | Passes a sealed capability handle exclusively for the duration of the call. |

### `in` (Default Immutable Mode)

When no mode keyword is written, the parameter is passed in `in` mode. The parameter binding is immutable throughout the callee body.

- **ABI freedom:** The compiler passes `in` parameters of size ≤ 16 bytes by value in registers and larger values by read-only pointer.
- **Semantic transparency:** Because the Law of Exclusivity (§5.3) forbids any concurrent mutation of the root object for the duration of the call, the choice between by-value register passing and read-only pointer passing is completely unobservable to the program.

### `inout` (Exclusive Mutable Mode)

An `inout` parameter grants the callee exclusive read-write access to a caller place. At the call site, the argument must be a mutable place prefixed with `inout`.

- **Mode invariance (§4.4, R29):** An `inout` argument must have **exact type equality** with the parameter type. While a nominal refinement `type NonZero = u32 where self != 0;` may be implicitly widened to `u32` when passed in `in` mode, passing a `NonZero` place to `inout x: u32` is rejected so the callee cannot write `0` and violate the refinement predicate.
- **Default failure frame (§6.1, G2-#2):** In any fallible function (`-> T ! E`), each `inout x` parameter receives an implicit failure postcondition `ensures err x == old(x)`, unless `x` or a projection of `x` (`x.f` or `x[i]`) is mentioned *outside* `old(...)` in an explicit `ensures err` clause.

### `take` and Unary `copy`

A `take` parameter transfers ownership of the argument into the callee. At the call site, the caller must write `take` before the argument expression.

- **Move checking (`K030`):** Accessing a local variable or place after it has been consumed by `take` is rejected with diagnostic `K030`.
- **Explicit duplication (`copy`):** Prefix `copy e` is a unary expression (`Unary` in §3.4) that duplicates a non-linear value. Writing `take copy x` passes a fresh copy to a `take` parameter while leaving `x` initialized and usable in the caller.
- **Linear protection (`K031`):** Applying `copy` to a `linear struct` value, or attempting to `take` a linear value from a borrowed (`in` or `inout`) place that the caller does not own, is rejected with diagnostic `K031`.

```bl
pub struct Pair {
    pub left: u64,
    pub right: u64,
}

pub fn consume_id(take id: u64) -> u64 {
    id
}

pub fn add_inplace(inout dst: u64, delta: u64)
    requires dst <= 1_000_000 && delta <= 1_000_000
    ensures dst == old(dst) + delta
{
    dst += delta;
}

pub fn update_pair(inout p: Pair, take bonus: u64) -> u64
    requires p.left <= 1_000_000 && p.right <= 1_000_000 && bonus <= 1_000_000
{
    add_inplace(inout p.left, p.right);
    let echoed = consume_id(take copy bonus);
    add_inplace(inout p.right, echoed);
    consume_id(take bonus)
}
```

### Receiver Mode on `self`

In an `impl` or `trait` method signature, only a leading `self` parameter may omit its `: Type` annotation (Rule **W1**). The mode declared on `self` (`self`, `inout self`, `take self`, or `cap self`) defines the receiver mode. A method call `x.m(...)` implicitly borrows or consumes `x` according to the declared mode of `self` without repeating the mode keyword before the receiver.

## Zero Lifetimes

BiggerLang has **no lifetime annotations**, no reference types (`&T` or `&mut T`), and no raw pointers. Memory safety and alias freedom are achieved without lifetime parameters through strict lexical scoping:

1. **No stored references:** No `struct`, `enum`, array, or local variable may store a reference or pointer.
2. **Bounded lifetime escape:** Only two forms of call result can borrow storage that outlives the call expression itself:
   - A borrowed slice or view returned via `-> Type from p` (§5.4).
   - An exclusive projection `-> inout Type from p` or capability projection `-> cap Type from p`, which the grammar requires to be immediately bound inside a lexical `with` statement (§3.3, §3.5).
3. **Single-pass intraprocedural tracking:** When a call produces a `from p` result, the root of argument `p` remains loaned in `in` mode until the last lexical use of the returned binding. This loan is tracked in one forward intraprocedural pass during Tier 0 with zero SMT queries.

## The Law of Exclusivity

Every function call and every `scope` concurrency block must satisfy the **Law of Exclusivity** (§5.3).

### 1. Loan Sets and Left-to-Right Frozen Indices

Each call expression forms a single **loan set** covering its receiver and all arguments. Similarly, a `scope cap t { ... } join { ... }` block forms a single loan set covering every argument across all of its `spawn` statements.

When arguments contain index expressions (such as `a[i]` or `m.items[step(inout idx)]`), evaluation proceeds strictly **left to right**:

1. Each index expression in an argument place is evaluated once in left-to-right argument order and **frozen** into an anonymous temporary before the loan on that place is recorded.
2. A later argument expression in the same call cannot mutate any root variable that an earlier argument has already loaned.

### 2. Static Path Overlap

Whether two place expressions overlap is decided syntactically by Tier 0 without consulting the SMT solver:

- **Disjoint struct fields:** Two paths `r.f` and `r.g` rooted at `r` with distinct field names `f != g` are disjoint. Split mutable borrows such as `step(inout s.left, inout s.right)` are legal (subject to `O002` and `O004` when `s` carries an `invariant`).
- **Prefix containment:** A root or prefix path `r` overlaps every path beginning with `r.` or `r[...]`.
- **Array and slice indexing:** Two indexed paths `a[i]` and `a[j]` overlap **unless** both `i` and `j` are syntactically distinct integer literals (for example, `a[0]` and `a[1]`). Even if `i != j` is provable in SMT, Tier 0 treats dynamic indices as overlapping; use `a.swap(i, j)` from `std` to swap dynamic array elements.

```bl fragment
// Legal: distinct field projections and distinct integer literal indices
swap_u64(inout pair.left, inout pair.right);
swap_u64(inout arr[0], inout arr[1]);

// For dynamic indices i and j, use the standard library primitive:
arr.swap(i, j);
```

### 3. Conflict Rules (`O001`, `O002`, `O004`)

| Code | Rule |
| :--- | :--- |
| **`O001`** | An `inout` loan on any path of root `r` conflicts with every overlapping `in`, `inout`, or live `from r` loan in the same loan set or lexical scope. |
| **`O002`** | Taking an `inout` sub-place (e.g., `inout s.field`) of a struct that declares an `invariant` is legal **only inside that struct's defining module**, and emits a restoration VC (`V008`). Outside the defining module, fields of an invariant-bearing struct are read-only. |
| **`O004`** | Inside a `scope` block, sibling `spawn` jobs may borrow disjoint fields `inout r.f1` and `inout r.f2` only if the type of `r` declares **no** `invariant`. |

```bl invalid
fn alias_violations(inout xs: [u64; 8], i: usize, j: usize)
    requires i < 8 && j < 8 && i != j
{
    // ERROR O001: inout xs[i] conflicts with overlapping in xs[i]
    add_inplace(inout xs[i], xs[i]);

    // ERROR O001: dynamic indices xs[i] and xs[j] overlap in Tier 0
    add_inplace(inout xs[i], xs[j]);
}
```

### Invariant Restoration After Defining-Module Sub-Place Mutation (`O002`)

Within the defining module of an invariant-bearing struct `S`, code may mutate `self.field` directly or pass `inout self.field` to a helper. Between the mutation and the next **restoration point**, `S`'s invariant is marked dirty and may be temporarily violated (no read may assume a dirty invariant). The verifier asserts that `S`'s invariant is restored (`V008`) at whichever restoration point occurs first:

1. Before the root `self` is passed (`in`, `inout`, or `take`) to any function call or `spawn`;
2. At every ordinary exit from the function (`return`, tail expression, `fail`, or `try` propagation);
3. At the closing `}` of a `with inout` projection block.
