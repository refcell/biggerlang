# Round-2 Gate Audit 2: Verification, Systems & Concurrency

*Mode: review implementation (adversarial gate audit of `specs/CONSTITUTION.md`).*

**Bottom line:** `specs/CONSTITUTION.md` cannot pass the gate yet for two reasons:
1. **Physical truncation blocker:** `specs/CONSTITUTION.md` on disk ends mid-line at line 272 / byte 30,799 (`| 48 | lemma | specification | L`). Keywords #49–50 and **all of §§2.2–9** (grammar, type system, ownership/views, verification rules, concurrency/DST, compiler budgets, and the 3 showcase programs in §9) are missing from the file on disk.
2. **Design & VC blockers in Part 1 (R01–R82 & §1.7):** Even within the decisions committed in Part 1, there are **13 concrete soundness, aliasing, stack-safety, concurrency/DST, and showcase-VC traps** that will break §§4–9 if not corrected when completing `specs/CONSTITUTION.md`.

---

## 1. Verification Soundness & Showcase VC Audit

### 1.1 Verification Rule Audit (`R21`–`R45`)
- **Default Failure Frame (`R32`/`R58`) vs. `old(...)` Mentions (Soundness Trap):**
  - `R32`/`R58` specifies that unmentioned `inout` parameters get a default failure frame `ensures err x == old(x)`.
  - In Showcase 9a (`RingBuf.push` / `pop`), the error spec is `ensures err old(self.count) == N;`. This mentions `self` **only inside `old(...)`** (constraining entry state, not post-state). If mentioning `old(self.count)` disables the implicit `self == old(self)` frame, `push` and `pop` become **vacuous on the error path** (allowing `push` on a full buffer to corrupt `self.items`).
  - Conversely, in Showcase 9c (`FrameParser.parse_all`), `out.count = 0;` and loop iterations mutate `out` **before** a later frame fails with `try parse_frame` or `fail .TooMany`. If `parse_all` omits `ensures err`, the default failure frame injects `ensures err out == old(out)`, which is **false and unprovable**!
- **`@sum` / `@count` Built-In Reducers (`R39`) vs. Struct Arrays (`[Account; 1024]`):**
  - `R39` replaces Proposal A's recursive `ghost fn sum` and inductive `lemma sum_update` with built-in `@sum` / `@count`.
  - However, in Showcase 9b (`Ledger`), `l.accounts` has type `[Account; ACCOUNTS_MAX]`, not `[u64; ACCOUNTS_MAX]`, and closures are banned (`R34`). A slice-only `@sum(xs, lo..hi)` **cannot sum `l.accounts[i].balance`**!
  - Furthermore, `genesis` mutates `accounts[i].id = i`. The `@sum` point-update axiom must cover both field-projected point updates (`a[k].balance = v`) and frame preservation across disjoint-field writes (`a[k].id = i`).
- **`decreases`-as-Fuel (`R33`/`R65`) vs. Ghost Non-Interference (`R27`):**
  - `R33` and `R65` allow an executable `while` loop to omit `bound n` and derive runtime fuel from `decreases m`.
  - If `m` references `ghost` state or a `ghost fn`, evaluating `m` at runtime for fuel violates Ghost Non-Interference (`R27`). And because `bl check`/`bl build` do not block on SMT (`R47`), `m` (typed in `int`) could be negative at runtime when the termination VC is unproved.
- **Bitwise-to-LIA Normalization (`R25`, `R44`) & Signed Right Shift:**
  - `R44` normalizes disjoint packings `(a << k) | b` into LIA `a * 2^k + b`. That identity is **unsound** unless the verifier first discharges the range VC `0 <= b < 2^k` and `0 <= a * 2^k < 2^W`.
  - `R26` defines signed `/` as truncation toward zero, whereas arithmetic `>> k` on signed integers rounds toward $-\infty$ ($\lfloor x / 2^k \rfloor$). Normalizing `x >> k` to LIA `div 2^k` is only sound if restricted to unsigned integers or encoded as floor division.
- **`ensures err` Keyword (`R60`) vs. Contextual Error Binding (`R32`):**
  - In `Clause = "ensures" ["err"] Expr⟨t⟩`, `err` cannot be in `FIRST(Expr)` without creating an LL(1) `FIRST/FIRST` conflict after `ensures`. Thus `error` must be the contextual identifier inside `ensures err`, and the parser must emit a targeted fix hint if an agent writes `ensures err err == .Tag`.

### 1.2 Hand-Check of Showcase VCs (9a `RingBuf`, 9b `Ledger`, 9c `FrameParser`)

| Showcase | Hand-Checked VCs | Verdict & Missing / Broken Obligations |
|---|---|---|
| **9a `RingBuf[T, const N: Cap]`** | `new`, `len`, `slot`, `at`, `push`, `pop`, `@test` | **Conditional PASS once 3 rules are written in §§4–6:** (1) `Cap` must carry the refinement `type Cap = u32 where self > 0 && self <= 1_048_576;` and generic value parameter refinements must be assumed in scope so `self.head + i` in `slot` and `self.head + 1` in `pop` cannot overflow `u32`; (2) `ensures` clauses must have **left-to-right sequential well-formedness** so `self.count == old(self.count) + 1` makes `self.at(self.count - 1)` well-formed (`self.count >= 1`); (3) `ensures err old(self.count) == N;` must preserve the implicit `self == old(self)` frame because `self` only appears inside `old(...)`. |
| **9b `Ledger`** | `genesis`, `can_transfer`, `validate`, `apply`, `authorize`, `execute` | **FAIL unless 3 fixes are applied:** (1) `@sum` must support indexed field comprehension `@sum(i in 0..ACCOUNTS_MAX: l.accounts[i].balance)` with built-in point-update axiom on `l.accounts[k].balance`; (2) `apply` must be package-private (`fn apply`, not `pub fn apply`) so external callers cannot bypass `Grant` and `execute`; (3) `authorize` and `execute` must take explicit capability parameters (`cap auth: Auth`, `cap journal: Journal, cap clock: Clock`) per `R56`/`R77` instead of Proposal A's banned signature `with`. |
| **9c `FrameParser`** | `checksum`, `be16`, `parse_frame`, `parse_all`, `payload_bytes` | **FAIL unless 4 fixes are applied:** (1) `parse_all`'s `while` loop is missing `invariant out.count <= FRAMES_MAX;` (`R42`), without which `out.items[out.count] = f` and exit invariant check fail; (2) `parse_all` mutates `out` before failing on later frames, so it **must** write an explicit post-state `ensures err out.count <= FRAMES_MAX && forall k in 0..out.count: out.items[k].next <= src.len;` to override the false default `out == old(out)` frame; (3) `R66` makes `usize` 64-bit while `at`/`lo`/`hi`/`len` in Proposal A are `u32` — under the ban on implicit numeric conversions, mixing `src.len` (`usize`) with `at` (`u32`) fails typechecking unless `FrameParser` uses `usize` (or `u32` via explicit `.len` rule); (4) `payload_bytes` requires §6.5 (`R28`) to assume **deep element invariants** (`frames.items[k].body.lo <= hi` and `hi - lo <= PAYLOAD_MAX`) when indexing an `in` parameter. |

---

## 2. Memory, Ownership, Exclusivity & Stack-Safety Audit

1. **Enclosing Invariant Bypass via `pub` Projections (`R61` + `R29`):**
   - `R61` introduces projections `-> inout V from self` used via `with inout v = s.proj() { ... }`.
   - `R29` says an `inout` sub-place of an invariant-bearing aggregate is allowed only in the defining module.
   - **Loophole:** If a struct `S` with an `invariant` exposes a `pub fn proj(inout self) -> inout Field from self`, a foreign module can mutate `S`'s field inside `with inout v = s.proj() { ... }` and violate `S`'s invariant without seeing `S`'s private fields or invariant!
2. **Read/Write Aliasing & Invariant Corruption in `spawn` (`§1.7` Override of Audit 07 #4):**
   - `§1.7` overrides Audit 07 #4 to allow `in` and disjoint `inout` arguments in `spawn`.
   - **Loophole A (Debug/Large-Struct `in` By-Reference Race):** Under `R48`, large `in` aggregates and `[T]` slices are passed by read-only pointer. If `spawn job1(s)` (by `in` reference) and `spawn job2(inout s.field)` run in the same `scope`, `job1` and `job2` race on `s.field` unless `inout s.field` conflicts with `in s`!
   - **Loophole B (Cross-Field Invariant Tearing Across Sibling Jobs):** If `s: S` has `invariant s.a <= s.b;` and a scope spawns `job1(inout s.a)` and `job2(inout s.b)`, `job1` can fail/roll back `s.a` while `job2` commits `s.b`, leaving `s` with a broken invariant at `join`. Disjoint-field `inout` borrows across sibling `spawn` jobs must be banned when the enclosing root `s` has a `struct invariant`.
3. **64 KiB Stack Budget (`R67`) vs. `genesis` Local Array + Runtime `old(self)` Snapshots (`R23`):**
   - In Showcase 9b, `genesis` allocates `var accounts = [Account { ... }; 1024]` (16 KiB) and ends with `Ledger { accounts }` (16 KiB). Without guaranteed single-binding NRVO into the caller's result slot, `genesis` uses 32 KiB and copies 16 KiB; for a 64 KiB `RingBuf[u8, 65536]`, `sizeof(RingBuf)` is `65536 + 8 = 65,544 B > value_stack_max (64 KiB)`.
   - Worse, if runtime contract checking (`R23`) snapshots `old(self)` or `old(l)` as a whole value on the machine stack, a 48 KiB struct takes 96 KiB of stack frame in debug/sim builds and overflows `value_stack_max`.

---

## 3. Capabilities, Structured Concurrency & `--sim --seed` Determinism Audit

1. **Job-Local Traps in `--sim` (`R79`) vs. Unconsumed Linear Results (`R69`):**
   - `R79` states: *"the `join` block consumes every result. Traps are job-local in simulation."*
   - Because traps are defects (not `T ! E` values, per `§1.4`), a job that traps in `--sim` never produces a return value for its binding in `join { ... }`. If the runtime skipped `join`, any `linear` value returned by a sibling job (or held by the trapping job) would leak or trigger a false linearity failure.
2. **Non-Blocking `Spsc` (`R80`) Buffering Linear Values:**
   - `R80` admits `Spsc[T, const N]` queues with linear endpoints `Tx` and `Rx`.
   - If `T` is itself a `linear struct` (e.g., `Grant`), closing `Tx` and `Rx` while items remain in the ring buffer silently drops those `linear` items without consumption.
3. **Capability Bundles (`R56`) vs. Root-Level Exclusivity (`R78`):**
   - `R56` defines capability bundles as caps with sub-cap fields (`app.net`, `app.clock`), while `R78` says *"Each cap root is lent at most once at a time."*
   - If exclusivity is checked only at the root `app` rather than path-sensitively (`app.net` vs. `app.clock`), a bundle cannot lend `cap app.net` and `cap app.clock` to two parameters or two spawned jobs—defeating `R56`. Conversely, the runtime manifest checker (`R78`) must check disjointness across all **leaf** grants inside bundles.
4. **Canonical Float Mode (`R82` & `§1.7`) Cross-CPU Divergence (`x86_64` vs. `ARM64`):**
   - Pinning NaN payloads and banning FMA/reassociation/libm is necessary but insufficient for bit-identical `--sim --seed` across `x86_64` and `ARM64`:
     - Float-to-int casts (`i64(f)`, `u32(f)`) on NaN or out-of-range values yield `0x8000000000000000` on `x86_64` (`cvttsd2si`) vs. saturated `MIN`/`MAX` on `ARM64` (`fcvtzs`).
     - Hardware `min`/`max` instructions disagree on `min(-0.0, +0.0)` and `1.0 / (-0.0)` vs. `1.0 / (+0.0)` exposes signed zero unless specified.

---

## 4. Agent Ergonomics & Token Economy Audit

- **Showcase 9b (`Ledger`) Token Bloat:** Using `R39`'s `@sum` and `R55`'s enum spread (`pub enum ExecErr { ..TransferErr, JournalFull }`) cuts `Ledger` by ~260 tokens (eliminating `ghost fn sum`, `lemma sum_update`, and `ghost let before`/`mid`).
- **Showcase 9a (`RingBuf`) Failure-Frame Redundancy:** With the `old(...)`-aware default failure frame (`R32`/`R58`), `RingBuf.push` and `pop` only need `ensures err old(self.count) == N;` and `ensures err old(self.count) == 0;` (omitting `&& self == old(self)`).
- **Operator Spelling Consistency in Showcase 9c (`checksum`):** Proposal A used `acc +% b`, whereas `R25` names `@wrap_shl`. §§2.2, 3.4, 4.2, and Showcase 9c must use one canonical wrapping syntax (`+%`/`-%`/`*%` or `@wrap_add(acc, b)`).

---

## 5. Numbered List of Concrete BLOCKERS vs. PASS Confirmations

### BLOCKERS (Must Fix Right Now Before Spec Swarm Runs)

1. **[BLOCKER-1] Physical File Truncation at Line 272 (`specs/CONSTITUTION.md:272`):**
   - **Defect:** `specs/CONSTITUTION.md` ends mid-line at `| 48 | lemma | specification | L`. Keywords #49–50 and all of §§2.2–9 are missing on disk.
   - **Exact Fix:** Complete `specs/CONSTITUTION.md` through §9 (incorporating Blockers 2–14 below) and verify on disk that the file ends after Showcase 9c and the conformance gate table.

2. **[BLOCKER-2] Default Failure Frame (`R32`/`R58`) vs. `old(...)` in `RingBuf` and Partial Mutation in `FrameParser`:**
   - **Defect:** Mentioning `old(self.count)` in `ensures err old(self.count) == N;` must not disable the default `self == old(self)` frame; meanwhile, omitting `ensures err` on `parse_all` injects a false `out == old(out)` obligation.
   - **Exact Fix:** In §6.1, specify: *"For every `inout` parameter `x`, the verifier implicitly conjoins `ensures err x == old(x)` unless `x` (or a projection of `x`) appears **outside `old(...)`** in an `ensures err` clause."* In §9c `parse_all`, add `ensures err out.count <= FRAMES_MAX && forall k in 0..out.count: out.items[k].next <= src.len;`.

3. **[BLOCKER-3] `@sum` / `@count` Field-Projection Form & Point-Update Axiom (`R39`, §6.3, §9b `Ledger`):**
   - **Defect:** `Ledger.accounts` is `[Account; 1024]`, not `[u64; 1024]`, and closures are banned.
   - **Exact Fix:** Define `@sum(i in lo..hi: expr)` and `@count(i in lo..hi: pred)` as built-in spec forms in §2.2/§3.4/§6.3, with certified point-update axioms for `arr[k] = v` and `arr[k].field = v` (plus frame preservation when a disjoint field `arr[k].other` is written). Use `@sum(i in 0..ACCOUNTS_MAX: l.accounts[i].balance)` in §9b `Ledger`.

4. **[BLOCKER-4] Showcase 9c `FrameParser` Missing Loop Invariant, Deep Element Invariants & `usize`/`u32` Type Mismatch (`R42`, `R28`, `R66`):**
   - **Defect:** `parse_all` lacks `invariant out.count <= FRAMES_MAX;`; `payload_bytes` needs deep element invariants of `frames.items[k]`; and `R66` makes `usize` 64-bit while Proposal A's `FrameParser` mixes `src.len` with `u32` without casts.
   - **Exact Fix:** (a) Add `invariant out.count <= FRAMES_MAX;` to `parse_all` in §9c; (b) in §6.5 (`R28`), mandate that type invariants of array/slice elements are assumed on read from `in`/`inout` parameters and asserted on indexed write `arr[i] = v`; (c) in §9c, either type offsets/lengths as `usize` (with `HEADER_LEN: usize = 4`, `PAYLOAD_MAX: usize = 1024`, `FRAMES_MAX: usize = 256`) or explicitly define `u32` slice indexing/length rules in §4.1–4.2.

5. **[BLOCKER-5] Showcase 9a `RingBuf` Overflow VCs & Left-to-Right Clause Well-Formedness (`R24`, §6.1, §9a):**
   - **Defect:** `self.head + i` in `slot` overflows `u32` unless `N <= 1_048_576` is in scope from `const N: Cap`, and `self.at(self.count - 1)` in `push` underflows `u32` unless prior `ensures` clauses are assumed left-to-right.
   - **Exact Fix:** Define `pub type Cap = u32 where self > 0 && self <= 1_048_576;` in §9a; state in §4.4/§6.5 that refinement predicates on `const N: Type` parameters are assumed in scope; and state in §6.1 that `requires` and `ensures` clauses check well-formedness sequentially left-to-right (each clause may assume earlier clauses of the same kind).

6. **[BLOCKER-6] `decreases`-Only `while` Fuel (`R33`/`R65`) vs. Ghost Non-Interference (`R27`):**
   - **Defect:** Deriving runtime loop fuel from a `decreases` measure that references `ghost` state violates `R27`, and unproved `int` measures can be negative at runtime.
   - **Exact Fix:** In §4.6, require that a `while` loop omitting `bound n` have an **executable (non-ghost)** `decreases m` expression (`G005` if `m` touches ghost state), evaluated once at loop entry in widened exact arithmetic as `fuel = max(0, m)` (trapping at the guard if `m <= 0` while the guard holds).

7. **[BLOCKER-7] Bitwise-to-LIA Disjoint Packing Side Condition & Signed `>>` (`R25`, `R26`, `R44`):**
   - **Defect:** Rewriting `(a << k) | b` to `a * 2^k + b` is unsound without proving `0 <= b < 2^k`, and signed `>>` rounds toward $-\infty$ (unlike truncating `/`).
   - **Exact Fix:** In §6.2, require the range VC `0 <= b < 2^k` and unsigned operand types before normalizing `(a << k) | b` to `a * 2^k + b`, and restrict automatic shift/mask LIA normalization to unsigned integers (`u8`–`u64`, `usize`).

8. **[BLOCKER-8] Enclosing Struct Invariant Bypass via `pub` `inout` Projections (`R29`, `R61`):**
   - **Defect:** A `pub` projection returning `-> inout Field from self` lets external modules mutate a field of an invariant-bearing struct without a restoration VC.
   - **Exact Fix:** In §5.4–5.5, forbid `pub` `inout` projections on structs that declare an `invariant` (only package-private `inout` projections are allowed, with the parent struct's invariant asserted at the closing `}` of the `with inout` block while the parent root remains completely frozen inside the block).

9. **[BLOCKER-9] `spawn` Borrow Rules (`§1.7` Override) — `in` vs. `inout` Aliasing & Cross-Job Invariant Tearing:**
   - **Defect:** Passing `s` by `in` (pointer-backed for large types/slices) to one `spawn` and `inout s.field` to a sibling `spawn` causes a data race; splitting `inout s.a` and `inout s.b` across sibling `spawn`s when `s` has a `struct invariant` tears `s`'s invariant if one job fails.
   - **Exact Fix:** In §5.3 and §7.3, state that an `inout` loan on any path of root `r` conflicts with every other `in`, `inout`, or `from r` view loan on any overlapping path of `r`, and sibling `spawn` jobs may borrow disjoint fields `inout r.f1` and `inout r.f2` **only if `r` has no `struct invariant`**.

10. **[BLOCKER-10] 64 KiB Stack Budget (`R67`) vs. Return-Slot NRVO & Runtime `old(...)` Snapshots (`R23`):**
    - **Defect:** Constructing `var accounts` (16 KiB) then returning `Ledger { accounts }` doubles frame usage without NRVO, and snapshotting whole aggregates for `old(self)` on the call stack overflows `value_stack_max = 64 KiB`.
    - **Exact Fix:** In §5.2, mandate single-binding NRVO into the caller's result slot (and size `RingBuf` stack tests to `<= 32 KiB`, using `alloc.make(...)` above 64 KiB). In §6.2, mandate that runtime `old(e)` snapshots only scalar/projected sub-expressions `e` (or uses a separate debug/sim verification scratch arena, never the execution stack).

11. **[BLOCKER-11] Job-Local Traps in `--sim` (`R79`) vs. Linear Value Cleanup (`R69`):**
    - **Defect:** A trapping job in `--sim` produces no return value for `join`, leaving sibling linear results unconsumed.
    - **Exact Fix:** In §7.3, specify that when a spawned job traps in `--sim`, the scheduler runs remaining sibling jobs to completion for trace visibility, then the simulator host model reclaims simulated resources of that `scope` and terminates the test run with `simulation_trap(job_ordinal, span)` without entering `join`.

12. **[BLOCKER-12] `Spsc` Queue (`R80`) Dropping Buffered `linear` Values on Close:**
    - **Defect:** Closing an `Spsc[T, const N]` while elements remain buffered silently drops `T`, breaking linearity if `T` is `linear`.
    - **Exact Fix:** In §7.4, forbid `linear` element types `T` in `Spsc[T, const N]` (`K012: Spsc element type must not be linear`), and allow `Tx`/`Rx` endpoints to be passed `inout` to the two `spawn` jobs so the parent closes them after `join`.

13. **[BLOCKER-13] Capability Bundle Path-Sensitive Exclusivity (`R56` vs. `R78`):**
    - **Defect:** Checking capability exclusivity only at the bundle root (`R78`) prevents passing `cap app.net` and `cap app.clock` simultaneously (`R56`).
    - **Exact Fix:** In §7.2, define capability exclusivity over **capability paths** (`cap b.f1` and `cap b.f2` are disjoint for `f1 != f2`; `cap b` conflicts with `cap b.f`), and require the runtime manifest checker to verify pairwise disjointness across all leaf grants.

14. **[BLOCKER-14] Canonical Float Mode (`R82` & `§1.7`) Cross-Architecture Determinism (`x86_64` vs. `ARM64`):**
    - **Defect:** Float-to-int casts on NaN/out-of-range and `min(-0.0, +0.0)` diverge in hardware between `x86_64` and `ARM64`.
    - **Exact Fix:** In §4.3, require checked float-to-integer conversions `T(f)` (trapping on `NaN` or truncated value outside `[T.MIN, T.MAX]`), deterministic `-0.0 < +0.0` ordering in `f32.min`/`f32.max`, and startup/host-boundary pinning of round-to-nearest-even with subnormals enabled (`FTZ=0, DAZ=0`).

---

### PASS Confirmations (Verified Sound in Part 1 Ledger)

1. **[PASS-1] Ban on `assume` and Closed-Graph Proof Erasure (`R21`, `R37`, `R49`, `R73`):** Default release keeps all runtime checks; checks are erased only under `bl build --release --verified` when the entire transitive obligation graph is certified.
2. **[PASS-2] Content-Addressed Proof Cache Key (`R22`):** Hashing unfolded pure/ghost/lemma bodies, contracts, law projections, layouts, arithmetic mode, and encoder/checker versions closes Audit 01's stale-cache hole (S2).
3. **[PASS-3] Ghost Non-Interference & Witness-Free Trait Impls (`R27`, `R34`, `R35`):** Banning closures/function values, requiring witness-free trait impl bodies (`W-FREE`), and banning float `Eq`/`Ord` derives closes indirect-recursion and false-law holes (S14, S15).
4. **[PASS-4] Left-to-Right Place Index Freezing & Mode Invariance (`R29`, `R30`):** Evaluating place indices once left-to-right while protecting earlier loans and requiring exact type match on `inout` (including nominal refinements) closes S9 and S10.
5. **[PASS-5] Deterministic Scheduler & Split RNG Streams (`R79`, `R81`):** Static 1–64 `spawn` lists, no cancellation edges, `(virtual_time, spawn_ordinal)` total ordering, and SplitMix64 streams keyed by `(seed, test_id, spawn_ordinal, cap_ordinal, stream_kind)` close the schedule and RNG coupling leaks from Audit 07.