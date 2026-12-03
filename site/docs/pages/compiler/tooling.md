---
title: Compiler tooling and implementation roadmap
description: The specified bl command surface, proof and audit outputs, deterministic test modes, and proposed implementation gates through v1.0.
---

# Compiler tooling and implementation roadmap

Use `bl check` to decide whether a package is statically admissible, `bl verify` to establish its proof obligations, and `bl build` to produce runnable code. These are different claims: a successful check is not a proof, and a proof of one function is not permission to erase checks throughout a program.

## Command surface

| Invocation | Contract |
|---|---|
| `bl check` | Run the solver-free frontend and Tier 0: grammar and static rules, resolution, types, literal bounds, modes, exclusivity, linearity and ghost restrictions. |
| `bl build` | Produce a runnable debug build from checked MIR using the layout-descriptor generic ABI. Do not invoke SMT. |
| `bl build --release` | Monomorphize and optimize. No check is removed on the strength of a proof-cache entry. |
| `bl build --release --verified` | Require certificates for the entire closed transitive obligation graph before certified erasure. Fail and list gaps rather than erase partially. Capability-boundary checks remain. |
| `bl verify` | Discharge verification conditions with incremental, parallel SMT; report the outcome per obligation. |
| `bl test` | Run `@test` functions. A test may have no parameters; any parameters it does declare must be capabilities. |
| `bl test --sim --seed N` | Run a deterministic simulation for one seed using modeled capabilities. |
| `bl test --sim --seeds K` | Exercise multiple seeds under the same simulation rules. |
| `bl test --sim --check` | Run each seed twice and compare trace hashes to detect nondeterminism. |
| `bl test --replay F` | Replay scheduling, RNG and fault decisions from a `.simtrace` file bit for bit. |
| `bl test --conformance` | Exercise model conformance and the [showcase gate](/specs/showcase/overview), including the designated negative cases. |
| `bl fmt` / `bl fmt --check` | Write the canonical source layout, or check for it without rewriting. |
| `bl audit` | Inventory trust, proof-only checks and explicit `expect` sites. |
| `bl doc --llm` | Emit compact API documentation: signatures, contracts, bounds and grants without implementation bodies. |
| `bl fix` | Apply actionable source repairs identified by diagnostics. A suggested repair is not a proof of the edited program. |

## Formatting is part of conformance

`bl fmt` uses four spaces, a 100-column limit and K&R braces. Write one statement per line. A short single-expression conditional stays inline when it fits. A construct has a trailing comma **if and only if** it spans multiple lines. Preserve written parentheses; normalize a final `return e;` to the tail expression `e`. Loop clauses appear as zero or more invariants, then optional `decreases`, then optional `bound`. A function body may not exceed 70 lines (`F070`).

Newlines remain trivia. Formatting never supplies a missing terminator: `fail .TooMany;` needs its semicolon even immediately before `}`.

## Proof, audit and interface output

`bl verify` submits one query per VC under deterministic resource limits. `proved` establishes the obligation; `refuted` supplies a counterexample; `unproved` is neither success nor a counterexample. Explicit lemmas provide the next proof tier. The cache key covers the normalized VC, the bodies unfolded and contracts and law projections used, layouts, arithmetic mode, and encoder, solver and checker versions and options. Reusing yesterday's proof after changing a depended-on contract would certify the wrong claim.

Diagnostics identify a line and byte range. They show touched array indices rather than dumping a full buffer, name boundary values symbolically, and offer at most two `bl fix` hints. Review what the repair promises: adding a partial-output failure contract to the frame parser changes the caller's guarantee; it is not merely a way to silence a diagnostic.

`bl audit` answers a different question: **what does the program trust or leave to proof?** It lists std-only `@trusted` declarations, `expect` sites with their reason strings and proof status, and proof-only clauses such as those requiring more than 128 bits of runtime contract arithmetic. An audit entry does not discharge an obligation. `bl doc --llm` instead presents the caller's interface: what must hold on entry, what follows on each exit, and which capabilities the caller must supply.

## Proposed implementation milestones: v0.1 to v1.0

These are proposed implementation gates for the v0.1 specification through a v1.0 toolchain, **not release commitments or claims of shipped support**. Each phase has an observable exit condition.

| Phase | Exit condition |
|---|---|
| **M0 — Spec and mechanical LL(1) frontend** | Parse the unmodified Markdown fixtures and reject M07, M20 and M21 at their designated tokens. Publish the grammar and canonical corpus together. Do not report a syntax pass as verification. |
| **M1 — Tier-0 compiler and layout-descriptor debug ABI** | Resolve the package DAG, emit `.blmeta`, enforce modes and resource limits, and lower checked MIR to a runnable debug executable. Measure through publication, including caller-summary recomputation after a body edit. |
| **M2 — Tier-1 incremental SMT verifier and VC cache** | Certify the positive showcase obligations; reject the semantic mutants for their specified reasons. Invalidate proofs when a contract, layout, unfolded body or verifier configuration changes. Surface any remaining gaps. |
| **M3 — Deterministic simulator and standard library** | Bind every simulated effect to a conforming capability model. Exercise bounded resources and faults, reproduce traces under replay, and compare repeat runs and cross-architecture results. |
| **M4 — Certified release erasure and optimizing backend** | Enforce instantiation budgets before publication; show that a missing transitive certificate blocks verified release and that boundary checks survive it. Run the full conformance gate and publish reference-machine cold and warm latency results for the v1.0 candidate. |
