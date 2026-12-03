---
title: Verification Diagnostics
description: The agent-actionable counterexample JSON format and the complete V001–V013 verification error reference.
---

# Verification Diagnostics

Every `refuted` or `unproved` VC produces a diagnostic. The diagnostic is precise enough for a human to read and compact enough for an agent to act on in one turn.

## Counterexample JSON

The JSON format follows these rules:

- **Budget.** At most about **200 tokens** per diagnostic.
- **Sparse arrays.** Only touched indices appear. `"*"` stands for every other index.
- **Symbolic boundaries.** An integer near a boundary prints symbolically, for example `"N-1"`, `"2^64-1"` or `"FRAMES_MAX"`.
- **Spans.** A span gives the line plus a byte range.
- **Fixes.** At most **two** `bl fix` hints.

```json
{"v":1,"code":"V003","fn":"frame.parse_all","at":{"f":"frame.bl","l":61,"b":[1840,1853]},
 "goal":"ensures err out == old(out)","why":"default failure frame","path":[48,57,59],
 "cex":{"out.count":{"old":"2","now":"0"},"out.items":{"0":{"body.hi":"4"},"*":"_"}},
 "fix":[{"op":"add_clause","text":"ensures err out.count <= FRAMES_MAX"}]}
```

| Field | Meaning |
|---|---|
| `v` | Format version |
| `code` | Diagnostic code (table below) |
| `fn` | Qualified function name |
| `at` | File `f`, line `l`, byte range `b` |
| `goal` | The failing obligation, including any implicit clause |
| `why` | Where the obligation came from |
| `path` | Source lines of the failing execution path |
| `cex` | Sparse counterexample: `old` versus `now` values for mutated places |
| `fix` | Up to two machine-applicable `bl fix` edits |

Here the counterexample shows `out.count` going from `2` to `0` on a failure path. The implicit frame `out == old(out)` is therefore false, and the fix adds an explicit `ensures err` that mentions `out` outside `old`, which drops the frame.

## Verdicts

| Verdict | Meaning | Diagnostic |
|---|---|---|
| `proved` | Holds on every execution | none |
| `refuted` | Has a concrete counterexample | code with `cex` |
| `unproved` | Not settled within the deterministic resource limits | code without `cex` |

`bl verify` must report zero `unproved` for the conformance gate to pass.

## V-code reference

| Code | Obligation | Raised when | Example from the conformance gate |
|---|---|---|---|
| **V001** | Call precondition | A callee's `requires` cannot be proved at a call site | Deleting `try validate(…);` before `apply` |
| **V002** | Postcondition | An `ensures` fails on a success path | Deleting the credit to `dst` in `apply` breaks `total(l) == old(total(l))` |
| **V003** | Failure postcondition or default frame | An `ensures err`, or the implicit `ensures err x == old(x)`, fails | `fail .Empty` where `ensures err error == .Full` is required |
| **V004** | Arithmetic | An executable operator may overflow, divide by zero or shift out of range | `acc + src[i]` on `u8` instead of `@wrap_add` |
| **V005** | Bounds | An index or slice may be out of range | `out.items[out.count + FRAMES_MAX] = f` |
| **V006** | Loop invariant | An invariant fails on entry or is not preserved by an iteration | Weakening the body so that `forall(k in 0..out.count: …)` is not preserved |
| **V007** | Termination | A `decreases` measure does not strictly decrease, or fuel can run out while the guard holds | `at = at;` in `parse_all` |
| **V008** | Struct invariant | An invariant fails at a literal, an element write or a restoration point | Passing a dirty `inout` root to a call |
| **V009** | Well-formedness | A clause or spec call has an argument range, callee `requires` or index that is not established by earlier clauses | Swapping the first two `ensures` of `push` |
| **V010** | Normalization side condition | `0 <= b < 2^k` or `a*2^k < 2^W` fails for `(a << k) \| b`. Dependent goals are suppressed | `be16` with `<< 7`: `usize(lo) < 2^7` |
| **V011** | `expect` | The VC of `.expect("why")` on `?T` or `T ! E` cannot be proved. The call traps at run time, and `bl audit` lists it | `r.push(take 10).expect("empty ring has room")` with a full ring |
| **V012** | `@bits` width | A `@bits` function needs a bit-vector width beyond the supported limit (≤ 64, with spec `int` terms at `2W+2`) | `@bits` on a function that needs more than this |
| **V013** | Dependent type obligation | A dependent parameter/return `where` clause, Σ-type field predicate, or value-indexed refinement (`Fin[n]`, `SliceOf[T, n]`) cannot be proved | Passing `xs.len` to a parameter of type `Fin[xs.len]` or constructing `Range { lo: 10, hi: 3 }` |

## Related codes

| Code | Rule |
|---|---|
| **G001–G006** | Ghost non-interference ([Contracts](/specs/verification/contracts#ghost-code-and-non-interference)) |
| **G005** | A ghost or spec-only form in an executable `while` guard, `bound` or fuel `decreases`. Takes precedence over T062 |
| **T062** | A `while` without `bound` has a `decreases` measure that is not executable and non-ghost |
| **T061** | Forward or out-of-scope reference in a dependent Π-type parameter or Σ-type field telescope |
| **T063** | Reading a QTT-0 erased `ghost` value-index parameter in executable code |
| **P031** | `ensures err err == …`. The failure value is named `error` |

## Diagnostic ordering

Diagnostics are reported in **deterministic source order**. The conformance gate applies single-fault mutants to the showcase programs, and a mutant counts as caught only if its **first** diagnostic carries the designated code. For example, replacing `decreases src.len - at` with `decreases @count(j in at..src.len: true)` must surface **G005** first, not T062 and not a later V-code. A diagnostic that was reported only incidentally, after some other code, does not count.

```json
{"v":1,"code":"G005","fn":"frame.parse_all","at":{"f":"frame.bl","l":54,"b":[1602,1641]},
 "goal":"executable while fuel measure","why":"@count is spec-only","path":[54],
 "fix":[{"op":"replace","text":"decreases src.len - at"}]}
```
