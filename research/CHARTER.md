# BiggerLang Design Charter

BiggerLang is a general-purpose, natively verifiable systems and application programming language designed around six non-negotiable pillars:

1. **Rust-style Declarative Structure** — algebraic data types (`struct`, `enum`), traits/interfaces, exhaustive pattern matching, expression-oriented control flow, strong static typing, and clean module boundaries.
2. **Zig & TigerStyle Discipline** — explicit control flow, explicit allocation and failure paths, bounded loops and bounded resources, no hidden runtime allocations or implicit conversions, paired assertions, static predictability, and `comptime` metaprogramming instead of opaque token-tree macros.
3. **Go-Speed Compilation** — linear-time parsing, unambiguous LL(1) grammar, package-level summary interfaces, zero circular imports, zero exponential trait/type-solver blowups, fast incremental verification caching, and sub-second edit-compile-verify loops.
4. **Native, Easy Formal Verification** — formal verification as a first-class, low-friction compiler pass rather than a PhD-only bolted-on tool: value semantics / alias-free mutation so framing is automatic, decidable SMT-friendly specification core, modular `requires`/`ensures`/`invariant`/`decreases` contracts, zero-cost ghost code, and human- & agent-actionable counterexamples.
5. **Best Proven Ideas from Modern Languages** — algebraic effects / explicit capabilities (pure-by-default functions, testable IO/Clock/Rng/Alloc, deterministic simulation testing out of the box), refinement types, structured concurrency, exhaustive error unions, and content-clean tooling.
6. **Agent-First Token Minimalism** — engineered from the ground up so LLM coding agents write correct, verified programs on the first attempt with minimal tokens: one canonical syntactic form per construct, zero lifetime/turbofish noise, compact unambiguous keywords, self-contained local signatures, and structured machine-readable diagnostics + proof counterexamples.

## Research & Adversarial Process

This specification is produced through a multi-wave, multi-model swarm:

- **Wave 1 — Domain Research**: 8 specialized research agents surveying prior art across syntax, TigerStyle, Go-speed compilers, formal verification, ownership/value semantics, algebraic effects/DST, comptime/generics, and LLM token efficiency.
- **Wave 2 — Competing Architectures**: 2 independent frontier architects synthesizing complete, competing v0.1 language designs.
- **Wave 3 — Adversarial Red-Teaming**: 8 specialized adversarial agents attempting to break verification soundness, compiler speed, token density, TigerStyle safety, ergonomics, type theory, concurrency/DST, and grammar ambiguity.
- **Wave 4 — Adjudication & Canonical Specification**: Resolving every adversarial critique into a unified, self-consistent formal EBNF + semantic specification and showcase suite.
- **Wave 5 — Spec Verification & Docs Publishing**: Auditing every example against the canonical grammar and publishing the documentation site (with `llms.txt`, `llms-full.txt`, and `SKILL.md`).
