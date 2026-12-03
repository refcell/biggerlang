---
title: Philosophy
description: Why BiggerLang exists, the principles behind its design, and the trade-offs it makes on purpose.
---

# Philosophy

BiggerLang is a systems language with one goal: **code that compiles fast, states its bounds, and can be proved correct, written equally well by people and by coding agents.** Programs read like Rust or Zig, compile at Go speed, and carry their contracts in the source. The verifier proves those contracts, but it never sits between saving a file and running it.

```bl
pub const LIMIT: u32 = 1_000;

pub fn add_bounded(a: u32, b: u32) -> u32
    requires a <= LIMIT && b <= LIMIT
    ensures result == a + b
{
    a + b
}
```

Each principle below maps to concrete rules in the specification.

## 1. One way to write it

A program should have one obvious spelling, so a reviewer can read it quickly and a model can produce it on the first try.

- **One grammar, one layout.** The grammar is strictly LL(1), and `bl fmt` emits exactly one layout.
- **One error path.** Errors are values of type `T ! E`, propagated with `try` and handled with `match`. There is no `catch`, no postfix `?`, and there are no exceptions.
- **One wrapping spelling.** Arithmetic is checked by default. Modular arithmetic is always `@wrap_add`, `@wrap_sub`, `@wrap_mul` or `@wrap_shl`; `+%` is a lexical error.
- **A familiar surface.** Punctuation follows Rust and Zig. Alternative spellings such as `and`, `or`, `not` and `:=` are banned, not tolerated.

## 2. Explicit over clever

Anything that affects behaviour, cost or safety is visible where it happens.

| Concern | How it is made explicit |
|---|---|
| Statement ends | `;` is mandatory. Newlines carry no meaning; there is no semicolon insertion. |
| Mutation and moves | Arguments are read-only unless passed `inout`. Moves are written `take`. |
| Effects | I/O, time and randomness require a `cap` parameter. There are no globals or ambient effects. |
| Loop bounds | `for` is bounded by its iterable. Every `while` carries `decreases`, `bound`, or both. |
| Conversions | None are implicit. `T(x)` must be lossless; `T.exact`, `T.wrap` and `T.check` say what happens otherwise. |

## 3. Proofs are part of the program

Contracts (`requires`, `ensures`, `ensures err`, `invariant`, `decreases`) sit next to the code they describe. They are evaluated over mathematical integers, so a specification cannot overflow by accident.

The verifier is **sound and deliberately incomplete**. Every verification condition ends as `proved`, `refuted` with a counterexample, or `unproved`, and never as a silent pass. There is no `assume`. The only unproved trust is `@trusted`, which is restricted to the standard library and listed by `bl audit`.

Proofs never change what an ordinary build does. Debug, default release and simulation builds lower the same checked intermediate form, so a proof never removes a trap from them. Only `bl build --release --verified` erases checks, and only when the entire obligation graph behind them is certified.

## 4. Speed is a feature

A slow edit-run loop costs a person minutes and an agent tokens, so latency is a requirement.

- **No solver on the runnable path.** `bl check` and `bl build` never invoke SMT; `bl verify` does.
- **A forward, single-pass front end.** The parser reads one token ahead, never backtracks, never looks up symbols and never evaluates comptime code.
- **Published budgets.** A warm rebuild targets under 50 ms at p95, from save to a runnable executable. A cold debug build targets under 390 ms per 100k lines. A blown resource budget fails the build instead of degrading it.

## 5. Bounded and deterministic

Systems code fails at its limits, so limits are part of the language.

- **Bounded resources.** By-value objects are capped at 64 KiB, nesting depth at 128, and a `scope` at 64 spawned jobs. Recursion is limited to proof code.
- **Structured concurrency.** A static list of spawns, no cancellation, a `join` that consumes every result, and only non-blocking single-producer, single-consumer queues.
- **Bit-for-bit simulation.** `bl test --sim --seed N` runs single-threaded on virtual time, with seeded random streams and a pinned float mode. A trace replays exactly on x86_64 and ARM64.

## 6. What is left out

| Left out | Why |
|---|---|
| Macros, `<>` generics, `::` | They defeat one-token lookahead or make the source differ from the program that runs. |
| References, lifetimes, `null` | `inout`, `take`, views and `from` returns cover the use cases without lifetime syntax. |
| Closures, function values, `dyn` | They open recursion and capture holes in the verifier. |
| Garbage collection, `Drop` | Linear types and `defer` make cleanup explicit and checkable. |
| `async`, threads, locks, `select` | Structured `scope` and non-blocking queues stay deterministic. |
| Shadowing, overloading | Contracts and counterexamples name things; each name must mean one thing. |

The result is smaller than Rust and stricter than Zig, so that the compiler, the verifier and the author agree on the meaning of every line.
