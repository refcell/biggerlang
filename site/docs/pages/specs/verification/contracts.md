---
title: Contracts, Frames & Invariants
description: Normative semantics of requires, ensures, ensures err, old, the default failure frame, struct and deep element invariants, and ghost non-interference.
---

# Contracts, Frames & Invariants

## Clauses

| Clause | Where | Meaning |
|---|---|---|
| `requires p` | `fn`, `ghost fn`, `lemma` | Checked at every call, assumed on entry |
| `ensures p` | `fn`, `ghost fn`, `lemma` | Success path; `result` names the return value |
| `ensures err p` | functions returning `T ! E` | Failure path; `error` names the `E` value |
| `invariant p` | `struct`, `while`, `for` | Struct invariant or loop invariant |
| `decreases m` | `ghost fn`, `lemma`, `while` | Well-founded termination measure |

Clause order is fixed by rule W2. Function clauses come as `requires`\*, `ensures`\*, `ensures err`\*, then an optional `decreases`. Loop clauses come as `invariant`\*, an optional `decreases`, then an optional `bound`. A `for` loop takes only `invariant`.

The keywords `result`, `error` and `old` are restricted to their contexts. `result` is allowed only in `ensures`. `error` is allowed only in `ensures err`. `old` is allowed only in `ensures`, `ensures err` and loop `invariant`. A body `assert` must not mention `old`.

```bl invalid
fn first(a: [u32]) -> u32 ! FrameErr
    ensures err err == .Short
{
    if a.len == 0 { fail .Short; }
    a[0]
}
```

`err` is reserved only to keep `ensures err` LL(1). Writing `ensures err err == …` is **P031**, and its fix hint rewrites it to `error`.

In specs, `==` on a generic `T` is logical identity and needs no `Eq` bound.

## Left-to-right well-formedness (V009)

Every clause must be **well-formed**: indices in bounds, spec-call argument ranges established, and callee `requires` discharged. Clauses are checked **sequentially, left to right**:

- each `requires` is checked using only the `requires` before it;
- each postcondition is checked using the established `requires` and the earlier postconditions on the **same exit path**.

```bl
impl[T, const N: Cap] RingBuf[T, N] {
    pub fn push(inout self, take v: T) -> void ! RingErr
        ensures self.count == old(self.count) + 1
        ensures self.at(self.count - 1) == v
        ensures forall(k in 0..old(self.count): self.at(k) == old(self.at(k)))
        ensures err old(self.count) == N
        ensures err error == .Full
    {
        if self.count == N { fail .Full; }
        let s = self.slot(self.count);
        self.items[usize(s)] = v;
        self.count += 1;
    }
}
```

The second `ensures` calls `at`, which requires `i < self.count`. That requirement holds only because the first `ensures` comes before it. Swapping the two clauses is **V009** at the `at` argument range.

## `old(e)` semantics

`old(e)` is the value of `e` **at function entry, after parameter binding**.

- Inside a loop invariant, `old(e)` still means function entry, not loop entry.
- A `take` parameter mentioned in a postcondition denotes its entry value.

At run time, `old` snapshots hold **only scalar or projected values**. Under a quantifier, the entire projected range is snapshotted: `forall(k in 0..n: self.at(k) == old(self.at(k)))` captures `self.at(k)` for every `k` in range. Snapshots live in a **per-call scratch arena** (`old_scratch_max = 1 MiB`) and **never on the execution stack**. A snapshot that cannot be materialized makes its clause **proof-only**, and that includes a snapshot that would overflow the arena.

## The default failure frame

Each `inout x` gets an implicit failure postcondition:

```ebnf
ensures err x == old(x)
```

The implicit frame is **dropped only if** `x`, or a projection `x.…`/`x[…]`, appears **outside every `old(…)`** in some `ensures err`. Mentions inside `old` do not count.

| Explicit failure clause | Frame |
|---|---|
| `ensures err old(self.count) == N` | **kept**: `self` appears only inside `old` |
| `ensures err error == .Full` | **kept** |
| `ensures err out.count <= FRAMES_MAX` | **dropped**: `out` appears outside `old` |

In `RingBuf.push`, both failure clauses mention `self` only under `old`, so `self == old(self)` remains an obligation. Because `push` fails before mutating anything, the frame holds. Inserting `self.head = 0;` before `fail .Full;` is **V003**.

`parse_all` writes `out` before it can fail, so it must opt out of the frame explicitly:

```bl
trait StreamDecoder {
    fn parse_all(src: [u8], inout out: Frames) -> void ! StreamErr
        ensures forall(k in 0..out.count: out.items[k].body.hi <= src.len)
        ensures err out.count <= FRAMES_MAX
        ensures err forall(k in 0..out.count: out.items[k].body.hi <= src.len);
}
```

At run time, an aggregate frame is lowered to equality of its **leaf projections**, with entry values snapshotted in scratch. If any required snapshot cannot be materialized, the frame is proof-only.

## Struct invariants

A struct `invariant` is **assumed**:

- on entry, for every `in` and `inout` parameter;
- **deeply**, on every element or field read through an `in` or `inout` place;
- after a call, for every `inout` argument.

It is **asserted** (V008):

- at every struct literal;
- on element writes `a[i] = v` and `a[i].f = v`;
- after a defining-module write to a sub-place of an `inout` root, at the next **restoration point**: before that root is passed to a call or spawn, at every ordinary exit (including `fail`), and at the closing `}` of a `with inout` block.

Because the assumption is deep, `frames.items[k].body` carries `Span`'s invariant with no extra annotation:

```bl
pub fn payload_bytes(frames: Frames, src: [u8], k: usize) -> [u8] from src
    requires k < frames.count
    requires frames.items[k].body.hi <= src.len
    ensures result.len <= PAYLOAD_MAX
{
    let b = frames.items[k].body;
    src[b.lo..b.hi]
}
```

### Dirty invariants

Between restoration points an invariant may be **temporarily broken**. A write **invalidates** the affected enclosing invariants, whatever the ownership mode. They must be re-established before any invariant-dependent read, transfer, call, spawn or return. A dirty invariant is **never** assumed.

```bl invalid
fn widen(inout s: Span, d: usize)
    requires s.hi + d <= s.lo + PAYLOAD_MAX
{
    s.lo += d;
    touch(inout s);
    s.hi += d;
}
```

After `s.lo += d`, the invariant `lo <= hi` is dirty. Passing `s` to `touch` is a restoration point, so the invariant is asserted there, and the call fails with **V008**.

## Ghost code and non-interference

Ghost state (`ghost let`, `ghost var`, `ghost` fields, `ghost fn`, `lemma`) exists only for proofs, and it is erased before code generation.

| Rule | Requirement |
|---|---|
| **G001** | No value derived from ghost state flows into an executable variable, field, argument, index, return value or `fail` |
| **G002** | Executable code does not call a `ghost fn`. A `lemma` call is a ghost statement |
| **G003** | Ghost code does not write executable places, use caps, allocate or trap |
| **G004** | Ghost code is pure and terminates. A recursive cycle needs a proved well-founded `decreases` |
| **G005** | In an executable `while`, the guard, the `bound`, and any `decreases` used to derive fuel do not mention ghost variables, ghost fields, ghost calls, `@sum`, `@count` or quantifiers |
| **G006** | Ghost state never affects layout, `@size_of`, derives, `Eq`/`Hash`, control flow or scheduling |

```bl invalid
fn scan(src: [u8]) {
    var at: usize = 0;
    while at < src.len
        decreases @count(j in at..src.len: true)
    {
        at += 1;
    }
}
```

This is **G005**: loop fuel would be derived from a spec-only reducer. For forbidden ghost forms, G005 takes precedence over T062, the general rule that a measure without `bound` must be executable. Write `decreases src.len - at` instead.
