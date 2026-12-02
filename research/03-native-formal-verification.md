# Research 03: Native Formal Verification

> Wave 1 / Track 3. Scope: how BiggerLang can make verification a default compiler pass that takes milliseconds per function, instead of a separate tool that only specialists use. Prior art surveyed: Dafny, Verus, Creusot, Prusti, Kani, F*, Lean 4, Liquid Haskell, SPARK Ada, Why3, Stainless, Boogie, Z3, CVC5 and Bitwuzla.

## 0. Bottom Line

Verification is painful mostly because of the *source language*, not the solver. When a language allows shared mutable aliasing, unrestricted quantifiers, mixed int/bitvector arithmetic and impure specs, every function's verification condition (VC) becomes an undecidable, heap-shaped puzzle. BiggerLang should remove those sources at the language level:
- value semantics with exclusive `inout` access;
- pure-by-default functions;
- a decidable spec core;
- mandatory loop bounds.

With those in place, most code verifies with no annotations beyond contracts (Tier 0/1). The rare hard case moves to explicit `lemma` code (Tier 2). Each VC is content-hashed, so re-verifying after an edit only checks what changed.

## 1. Prior-Art Survey (what to steal, what to avoid)

| System | Core mechanism | Steal | Avoid |
|---|---|---|---|
| **Dafny** | Imperative + functional code → Boogie → Z3. Dynamic frames (`reads`/`modifies`). | Unified code+spec syntax, `ghost`, `decreases` inference, `{:isolate_assertions}` VC splitting | Heap framing boilerplate. Brittleness under unrelated edits. Fuel and `{:opaque}`/`reveal` tuning |
| **Verus** | Rust; `spec`/`proof`/`exec` modes; Z3 with pruned per-module context | Ownership removes heap framing. Nonlinear arithmetic off by default (`by(nonlinear_arith)`). `by(bit_vector)` isolation. Mode separation | `#![trigger]` hand-tuning. Rust lifetime noise. Proof-to-code ratios that are often several to one |
| **Creusot** | Rust → Why3/Coma; prophecies for `&mut` (RustHorn) | Prophecy encoding (`^x` = final value) gives framing-free `&mut` | Exposing prophecies to users. Why3 session overhead |
| **Prusti** | Rust → Viper (permission logic, symbolic execution) | Uses the type checker's ownership facts to build permissions automatically | Separation-logic engine cost. Slow on large functions |
| **Kani** | Bounded model checking of Rust MIR via CBMC/SAT | Concrete counterexample traces. Harness-as-test. Bit-precise semantics | Bounded only (`#[kani::unwind]`). Explodes on deep loops |
| **F\*** | Dependent types + effects; SMT + Meta-F* tactics; Low* → C | Effect-indexed specs. Tactics as a fallback when SMT fails | `--z3rlimit`/fuel/ifuel tuning. Sensitivity to Z3 version. Steep learning curve |
| **Lean 4** | Dependent type theory, small kernel, tactics | `omega`, `decide`, `simp`, `bv_decide` (SAT + LRAT-checked certificate), `grind` | Fully interactive proofs as the default path |
| **Liquid Haskell** | Refinement types; decidable EUF+LIA; Horn-clause inference | Refinements on types, inferred invariants (predicate abstraction), PLE (proof by logical evaluation) | Inference timeouts on complex qualifiers. Error messages tied to the SMT layer |
| **SPARK Ada** | GNATprove → Why3 → CVC5/Z3/Alt-Ergo/COLIBRI; no unrestricted aliasing | Stone/Bronze/Silver/Gold/Platinum adoption levels. Automatic proof of absence of runtime errors. Flow analysis | Ada verbosity. Pointer ownership arrived late |
| **Why3** | WhyML IVL, multi-prover, transformations, proof sessions | Prover portfolio. Goal splitting. Replayable sessions | Session files as an artifact users must maintain |
| **Stainless** | Pure Scala subset → Inox → Z3/CVC/Princess | Measure inference. Counterexamples on ADTs. Pure functions used directly in specs | Restricted to a pure subset. JVM startup latency |
| **Boogie** | IVL → weakest-precondition VCs → Z3 | Passive form + efficient WP. Per-assertion VC splitting. Parallel `/vcsCores` | Hand-written Boogie. Quantified heap axioms |
| **Z3 / CVC5 / Bitwuzla** | CDCL(T); E-matching/MBQI; nlsat; bit-blasting + abstraction | Z3 `rlimit` (deterministic budget). CVC5 proofs (Alethe/LFSC), finite model finding, enumerative instantiation. Bitwuzla for BV/FP | Wall-clock timeouts. Relying on one solver's heuristics |

## 2. The Six Root Causes of Verification Pain

1. **Aliasing and heap framing.** If `a` and `b` may alias, every write may invalidate every fact. Dafny needs `modifies`/`reads`/`fresh` clauses. Viper/Prusti and VeriFast need permissions (`acc(x.f)`) or separation-logic predicates with fold/unfold ghost steps. Framing lemmas grow superlinearly with the number of heap objects. This is the biggest source of annotation burden in imperative verification.
2. **Unrestricted quantifiers, matching loops and unstable triggers.** E-matching instantiates `forall` only through triggers.
   - A trigger like `f(x)` in a rule that produces `f(g(x))` gives a matching loop.
   - A missing trigger gives an UNKNOWN result.
   - Automatic trigger choice depends on term shape, so renaming a variable or reordering axioms can flip the outcome. The Mariposa study (FMCAD 2023) measured this instability across seeds and syntactic mutations on Dafny/F*/Verus benchmarks.
3. **Nonlinear arithmetic and int/BV mixing.** Nonlinear integer arithmetic (NIA) is undecidable, and Z3's nlsat-based heuristics are unpredictable. Fixed-width machine integers modeled as bitvectors make linear facts expensive (bit-blasting a 64-bit `*` is huge). Modeled as `int` with range guards, bitwise ops (`&`, `>>`, `^`) need `bv2int`/`int2bv` bridges that solvers handle poorly.
4. **Slow monolithic VCs and solver timeouts.** Whole-method or whole-module VCs pull in every axiom and callee body (transitive "reveal"). Wall-clock timeouts make CI nondeterministic. One failing assert stalls the batch, and any edit re-verifies everything downstream.
5. **Cryptic UNSAT/UNKNOWN diagnostics.** "Assertion might not hold" or "timed out" carries no witness, no trace and no cause classification (quantifier saturation, nonlinear arithmetic, missing invariant). Models come back as SMT-level terms (`T@U!val!3`, array lambdas) rather than source values. Vacuous specs (`requires false`) pass silently.
6. **Proof boilerplate outweighing code.** Large verified systems report proof:code ratios from roughly 3–10:1 (SMT-based: IronFleet, Verus systems) up to about 20:1 (seL4 in Isabelle). Most of that is plumbing: frame lemmas, trigger hints, fuel tweaks, sequence/heap conversion lemmas, and invariants restating type facts. Little of it is algorithmic insight.

## 3. Language-Level Design Choices That Make Verification Natively Easy

### 3.1 Eliminate shared mutable aliasing → automatic framing
- **Mutable value semantics** (as in Hylo/Val and Swift's law of exclusivity): values are copied (copy-on-write or move) by default. Mutation goes only through an exclusive `inout` parameter or a local binding. Two live mutable paths to the same storage cannot exist. This is enforced at type-check time with second-class references: no stored references, no lifetimes.
- **The frame is the signature.** `fn f(inout a: Buf, b: Buf)` can modify only `a`. Everything else is unchanged *by construction*. The VC encodes `a` as a pair `a_old → a_new` (functional update, as in RustHorn/Creusot prophecies, but the prophecy stays hidden). There is no heap, no `modifies`, and no separation logic.
- **Coverage.** Structs, arrays, slices, maps and ADTs are SMT datatypes, arrays or sequences, which covers roughly 95% of application and systems code. Escape hatch: an `unsafe`/`extern` region module with an explicit permission-based spec (Viper-style). It is quarantined behind a capability and verified at Tier 2 or trusted.
- **Concurrency.** Structured concurrency moves values by ownership transfer, so there is no shared-memory interference to frame. Shared state lives behind a capability-typed actor or lock whose invariant is checked at acquire and release.

### 3.2 Pure-by-default functions → specs reuse code
- Functions without effect capabilities (`IO`, `Alloc`, `Clock`, `Rng`) are pure and total, guaranteed by `decreases` plus bounded loops. Any pure function can appear directly in `requires`/`ensures` and is encoded as an SMT-LIB `define-fun-rec` with fuel 1 plus the function's own `ensures` clause as its axiom. There is no duplicate `spec fn` / `exec fn` pair (unlike Verus).
- **Opaque by default across modules, transparent within a module.** Callers see only the contract. This keeps VC size proportional to the function, not to the call graph.

### 3.3 Decidable specification fragment (the "green zone")
- **Core logic:** QF_UFLIA + QF_BV + algebraic datatypes + arrays/sequences. Every query is decidable with predictable cost.
- **Bounded quantifiers only:** `all i in 0..n: p(i)` / `any i in 0..s.len: p(i)`, syntactically restricted to the **array property fragment** (Bradley–Manna–Sipma 2006). Index guards must be linear. Array reads indexed only by the bound variable (plus a constant). No nested quantifier alternation. This fragment is decidable via finite instantiation. The compiler emits the instantiation set itself, so users write no triggers and there are no matching loops.
- **Arithmetic discipline:**
  - Spec-level integers are mathematical `int`.
  - Runtime `u8..u64`/`i8..i64` are encoded as `int` plus range facts. Every `+ - *` generates an overflow obligation (as SPARK's runtime-error checks do). Explicit `+%`/`*%` mean wrapping arithmetic, encoded mod 2^w.
  - Bitwise ops are legal only inside `by bits { }`, which switches that obligation to QF_BV (Bitwuzla). Mixing int and BV in one goal is a compile error.
  - Nonlinear terms (`x*y` with both operands symbolic) are rejected in specs unless placed in `by nonlinear { }`, which runs Z3 nlsat or CVC5 with a tight budget, or `lemma` code.
- **Escape hatch:** anything outside the green zone (unbounded `forall`, induction, nonlinear facts) must be stated as a `lemma` and *called* (instantiated explicitly), as with Verus/Dafny lemma calls. Undecidability is therefore always visible in the source, never hidden in a solver heuristic.

### 3.4 TigerStyle synergy: bounded loops give termination and bounds almost for free
- Every loop is `for i in lo..hi` or `while cond bound N`. Termination is immediate, and the bound gives a ranking function (`decreases hi - i`) automatically.
- Index-safety VCs (`0 <= i < a.len`) follow from the loop range in about 90% of cases with no invariant at all.
- **Invariant inference** (Tier 0): range facts, unmodified-variable facts (free under value semantics), `a.len` preservation, and a cheap abstract-interpretation pass (intervals/octagons plus Liquid-style predicate abstraction over qualifiers mined from `requires`/`ensures`). Users write an `invariant` only for functional facts such as "prefix is sorted".
- TigerStyle paired assertions (`assert` at producer and consumer) become proof goals and free hypotheses: a proven `assert` is cached as a lemma for later code.
- `decreases` is required only for recursion. A default lexicographic measure over ADT size and arguments (Stainless-style) is inferred.

### 3.5 Four orthogonal spec constructs (one canonical form each)
| Construct | Use | Runtime cost |
|---|---|---|
| `type Port = u16 where self > 0` | Refinement type: the invariant holds at every construction point; it is assumed on use and checked on narrowing casts | Zero (checked statically; `Port.try(x)` emits one runtime check) |
| `requires` / `ensures` | Function contract: caller obligation and callee guarantee. `old(x)` refers to the entry value of an `inout` parameter | Zero |
| `invariant` | Loop invariant, or a struct/type invariant checked at mutation-scope exit | Zero |
| `ghost let` / `ghost` fields / `lemma fn` | Proof-only state and functions, erased by the compiler; mode checking forbids ghost→exec data flow | Zero |

### 3.6 Modular, content-hashed VCs → instant incremental verification
- One VC per function, split per assertion when large (Boogie/Dafny isolation).
- **VC key** = hash of: normalized verification IR of the body + contract hashes of callees (not their bodies) + the function's own contract + the solver triple (name, version, options) + the logic fragment.
- Editing a body re-verifies only that function. Editing a contract invalidates direct callers only.
- The cache is shareable across machines (local plus remote store, keyed by the hash only). This turns "verify the whole project" into "verify what changed", which typically means fewer than 10 functions per edit.

## 4. Counterexample UX for Humans and LLM Agents

**Principles:**
1. Every failure carries a *concrete witness*: input values reconstructed from the SMT model into source-level types (structs, enums, slices printed as literals).
2. The *exact violated clause span* is reported, not just the function.
3. A *minimal failing trace* lists only the statements on the path, with the values of relevant variables at each step.
4. *Model minimization*: iterated SMT queries shrink integers toward 0 and slice lengths toward the minimum, so witnesses read like small unit tests.
5. *Cause classification* separates `counterexample` (SAT: a real bug or a missing `requires`) from `unknown` with a reason (`budget`, `nonlinear`, `lemma-needed`, `incomplete-quantifier`). An UNKNOWN in the green zone is a compiler bug by construction.
6. *Vacuity and dead-spec checks*: an unsat core over the hypotheses detects `requires` sets that contradict each other and unreachable `ensures`.
7. *Replay*: `bl verify --emit-test` writes the witness as a deterministic test (as Kani's concrete playback does), so the counterexample runs under the debugger and the simulation harness.

**Structured diagnostic (JSON Lines, stable schema, one object per failure):**
```json
{"kind":"verify.counterexample","fn":"buf::push","clause":"ensures","span":"src/buf.bl:14:5-14:38",
 "text":"self.len == old(self.len) + 1","tier":1,"solver":"z3-4.13","rlimit_used":18342,
 "witness":{"self":{"len":4,"cap":4,"data":[0,0,0,0]},"x":7},
 "trace":[{"line":16,"stmt":"if self.len == self.cap","vals":{"self.len":4,"self.cap":4}},
          {"line":17,"stmt":"return","vals":{}}],
 "hint":{"category":"missing_precondition","suggest":"requires self.len < self.cap",
         "alt":"handle full buffer branch to satisfy ensures"},
 "cache_key":"vc:9f2c…"}
```

- Hints come from deterministic templates: weakest-precondition differences, clauses that appear in the unsat core but are missing from the caller, and loop facts that were not preserved. Generated `suggest` text must type-check before it is emitted.
- An agent sees the clause, the witness, the trace and the candidate fix in one object, so it can usually repair the proof in one iteration. Human output renders the same data as a rustc-style annotated snippet.
- Unstable proofs are caught by an optional `--stability N` flag. It re-runs the proof under N random seeds and shuffled hypotheses (as Mariposa does) and flags proofs that pass under some seeds and fail under others.

## 5. Recommended BiggerLang Surface Syntax

```bl
type Index(n: usize) = usize where self < n

fn binary_search(s: []i32, key: i32) -> ?usize
    requires all i in 1..s.len: s[i-1] <= s[i]
    ensures  result is some(k) => s[k] == key
    ensures  result is none    => all i in 0..s.len: s[i] != key
{
    var lo: usize = 0; var hi: usize = s.len
    while lo < hi bound s.len            // bound gives termination + decreases(hi - lo)
        invariant lo <= hi && hi <= s.len
        invariant all i in 0..lo:     s[i] < key
        invariant all i in hi..s.len: s[i] > key
    {
        let mid = lo + (hi - lo) / 2      // overflow VC discharged automatically
        if s[mid] == key { return some(mid) }
        if s[mid] < key { lo = mid + 1 } else { hi = mid }
    }
    return none
}

fn push(inout b: Buf, x: u8) ensures b.len == old(b.len) + 1  requires b.len < b.cap
{ b.data[b.len] = x; b.len += 1 }        // frame: only b changes, nothing else to state

lemma sum_bound(s: []u32) ensures sum(s) <= s.len * u32.MAX decreases s.len
{ if s.len > 0 { sum_bound(s[1..]) } }    // Tier 2: explicit induction, called where needed

fn mix(x: u32) -> u32 ensures result & 1 == 0 by bits { (x << 1) ^ (x & 0xFFFF_FFFE) & ~1 }
```

**Keywords** (single canonical form, LL(1)-friendly): `requires ensures invariant decreases bound ghost lemma assert assume(trusted, audited) by bits | by nonlinear | by lemma_name(args) old result all any`.

## 6. Proof Tiers (adoption ladder, modeled on SPARK's levels)

| Tier | What is proven | User writes | Engine | Budget target |
|---|---|---|---|---|
| **0: Automatic** | Type safety, refinement narrowing, array bounds, overflow, division by zero, unwrapping `?T`, termination of bounded loops, exhaustive match | Nothing (refinement types optional) | Type checker + interval/predicate abstraction + QF_LIA fast path (simplex only) | <5 ms/fn, always on |
| **1: Contracts** | Functional correctness within the decidable fragment | `requires`/`ensures`/`invariant`, bounded quantifiers | Per-function SMT VC (QF_UFLIA+ADT+arrays; QF_BV inside `by bits`) | Median <50 ms, p99 <500 ms, deterministic rlimit |
| **2: Ghost proofs** | Induction, unbounded properties, nonlinear facts, protocol refinement | `lemma`, `ghost` state, `by nonlinear`, `calc` chains | SMT with explicit lemma instantiation; optional tactic/certificate export (Lean 4 / LRAT) | Opt-in per module, cached |

Policy: `@verify(tier=1)` at module level. CI fails on regressions within the declared tier. `assume` is a trusted, greppable construct that `bl audit` counts.

## 7. Solver Backend Architecture

```
AST → typed IR → Verification IR (SSA, passive form, inout as old/new pairs, ghost kept)
     → Tier-0 abstract interpreter (discharges ~70–90% of obligations, emits facts)
     → VC generator (WP over passive form, per-assert split, array-property instantiation)
     → Fragment classifier {LIA | UFLIA+ADT | BV | NIA | quantified-lemma}
     → Content-hash cache lookup (local + remote) ──hit──▶ done
     → Portfolio scheduler: LIA/ADT→Z3 & CVC5 race; BV→Bitwuzla (Z3 fallback);
                            NIA→Z3 nlsat & CVC5 with tight rlimit
     → SAT: model → source-type reconstruction → minimizer → JSON diagnostic + replay test
     → UNSAT: optional core (vacuity, unused-hypothesis lint) + optional proof cert (CVC5 Alethe)
     → UNKNOWN: classify; in the green zone, retry other solver, then report "lemma-needed"
```

- **Determinism:** use resource limits (Z3 `rlimit`, CVC5 `--rlimit`), never wall-clock time. Pin solver versions in the lockfile. Hypothesis order is canonical (sorted by hash) to reduce Mariposa-style instability.
- **Parallelism:** the VCs of all functions are independent (modular), so verification scales across cores. Run it as a background daemon behind the language server, verifying on save.
- **Bounded-model-checking fallback:** for UNKNOWN goals or `extern`/unsafe regions, an optional Kani/CBMC-style unrolling to depth k produces concrete counterexamples, even though it gives no proof.
- **Trusted computing base:** the VC generator plus the solver. A later step is to certify the VC generator against a formal semantics and to check solver certificates (CVC5 Alethe/LFSC, LRAT for BV) in a small checker.

## 8. Risks and Open Questions for Wave 2

- **Value-semantics escape hatch:** graph structures (arenas with indices, intrusive lists) need an index-based idiom with refinement-typed handles (`Index(n)`). Wave 2 must decide whether arena handles stay framing-free, for example through generational-index invariants.
- **Array property fragment expressiveness:** permutation and multiset facts (`sort` ensures a permutation) fall outside it. Proposal: built-in `multiset(s)` with a decidable bag theory (CVC5 supports bags). Otherwise these must be handled by Tier-2 lemmas.
- **Copy cost of value semantics:** this needs copy-on-write or in-place `inout` lowering. It is a performance question, not a soundness one, but it interacts with TigerStyle's "no hidden allocation" rule.
- **Inference transparency:** inferred invariants must be printable (`bl verify --explain`) so agents and humans can see which facts were assumed.
- **Solver dependency:** Z3, CVC5 and Bitwuzla are all permissively licensed (MIT/BSD-style), but they add native build dependencies. A pure-LIA fast path in-tree keeps Tier 0 free of them.