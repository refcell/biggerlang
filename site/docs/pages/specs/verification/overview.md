---
title: Verification Overview
description: How BiggerLang proves programs correct — proof tiers, the ban on assume, runtime contract checks, the VC cache, and certified check erasure.
---

# Verification Overview

BiggerLang verifies programs as part of the language itself. Contracts, invariants, ghost state and lemmas are part of the grammar. The verifier turns them into verification conditions (VCs) over a decidable core. Every VC gets one of three verdicts: `proved`, `refuted` with a counterexample, or `unproved`. The core is **sound but may be incomplete**. A `proved` verdict is always trustworthy. An `unproved` verdict means the solver could not settle the VC, not that the program is wrong.

This section is normative. The rest of the verification spec builds on it:

- [Contracts](/specs/verification/contracts): clauses, `old`, failure frames, invariants and ghost code.
- [SMT Core](/specs/verification/smt-core): arithmetic, encodings, reducers, quantifiers and fuel.
- [Diagnostics](/specs/verification/diagnostics): counterexample JSON and the V001–V012 reference.

## Proof tiers

| Tier | Command | Engine | Checks |
|---|---|---|---|
| **0** | `bl check` | No SMT | Types, modes, exclusivity, linearity states, literal bounds, static rules W1–W5, ghost rules G001–G006 |
| **1** | `bl verify` | Parallel, incremental SMT | One query per VC, under deterministic resource limits |
| **2** | `bl verify` | Explicit `lemma` items | Proofs the automatic core cannot find unaided |

Tier 0 is fast and syntax-directed, and it runs on every edit. Tier 1 replaces wall-clock timeouts with **deterministic resource limits**, so the same input gets the same verdict on every machine. Tier 2 is how you give the prover more: a `lemma` is an ordinary item with clauses and a ghost body, and calling it adds its `ensures` as a fact.

```bl
lemma tri_ge(n: int)
    requires n >= 0
    ensures tri(n) >= n
    decreases n
{
    if n > 0 {
        tri_ge(n - 1);
    }
}
```

## There is no `assume`

BiggerLang has **no** `assume` statement, no triggers and no unbounded quantifiers. You cannot add a fact without proving it. The only escape hatch is `@trusted`. It is allowed only in the standard library, and `bl audit` lists every use.

```bl invalid
fn unsafe_index(a: [u32], i: usize) -> u32 {
    assume i < a.len;
    a[i]
}
```

`assume` is not a keyword, so this does not parse. The way to state the fact is `requires i < a.len`, which every caller must then discharge.

## Runtime contract checks

Contracts are proved statically and can also be checked at run time.

| Build | `requires` | `ensures`, `ensures err`, invariants | Safety traps |
|---|---|---|---|
| Debug, `bl test --sim` | checked | checked | kept |
| `bl build --release` | checked | not checked | kept |
| `bl build --release --verified` | erased if certified | erased if certified | erased if certified |

A runtime check evaluates its clause in **statically widened exact arithmetic**. Interval analysis picks the width, which is at most **128 bits**, so a check computes the same mathematical `int` value the proof reasoned about. A clause that would need more than 128 bits is **proof-only**, and `bl audit` lists it. Quantifiers, reducers, and ghost functions without `@fuel` run as bounded loops.

`ensures`, `ensures err` and the invariants of `inout` parameters are checked **after** every `defer` and `errdefer` has run.

## Certified check erasure

Checks are erased **only** under `bl build --release --verified`, and **only** if the entire *closed transitive obligation graph* is certified. That graph covers every obligation the program depends on, including callee contracts, unfolded bodies and laws.

- If any obligation is uncertified, the build **fails** and lists the gaps. There is no partial erasure.
- Checks at the capability boundary are **never** erased. They guard values that come from outside the proof.
- A plain `--release` build keeps every check.

This rule closes the classic unsoundness where an unproved assumption silently removes a safety check that a release build depended on.

## VC cache keys

`bl verify` is incremental. Each VC is cached under a **content hash** of everything that can change its verdict:

1. the normalized VC;
2. every unfolded body, contract and law projection it used;
3. the relevant layouts;
4. the arithmetic mode (LIA or `@bits`);
5. the encoder, solver and checker versions and options.

Because unfolded **bodies** are part of the key, editing a function body re-checks every VC that unfolded it, even when the function's contract did not change. A cache keyed only on contracts would miss that dependency.
