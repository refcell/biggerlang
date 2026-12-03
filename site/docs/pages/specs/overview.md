---
title: Specification Overview
description: Scope, structure, conformance rules and notation of the BiggerLang v0.1 language specification.
---

# Specification Overview

This specification defines **BiggerLang v0.1**: lexical structure, grammar, types, memory model, verification semantics, concurrency and compiler budgets. A conforming implementation accepts every program the specification accepts, rejects every program it rejects with the stated diagnostic, and gives accepted programs the stated behaviour.

## Scope

| Area | Covers |
|---|---|
| Syntax | Tokens, the 50 keywords, the strictly LL(1) grammar, and the static rules W1–W5. |
| Types | Scalars, arrays, slices, `str`, `?T`, `T ! E`, aliases, nominal refinements, traits, generics, comptime. |
| Memory | Parameter modes, value semantics, the law of exclusivity, views, borrowed returns, linear resources. |
| Verification | Contracts, ghost code, arithmetic encoding, proof tiers, certified erasure, counterexamples. |
| Effects and concurrency | Error unions, sealed capabilities, `scope`/`join`, non-blocking queues, deterministic simulation. |
| Compiler | Pipeline, latency and resource budgets, the layout-descriptor debug ABI. |

## Source and packages

- Source files use the `.bl` extension and are UTF-8. Identifiers and operators are ASCII.
- One directory is one package, and the package import graph must be acyclic.
- Each package has a `bl.toml` manifest. The toolchain writes `<pkg>.blmeta` metadata and `*.simtrace` traces.

A compilation unit is a sequence of top-level items:

```bl
pub enum StackErr { Full }

pub struct Stack {
    items: [u32; 8],
    count: u32,
    invariant self.count <= 8;
}

impl Stack {
    pub fn push(inout self, v: u32) -> void ! StackErr
        ensures self.count == old(self.count) + 1
        ensures err error == .Full
    {
        if self.count == 8 {
            fail .Full;
        }
        self.items[usize(self.count)] = v;
        self.count += 1;
    }
}

@test
fn push_one() {
    var s = Stack { items: [0; 8], count: 0 };
    s.push(7).expect("an empty stack has room");
    assert s.count == 1;
}
```

## Toolchain

| Command | Purpose |
|---|---|
| `bl check` | Lex, parse, resolve, type-check and run Tier 0 checks. Never invokes SMT. |
| `bl build [--release [--verified]]` | Build an executable. Only `--release --verified` erases certified checks. |
| `bl verify` | Discharge verification conditions with SMT (Tier 1) and check lemmas (Tier 2). |
| `bl test` | Run `@test` functions. `--sim --seed N`, `--sim --seeds K`, `--sim --check`, `--replay F` and `--conformance` drive deterministic simulation. |
| `bl fmt [--check]` | Rewrite to, or check against, the single canonical layout. |
| `bl audit` | List trusted code, `expect` sites, proof-only clauses and their proof status. |
| `bl doc --llm`, `bl fix` | Emit model-oriented documentation; apply diagnostic fix hints. |

## Conformance

An implementation must pass a two-part gate.

1. **Showcases.** Three reference programs (a ring buffer, a ledger and a frame parser) must lex, parse, type-check and verify unmodified.
2. **Single-fault mutants.** Each mutant inserts one fault into a showcase and must be rejected by *its designated check* with its designated diagnostic. Rejection by an unrelated earlier phase fails the gate.

Performance figures are **budgets** on a published reference machine: requirements, not reports of an existing measurement.

## Notation

**must** and **must not** state requirements; **may** states a permission. Notes and examples are informative.

### Grammar

| Form | Meaning |
|---|---|
| `"kw"` | A terminal token, spelled exactly. |
| `[X]` / `{X}` | Zero or one `X` / zero or more `X`. |
| `X \| Y` | `X` or `Y`. |
| `List<X>` | `X ["," [List<X>]]`: comma-separated, optional trailing comma. |
| `X<n>` | Parameterised production: `<f>` allows struct literals, `<t>` forbids them. |
| `(* … *)` | A comment. |

### Code examples

Every BiggerLang example is checked mechanically against the grammar.

| Fence | Contents |
|---|---|
| `bl` | A complete compilation unit: a sequence of top-level items. |
| `bl fragment` | Statements or an expression, parsed as a block body. |
| `bl invalid` | A deliberate counter-example that must not compile. |

### Diagnostics

Every rejection has a stable code whose letter names the rule family.

| Prefix | Family | Prefix | Family |
|---|---|---|---|
| `L` | Lexical | `O` | Ownership and exclusivity |
| `P` | Parse | `K` | Linearity and std-only features |
| `R` | Resolution and binding | `G` | Ghost non-interference |
| `T` | Typing | `V` | Verification |
| `C` | Comptime and instantiation budgets | `S` | Simulation and host manifest |
| `F` | Formatting limits | | |

For example, `L010` rejects `+%`, `P012` rejects mixing `&&` with `||`, and `T040` rejects an expression statement whose value is not `void`.

Start with the [Syntax Overview](/specs/syntax/overview) and [Lexical Structure](/specs/syntax/lexical); the design rationale is in [Philosophy](/philosophy).
