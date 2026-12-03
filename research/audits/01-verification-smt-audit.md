# Adversarial Audit 01: Formal Verification & SMT Soundness

*Mode: review plan (adversarial red-team). The output was required to start with the title, so this note sits on line 2. I read all three proposals in full. Every finding below cites the proposal text by line number. I ran no BiggerLang toolchain because none exists. Verdicts on whether a contract is provable come from working the VCs by hand.*

## 0. Bottom line

**B is the most sound, A is the right base, and C is unsound as written.**
- **B:** it uses one bit-vector semantics for both specs and code, has no `assume`, checks certificates, has no function pointers and no trait axioms. Its three examples hold up. It pays for this with expressivity cliffs.
- **A:** it has the best balance of soundness and expressivity, and its RingBuf and Ledger are correct. It has six real holes:
  1. Release builds trust `assume`.
  2. The proof cache ignores callee bodies that the verifier unfolds.
  3. `<<` is normalized to plain multiplication.
  4. Signed `/` and `%` can mismatch SMT semantics.
  5. Fuel for recursive ghost functions is unspecified.
  6. Its own `parse_all` example is missing a loop invariant.
- **C:** it has function values, which allow indirect recursion inside "total" spec functions. Its `by bits` bridge makes its own frame-parser contract unprovable. Its RingBuf FIFO claim does not follow from its contracts. Its stated quantifier fragment is outside the known decidable fragment.

**Canonical v0.1 recommendation:** take A's architecture with B's soundness mechanisms bolted on (§6).

---

## 1. Cross-cutting soundness holes

✅ means handled, ⚠️ means partial or underspecified, ❌ means a hole or absent.

| # | Hole | A | B | C |
|---|---|---|---|---|
| S1 | **`assume` discharges safety VCs in unchecked builds** | ❌ `assume` is "Debug/sim only" (A:513), but proofs erase checks in release (A:587). So `assume i < len` silently removes a bounds check, which contradicts axiom 4. `--verified` only *reports* `assume` (A:1190). | ✅ "No user `assume`" (B:157). "No unproved assumption removes a memory check" (B:§1). | ❌ `assume Expr, "why"` (C:237) has no release semantics at all. |
| S2 | **Proof-cache staleness** | ❌ The cache key uses "callee contract hashes (not bodies)" (A:586), but pure bodies in the same module are unfolded with fuel 1 (A:531). Editing the body of `slot()` leaves the cached proof of `push`'s `forall` clause marked proved, and that proof depends on `slot`'s body. | ✅ Keys are contract projections only, with no unfolding (B:§5 item 1). | ❌ Unspecified. Unguarded pure functions (`can_transfer`, `valid_packet`) must be unfolded, so the same hazard applies. |
| S3 | **Spec integers vs machine integers when contracts run** | ⚠️ Specs are over `int` (A:522), but contracts "execute at every step" in sim (A:709), and an unproved `assert` stays as a runtime check. A runtime `a + b` in u64 either traps where the proof says true, or wraps. | ✅ One bit-vector interpretation everywhere. Overflow-prone specs are written in `u128` (B:151). | ❌ The same split, made worse. C:771 `assert a.bal + b.bal == old(a.bal)+old(b.bal)` overflows u64 at runtime when both balances are near max. Using `old()` in a body assert forces hidden entry snapshots. |
| S4 | **Well-definedness of spec calls to executable functions** | ⚠️ Only the callee's `requires` is checked (A:524). The implicit safety VCs of an unfolded body (overflow, index, div-by-0) are not, so `f(u32.MAX)` with body `x+1` gets the value 2³² while `result: u32`. The VC context becomes contradictory. The same gap applies to range checks on int→u32 arguments in spec calls (e.g. `self.at(self.count - 1)`). | ✅ "Contract terms must themselves be defined on the paths where evaluated" (B:§5), with no user calls in specs. | ❌ Unspecified. Every pure function is spec-callable (Law 6). |
| S5 | **`<<` semantics** | ❌ `x << k` is normalized to `mul 2^k` (A:548), but the overflow VC list covers only `+ - *` (A:485). If `<<` discards high bits, then `u8: 0x80 << 1` is 0 at runtime and 256 in the logic, which contradicts `y ≤ 255` and gives a vacuous context. If it traps, the needed VC is missing. | ✅ Has no shift operators (B:88–92). | ❌ Shifts live only in `by bits`. SMT `bvshl` with count ≥ width gives 0, while x86 masks the count. No count VC is listed in Tier 0 (C:422). |
| S6 | **Signed `/` and `%` vs SMT-LIB `div`/`mod`** | ❌ "Literal operand → QF_LIA div/mod." SMT `div` floors (−7 div 2 = −4) while machines truncate (−3). `mod` is non-negative (1) while machines return −1. Unspecified. | ✅ `bvsdiv`/`bvsrem` match the machine. | ❌ "Mathematical int with range bounds" has the same mismatch. `MIN / -1` is also not listed (C:422). |
| S7 | **Leaking ghost state into executable behaviour** | ⚠️ Only *data* flow is banned (A:514). Missing bans: control flow (`if ghost_x {exec}`), ghost code mutating exec places, ghost fields inside `@derive(Eq)` or `meta.size`, and ghost loop bounds. | ✅ Has no ghost state. | ❌ No rule at all. `ghost` *parameters* (C:192) can be read by executable callees. |
| S8 | **When invariants are *assumed*** | ❌ A says when they must *hold* (A:§5.3) and that inout places "may break the invariant temporarily" (A:541). It never says when the verifier may assume them: loop heads, deep invariants of array elements, after calls. All `Frame`, `Span` and `FrameList` fields are `pub`, so foreign modules can break invariants on local vars. | ✅ Only the defining module writes fields. Invariants are "not assumed there after a write" (B:139). | ❌ Fields have no visibility (C:153), so any package can mutate fields of an invariant-bearing struct. Invariants are assumed only "on entry" (C:434). |
| S9 | **`inout` of a sub-place of an invariant-bearing aggregate or a refinement** | ❌ `f(inout fl.items[k])` changes `next` behind `FrameList`'s back. `bump(inout p)` with `p: Port` and a `u16` parameter can write 0. Neither requires mode invariance nor a VC on writeback. | ✅ Nominal refinements (B:149). No `mut` delegation that bypasses an aggregate invariant (B:139). | ❌ The same as A, and worse: path-sensitive inference silently refines `x: u16` into `Port`. |
| S10 | **`inout` place index evaluation** | ⚠️ `g(inout s.idx, inout s.arr[s.idx])`: whether the index read counts as an access, and whether writeback uses the frozen entry index, is unspecified. | ✅ "Open permissions left to right, keeping earlier arguments protected" (B:§4). | ⚠️ Unspecified. |
| S11 | **Meaning of `old(e)`** | ⚠️ A relies on `old(self.at(i))` with `i` quantifier-bound *outside* `old` (A:860). The rule "old replaces state roots, not bound variables or ghost lets" is not written. Inside a loop `invariant`, "entry" (function or loop) is ambiguous. | ✅ "function-entry environment" | ⚠️ `old` is allowed anywhere, including body asserts, at runtime cost. |
| S12 | **Error-path postconditions** | ✅ `ensures` and `ensures fail` are split cleanly and inout is written back on both paths. ⚠️ The order of postcondition checks vs `defer`/`errdefer` is unspecified. A `defer` that mutates an inout place runs *after* the result is computed. | ✅ `fails` is an ordered decision table and `onerror` covers the failure post-state. This is the strongest of the three. | ❌ Bare `ensures P` applies to *both* outcomes (`ok` is just a bool). Whether `result` is well-formed under `not ok`, or `err` under `ok`, is unspecified. `set` params on the fail path may leave the caller's place **uninitialized**, which is a definite-init hole. |
| S13 | **What happens when a `bound` is exhausted** | ✅ VC, otherwise trap (A:§4.7). ⚠️ `bound n` with runtime `n`: evaluation once at entry is not stated. | ✅ The bound must be proved. N+1 iterations is not verified (B:148). | ❌ Unspecified. If the loop silently exits, every `!cond`-at-exit proof is unsound. |
| S14 | **Indirect recursion making "total" spec functions inconsistent** | ✅ No closures or function pointers, and an acyclic call graph. | ✅ No function pointers, and trait methods are leaves (B:218). | ❌ **Fatal.** `fn(...)` types (C:209) and closures (C:396 `|inout n|`, which is not even in the grammar) let a pure function call itself through a parameter. Specs that use such a function as a total function become inconsistent. |
| S15 | **Trait-contract inheritance and laws** | ⚠️ "Impls inherit" (A:244), but the grammar lets impl functions carry clauses: add `requires` or not? Laws may name effectful or trapping methods. `@derive(Eq, Ord)` "proves laws by induction", which is false for `f32`/`f64` fields (NaN breaks reflexivity). | ✅ Contracts are inherited and there are no quantified trait axioms. | ❌ No inheritance rule. Laws are "axioms" with no instantiation policy. Named impl `Ord for Point as by_y` combined with supertrait law `antisym: cmp==Equal ⇒ eq` against the canonical `Eq` is unprovable, or unsound if it is skipped. Derived float laws are false. |
| S16 | **Simulated handlers vs capability contracts** | ⚠️ `SimJournal`, `SimClock` and others are never checked against the capability trait's contracts. DST can exercise behaviour the proof excluded, or the reverse. | ⚠️ Only "trusted provider contract" is stated (B:155). | ❌ Absent. |
| S17 | **Calls with unproved, non-executable `requires`** | ❌ A callee erases its checks under `requires`. If a caller's precondition VC is unproved *and* not executable (ghost `total()`, `int`, `Seq`), nothing checks it, and the callee's erased bounds checks become memory-unsafe. | ✅ Checks are kept unless the whole graph is closed and proved (B:164). | ❌ Unspecified. |

---

## 2. Decidability and solver-timeout traps

| Trap | A | B | C |
|---|---|---|---|
| **Nonlinear arithmetic** | Good: non-literal `* / %` are rejected from Tier 1 (A:556). Cliff: generic value parameters are *symbolic* under definition-site verification, so `% N` in `RingBuf[T,N]` is nonlinear (A avoids this only by hand-coding `slot`). Exec `a*b` overflow VCs are also nonlinear and need an explicit "Tier 0 or runtime check" route. | **Bit-blasting cliff.** QF_AUFBV with symbolic 64- and 128-bit `*`, `/`, `%` is decidable but practically intractable (multiplier circuits). There is no escape hatch beyond "budget", and the advice to "specify conservation in u128" invites more of it. | ❌ Only *specs* need `by nonlinear` (C:457). Executable `x*y` produces an overflow VC that C claims Tier 0 handles with "Simplex QF_LIA" (C:422), which is impossible. |
| **Quantifiers** | Tier 1 instantiates hypotheses in one round, which is sound but incomplete. Three gaps: `exists` *goals* need witnesses (skolemizing only works for `forall` goals); Tier 2 allows unbounded `forall x in T` with "no user triggers", which invites matching loops and solver instability; and "`unknown` in the green zone is a compiler bug" (A:564) overclaims, because incompleteness will produce spurious `sat` and `unknown` results. | `all(i,N≤32)` expands to a conjunction, so it is decidable. The cost is that no frame or property over arrays longer than 32 can be stated, except through `store` equalities. | ❌ C admits reads of the form `a[i + c]` (C:456). That allows `a[i] ≤ a[i+1]`, which is exactly the offset extension Bradley–Manna–Sipma show to be **undecidable**. Laws are used "as axioms" (C:627) with no trigger or round policy: `trans` laws blow up cubically, and laws that build new terms (e.g. associativity) loop forever. |
| **Recursive spec functions** | ❌ `ghost fn sum` (A:955) is recursive with `decreases`, but its **fuel and encoding are unspecified**. A forall-axiom encoding triggers `sum(a,n) → sum(a,n-1)`, a matching loop. Mutual recursion between lemmas or ghost functions needs a check across the strongly connected component. | ✅ None ("no recursive SMT definitions", B:151). Expressivity cost: no array sums. | ⚠️ `lemma fn` uses `decreases`; recursive definitions for Seq/Set/Bag are unspecified. |
| **Array and sequence theory** | ❌ `Seq[T]` is placed in Tier 1 as "array theory with extensionality" (A:550). Concat and subsequence are not array theory; that is a decidability claim with nothing behind it. View terms need a canonical `(src, lo, hi)` encoding for the checksum "congruence" argument (A:1116) to work, and that encoding is unspecified. | ✅ Views lower to (base array, offset, length). | Same as A. |
| **Bridging bit-vectors and LIA** | ⚠️ "Mixing int and BV in one VC is a compile error" (A:554), but `@bits` function *contracts* are imported into LIA callers, and the bridge semantics are unspecified. | ✅ No bridge. | ❌ "exports its proven ensures range" (C:457) is undefined. It does not say how index expressions (`at+2`) inside `by bits` are typed or who discharges their bounds. Two separate `by bits` blocks are unrelated opaque terms (see §3, C-c). |

---

## 3. Worked-example audit

### Proposal A

| Example | Verdict | Findings |
|---|---|---|
| **RingBuf** (A:820–900) | ✅ **Provable as written.** | I checked all VCs. `slot` stays below 2²¹ with no overflow. `push`'s `forall` is a 4-way linear case split. `pop`'s `old(self.at(0))` is well-formed because `count == old(count)-1` with `count: u32 ≥ 0`. Both `forall` clauses check out. Caveats: (1) proving `push` depends on unfolding `slot`'s body, so it is exposed to the stale-cache hole S2; (2) it is correct only if the int→u32 range VC on `self.count - 1` is treated as well-formedness (S4). |
| **Ledger** (A:910–1060) | ✅ conditional | `sum_update` holds by induction on all three cases (k<n−1, k=n−1, k≥n). It needs the hypothesis `∀i. i==k ∨ a[i]==b[i]` instantiated at `n−1`, which is a ground term, so that works. `apply`, `validate` and `execute` are all fine, and failure-path `l == old(l)` holds on every `try` exit. **Conditions:** (1) recursive-fuel semantics for `sum` must be specified (§2); (2) Tier 2 must be enabled. **Notes:** `apply` is `pub`, so the claim that only `execute` can move money via a `Grant` is false: any module can call `apply` directly. The DST test's `Rng.below(...) → AccountId` refinement VC (A:684) cannot be proved without a `Rng` contract (`result < n`), so it stays a runtime check. |
| **Frame parser** (A:1062–1170) | ⚠️ **Partly unprovable.** | `parse_frame` ✅: every bound and overflow VC works, and the `ensures` well-formedness is ordered correctly. **`parse_all` ❌:** under A's own rule that inout places may break invariants between observation points (A:541), the loop head is not an observation point. With only `pos ≤ src.len` and the `forall` as loop invariants, `out.count ≤ FRAMES_MAX` is unknown, so the index VC on `out.items[out.count] = f` (A:1148) and the exit invariant VC both fail. **Missing `invariant out.count <= FRAMES_MAX`.** Interval and octagon analysis cannot infer it from the `!= 256` guard. **`payload_bytes`** is provable only if **deep** element invariants (`items[k].body.lo ≤ hi`, `hi−lo ≤ 1024`) are assumed for `in` parameters, which is unspecified (S8). The functional spec is weak: `parse_all` promises only `next ≤ src.len`, not contiguity, validity or count, and the "frames so far on failure" comment is not in any contract. |

### Proposal B

| Example | Verdict | Findings |
|---|---|---|
| **Ring** (B:240–290) | ✅ Provable. | The `store`-equality postcondition plus `onerror r == old(r)` is a complete frame. **Note:** the FIFO claim ("This proves FIFO order", B:290) is a *prose* argument over `Q[j]`; no obligation checks it. The ring is not generic, and a generic `Ring[T,N]` with N > 32 cannot carry a quantified FIFO spec in B's logic. |
| **Ledger** (B:300–340) | ✅ Provable. | The `fails` table is complete and ordered, conservation in u128 is exact, and both `edit` writes are justified. **Expressivity note:** a ledger of N accounts with total conservation is *inexpressible* (no sums, no recursion), so B scoped the example down to two fields. |
| **Frame parser** (B:345–390) | ✅ Provable. | Short-circuit well-definedness of `src[1+k]` and the ordering of the `.Data` row both work. The loop invariant prefix plus the `n−i` rank and `bound 16` are discharged. Note that B has no bitwise operators, so real headers need `/` and `%`. |

### Proposal C

| Example | Verdict | Findings |
|---|---|---|
| **Ring** (C:680–725) | ❌ **Claims vacuous.** | `push` constrains only `r.buf[(h+len)%4] == x`. Other slots are **unconstrained**, so an implementation that zeroes them verifies. `pop` says nothing about `r.buf` at all. The claimed "Exact FIFO… preservation of existing elements" (C:675) **cannot be derived** by any client. The fix is B-style `r.buf == store(old(r.buf), …)` in `push` and `r.buf == old(r.buf)` in `pop`. Safety VCs are fine. |
| **Ledger** (C:740–772) | ✅ The contract is provable. ⚠️ | `ok == can_transfer(...)`, conservation in int, and atomicity all hold. Body assert C:771 overflows u64 if it runs unproved (S3) and needs hidden `old` snapshots. Exclusivity rejects `transfer(inout accts[i], inout accts[j])`, so the API is unusable on any account array. |
| **Frame parser** (C:790–830) | ❌ **`ensures ok == valid_packet(src, at)` is unprovable.** | `valid_packet` uses `by bits { (src[at] >> 4) == 1 }` (a bool block) while `parse` uses `by bits { src[at] >> 4 } != 1` (a u8 block compared in LIA). Under C's isolation rule (C:457) these are two unrelated opaque terms and congruence cannot equate them. Further gaps: who checks the bounds of `src[at+2]` inside `by bits`, and is `at+2` evaluated in BV (wrapping) or LIA? Whether `<<` in `channel` wraps or traps is unspecified. `body_size`'s `≤ 4095` is provable in BV. |

---

## 4. Verdict and ranking

| Rank | Soundness | Verification ergonomics | Summary |
|---|---|---|---|
| **Soundness** | **B > A ≫ C** | — | B closes almost every hole by construction. A's holes are spec gaps with local fixes. C has architectural holes (S14, S1, S13, bridging) on top of two broken examples. |
| **Ergonomics** | — | **A > C > B** | A has ghost state, lemmas, bounded quantifiers, executable specs and outcome-split ensures. C is terser but its token savings come partly from contracts that do not prove what they claim. B's `all ≤ 32`, lack of recursion, always-on `edit` checks and bit-blasting cliff will push users to skip verification. |
| **Canonical base** | **A**, hardened with B's mechanisms | | Adopt from B: one fixed bit-vector semantics for runtime-evaluated contracts, the `fails` decision table, no unchecked `assume`, certificate checking, nominal refinements, field-write ownership, and left-to-right place protection. |

---

## 5. Blockers by proposal

- **A:** S1 (`assume` in release), S2 (cache key ignores unfolded bodies), S5 (`<<`), S6 (signed `/` and `%`), recursive-fuel semantics for `sum`, and S8 (the missing loop invariant in `parse_all`).
- **B:** no soundness blockers. The expressivity limits (no sums, `all ≤ 32`) and the bit-blasting cliff for 64/128-bit `*` and `/` are ergonomic risks, not soundness ones.
- **C:** S14 (function values), the `by bits` bridge, the vacuous FIFO contracts, S1, S13, S12 (`set` on the fail path), and the undecidable `a[i+c]` fragment claim.

---

## 6. NON-NEGOTIABLE FIXES for the BiggerLang v0.1 Verification Spec

1. **`assume` never removes a check.** In any build where an `assume` is not executed, facts derived from it must not discharge safety VCs. `bl build --verified` fails on any `assume` or `@trusted` item that is not on an explicit manifest allowlist.
2. **Proof-cache soundness.** The VC cache key must include the hash of every body the VC unfolds (same-module pure functions, ghost functions, lemma bodies used for fuel), or the spec must forbid unfolding. Adding a test that edits a callee body and checks that dependent proofs re-verify is required.
3. **One semantics for runtime-evaluated contracts.** Contracts that run at runtime (debug, sim, unproved `assert`) evaluate with the same meaning as the proof. Either use arbitrary precision at runtime, or reject any spec expression whose machine evaluation could overflow. A body `assert` may not mention `old`.
4. **Exact machine-to-logic arithmetic rules.**
   - `<<` either traps on lost bits (with an explicit VC) or encodes as `mod 2^w`.
   - Signed `/` and `%` encode with truncation semantics, not SMT `div`/`mod`.
   - Shift count ≥ width is a VC.
   - `MIN / -1` is a VC.
   - Wrapping operators encode as `mod 2^w`. Non-literal `*%` goes to the nonlinear tier.
5. **Well-definedness of spec calls.** A spec call to an executable function requires its `requires`, **all of its body's safety VCs**, and range VCs for int→machine arguments. A function with any unproved safety VC cannot be unfolded in a spec.
6. **Ghost non-interference, fully stated.** Ghost values cannot flow into executable data, branch conditions, loop bounds, indices, `meta.*` layout or derived `Eq`/`Hash`. Ghost code cannot mutate executable places or call `with` functions. All ghost code and lemmas must terminate, checked across each recursive group of functions.
7. **Recursive spec functions use explicit fuel.** Default fuel is 1, raised per call site with an explicit annotation. Encode with `define-fun-rec` or fuel-indexed axioms, never with an untriggered `forall`.
8. **Quantifier policy.**
   - Tier 1 accepts only the array-property fragment exactly as Bradley–Manna–Sipma define it: no `a[i+c]` alongside `a[i]` on the same array.
   - `exists` goals need a witness or move to Tier 2.
   - Tier 2 unbounded quantifiers need declared triggers or a bounded-round instantiation.
   - Trait laws are instantiated in exactly one round.
   - Remove the "unknown in the green zone is a compiler bug" promise and report incompleteness as `unproved`.
9. **When invariants are assumed and asserted.**
   - Assume a type invariant at function entry for parameters, after a call returns for inout arguments and results, and deeply for every element read from arrays or fields of an `in` parameter.
   - Never assume one at a loop head unless it is stated as a loop invariant.
   - Only the defining module may write fields of a type that has an invariant.
10. **Mode invariance.** An `inout` argument's type must equal the parameter type exactly, including refinements. An `inout` sub-place of an invariant-bearing aggregate is either forbidden, or leaves the parent invariant open until it is re-established.
11. **Place semantics.** The index expressions of an inout place are evaluated once, left to right, before the call. Those reads count as accesses. Writeback uses the frozen indices.
12. **`old(e)` defined precisely.** `old` replaces every mutable root (inout parameters and capability abstract state) with its function-entry value. Bound variables, `result`, `error`, and ghost lets keep their current bindings. Inside a loop `invariant`, `old` still means function entry.
13. **Outcome-split postconditions.**
    - Keep A's `ensures` / `ensures fail`.
    - Add B's optional ordered `fails .Tag if P` table.
    - `result` is ill-formed on the failure path and `error` on the success path.
    - Postconditions are checked **after** all `defer` and `errdefer` blocks run.
    - `set` or out parameters must be initialized on every exit, failure included.
14. **Bound semantics.** Evaluate `bound n` once at loop entry. Exceeding it is a VC, otherwise a trap; a silent exit is never allowed. A function containing a `bound forever` loop cannot be used in specs.
15. **No function values or closures in v0.1.** If they are added later, they must carry contracts and come with a check against recursion through function values.
16. **Trait soundness.**
    - Impls inherit contracts verbatim; extra `requires` are rejected.
    - Laws may mention only pure, non-trapping methods.
    - `@derive(Eq, Ord)` is rejected for float fields and must exclude ghost fields consistently in both spec and runtime `Eq`.
    - Spec `==` is distinct from the `Eq` impl, and runtime branch conditions are encoded through the `Eq` call.
    - A trait's set of laws must pass a satisfiability (vacuity) check.
17. **BV↔LIA bridge contract.** A `@bits` function exports to LIA callers only comparisons and linear facts over the unsigned or signed value of its inputs and outputs, with range axioms. Index safety inside `@bits` is a separate LIA obligation. Blocks such as C's `by bits` expressions are banned; `@bits` applies at function granularity only.
18. **Unproved non-executable preconditions.** If a caller's `requires` VC is unproved and the predicate is not executable, the callee keeps all of its runtime checks, or the build fails under `--verified`.
19. **Vacuity checks are mandatory.** Run them on `requires`, struct invariants, refinement predicates, lemma preconditions and trait law sets, and fail CI on V201.
20. **Handler conformance.** Every handler installed via `with` (including `std.sim`) must be verified against its capability trait's contracts, or listed in the trusted manifest.
21. **Conformance gate.** The canonical spec ships A's three examples with the fixes applied (`parse_all` invariant, deep invariants, fuel), plus B's single-fault mutants. Each mutant must be **rejected**:
    - wrong ring slot;
    - omitted credit;
    - off-by-one payload read;
    - C-style ring with a missing frame clause, which must fail a FIFO client test.

## Needs decision

- **Spec arithmetic:** A's spec-level `int` with full well-definedness rules (fixes 3–5), or B's single bit-vector semantics everywhere? I recommend A's `int` for proofs, with B's rule that runtime-evaluated contracts must be overflow-free.
- **How far to adopt B's `edit` blocks:** they are sound, but their checks stay on in production even when proved, which contradicts the "zero cost when proved" principle shared by A and C.
- **Generic value parameters:** whether to allow per-instantiation re-verification (concrete `N`) to escape the nonlinear cliff of definition-site proofs.