# BiggerLang

A declarative, Go-fast, natively verifiable systems programming language designed for humans and coding agents.

- **Specification site:** https://refcell.github.io/biggerlang/
- **Agent index (`llms.txt`):** https://refcell.github.io/biggerlang/llms.txt
- **Full single-file spec (`llms-full.txt`):** https://refcell.github.io/biggerlang/llms-full.txt
- **Agent skill guide (`SKILL.md`):** [`SKILL.md`](./SKILL.md)

## Six core pillars

1. **Rust-style declarative structure** — nominal `struct`, `linear struct`, `view struct`, algebraic `enum` with spread, exhaustive `match`, and static traits with `lemma` laws.
2. **Zig & TigerStyle discipline** — explicit bounds on every loop, checked arithmetic by default, `value_stack_max = 64 KiB`, guaranteed result-slot NRVO, and zero hidden allocations or control flow.
3. **Go-speed compilation** — strictly LL(1) grammar with 50 reserved keywords, zero macros, acyclic directory packages (`.blmeta`), solver-free `bl check` / `bl build`, and a layout-descriptor debug ABI.
4. **Native formal verification** — alias-free value semantics give automatic framing, decidable LIA + `@bits` core, certified `@sum` / `@count` reducers, no `assume`, and closed-graph certified check erasure under `bl build --release --verified`.
5. **Capabilities, concurrency & deterministic simulation** — sealed `cap` parameters with path-sensitive exclusivity, lexical attenuation, static `scope … join`, non-blocking `Spsc`, and bit-for-bit `bl test --sim --seed N`.
6. **Agent-first token economy** — one canonical syntactic spelling per concept, zero lifetimes or turbofish, self-contained local signatures, and ~200-token structured JSON SMT counterexamples.

## Repository layout

- `specs/constitution/` — Canonical BiggerLang v0.1 Constitution (Part 1: LL(1) Grammar & Type System; Part 2: Memory, Verification, Capabilities/DST, Compiler ABI & Showcases).
- `specs/ADJUDICATION.md` — Adversarial Resolution Ledger (R01–R82).
- `research/` — Wave 1 research tracks (8 domains), Wave 2 competing architectures (Proposals A, B, C), and Wave 3 adversarial red-team audits (10 audits).
- `scripts/check_specs.py` — Deterministic, zero-backtracking LL(1) lexer and recursive-descent parser checking every `bl` code block and parse/lex conformance mutants.
- `scripts/token_bench.mjs` — Reproducible `o200k_base` / `cl100k_base` BPE token benchmark comparing the three BiggerLang showcases against Rust, Verus, Zig, and Go.
- `site/` — Vocs specification website source and custom BiggerLang TextMate syntax grammar.
- `docs/` — Published static GitHub Pages bundle (including `llms.txt`, `llms-full.txt`, `SKILL.md`, and raw per-page `.md` exports).

## Local checks

```sh
# Mechanically parse every BiggerLang block across the constitution and docs site
python3 scripts/check_specs.py --mutants \
  specs/constitution/02-memory-verify-effects-compiler-showcases.md \
  site/docs/pages

# Reproduce exact BPE token benchmarks (o200k_base and cl100k_base)
node scripts/token_bench.mjs

# Rebuild the static documentation site into docs/
node scripts/build_docs.mjs
```
