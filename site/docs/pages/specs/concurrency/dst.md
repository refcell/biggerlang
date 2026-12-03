---
title: Deterministic Simulation Testing
description: Bit-for-bit reproducible scheduling, capability models, fault injection, traces, and replay.
---

# Deterministic Simulation Testing

`bl test --sim --seed N` executes the checked program against deterministic capability models. Simulation is bit-for-bit reproducible across supported hosts: scheduling, virtual time, randomness, faults, allocation, and collection order are all specified.

```sh
bl test --sim --seed 42
bl test --sim --seeds 1000
bl test --sim --check
bl test --replay failure.simtrace
bl test --conformance
```

## Determinism rules

The following D1–D15 rules are normative. Together they close every source of nondeterminism visible to simulated code.

| Rule | Guarantee |
| --- | --- |
| **D1 — Schedule** | Execution is single-threaded. The next job has the minimum `(virtual_time, spawn_ordinal)`, with spawn ordinals fixed statically in source order. |
| **D2 — Time** | Only the scheduler advances virtual time. Code cannot observe wall-clock advancement behind the model's back. |
| **D3 — Randomness** | Random values come from separate SplitMix64 streams keyed by `(seed, test_id, spawn_ordinal, cap_ordinal, stream_kind)`. Independent streams prevent unrelated choices from perturbing one another. |
| **D4 — Effects** | There are no ambient effects. Every capability used by the test is bound to a simulator model. |
| **D5 — Models** | Every model is verified against its capability contracts and conformance-tested with `bl test --conformance`. |
| **D6 — Faults** | Faults are drawn only from the `fault` stream, and every injected fault is recorded in the trace. |
| **D7 — Floats** | Canonical IEEE-754 evaluation uses round-to-nearest-even, `FTZ=0`, and `DAZ=0`. The mode is re-pinned at every host boundary; FMA, reassociation, and extended precision are excluded. |
| **D8 — Hashing** | Hash keys are fixed and map iteration follows insertion order. |
| **D9 — Addresses** | Behavior never depends on addresses. Allocators always choose the lowest free slot. |
| **D10 — Channels** | `Spsc` results depend only on the deterministic schedule. |
| **D11 — Failure** | Traps are job-local. Resource exhaustion is returned as a value by the model rather than leaking host-specific failure behavior. |
| **D12 — Architecture** | Integer semantics are total and layouts are fixed, so x86_64 and ARM64 runs are identical. |
| **D13 — Compilation** | Comptime is hermetic. The trace header records compiler, source, and manifest hashes. |
| **D14 — Evidence** | The `.simtrace` records every scheduling, RNG, and fault decision. Replay is bit-exact, and determinism checking compares repeated trace hashes. |
| **D15 — Code identity** | Solver and cache results never change generated code outside `--release --verified`. Simulation builds lower the same checked MIR as other builds. |

## Seeds and independent streams

A seed selects an entire experiment, not one global random sequence. D3 keys streams by test, job, capability, and stream kind, so adding a random choice to one model does not silently rewrite every later choice elsewhere in the run.

Fault injection is equally explicit. A model cannot draw faults from its ordinary random stream: D6 reserves the `fault` stream and requires every decision to appear in the trace. A failure therefore includes both the seed and the exact environmental choices that produced it.

## Traps and resource reclamation

A simulated job trap does not immediately terminate sibling jobs. The scheduler lets siblings finish, after which the host reclaims every simulated resource owned by the scope. The run ends with:

```text
simulation_trap(job_ordinal, span)
```

The scope's `join` block is not entered. This preserves structured-concurrency cleanup while retaining the trapping job's stable ordinal and source location.

Model resource exhaustion follows a different path: it is an ordinary value returned by the model. Programs can therefore exercise allocation failures, full channels, unavailable I/O, and similar conditions without host-dependent process termination.

## Traces, replay, and determinism checks

A `.simtrace` is the reproducibility artifact. Its header identifies the compiler, source, and manifest; its body records scheduling, random, and fault decisions.

- `bl test --replay F` replays trace `F` bit-exactly.
- `bl test --sim --check` runs each selected seed twice and compares trace hashes.
- D12 makes traces portable between x86_64 and ARM64.
- D13 binds the trace to exactly the code and configuration that produced it.

A changed trace under `--check` is a determinism defect, not an acceptable flaky result. The fixed schedule and independent streams make the first divergent decision directly inspectable.

## Relationship to verification

Simulation supplies concrete executions under chosen seeds and faults; verification discharges proof obligations over the program's contracts. They share checked MIR and runtime contract checks, but neither substitutes for the other.

`bl test --conformance` validates capability models against their contracts. `bl verify` establishes proof obligations. Only a completely certified closed obligation graph permits check erasure in `bl build --release --verified`; simulation itself never grants that certification.

The practical workflow is therefore explicit: verify local safety and contracts, simulate schedules and hostile environments, retain failing traces, and replay the exact artifact until the implementation and its models agree.
