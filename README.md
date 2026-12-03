# BiggerLang

A declarative systems programming language with native formal verification, dependent types, bounded execution, and deterministic simulation.

**Specification:** [refcell.github.io/biggerlang](https://refcell.github.io/biggerlang/) · **Agent index:** [`llms.txt`](https://refcell.github.io/biggerlang/llms.txt) · [`llms-full.txt`](https://refcell.github.io/biggerlang/llms-full.txt) · [`SKILL.md`](./SKILL.md)

```bl
pub type Fin[ghost n: usize] = usize where self < n;

pub fn safe_get(xs: [u64], i: Fin[xs.len]) -> (r: u64 where r == xs[i]) {
    xs[i]
}

pub fn clamp(
    x: usize,
    lo: usize,
    hi: usize where lo <= hi,
) -> (r: usize where lo <= r && r <= hi) {
    if x < lo { lo } else if x > hi { hi } else { x }
}
```

## Overview

BiggerLang separates fast everyday compilation from mechanical verification:

- **Two-tier compilation.** `bl check` and `bl build` are strictly solver-free (LL(1) grammar, 50 reserved keywords, no macros, acyclic directory packages via `.blmeta`). `bl verify` invokes the built-in SMT engine (DPLL(T) + Dual Simplex + arrays + certified `@sum`/`@count` reducers) with no `assume` escape hatch.
- **Dependent & refinement types.** Value-indexed type families with QTT-0 erased `ghost` indices (`Fin[ghost n: usize]`, `SliceOf[T, ghost n: usize]`), dependent function parameters and return binders (`where`, `(r: T where P)`), and dependent struct fields. Ghost indices occupy zero bytes at runtime.
- **Bounded, alias-free execution.** Explicit parameter modes (`in`, `inout`, `take`, `cap`), nominal `struct` / `linear struct` / `view struct`, checked arithmetic by default, explicit bounds on every loop, `value_stack_max = 64 KiB`, and guaranteed NRVO.
- **Certified check erasure.** Checked MIR lowers to ISO C11 and compiles via the host `cc`. Runtime checks are preserved in debug and `--release` builds, and are elided only when `bl build --release --verified` produces a complete `MirCert`.
- **Capabilities & deterministic simulation.** Authority flows exclusively through sealed `cap` parameters; concurrency uses static `scope … join` and non-blocking `Spsc` channels. `bl test --sim --seed <N>` executes under a bit-for-bit deterministic scheduler with fault injection, `--check`, and `.simtrace` replay.

## Quickstart

Requires Rust (`cargo`, edition 2024) and a C11 compiler (`cc`). The compiler workspace has zero external crate dependencies and enforces `#![forbid(unsafe_code)]`.

```sh
# Build the `bl` CLI
cargo build --release --bin bl

# Or install `bl` onto PATH
cargo install --path crates/bl-cli
```

Run `bl` directly against the included showcase packages (or prefix commands with `cargo run --quiet --bin bl --`):

```sh
# Solver-free Tier-0 type, mode, capability, and ghost-erasure check
bl check examples/ringbuf/ringbuf.bl

# Native SMT verification (proves all VCs; emits §6.7 JSON counterexamples with --json)
bl verify examples/ringbuf/ringbuf.bl
bl verify examples/ledger/ledger.bl
bl verify examples/frame_parser/frame_parser.bl
bl verify examples/dependent_types/dependent_types.bl

# Execute @test suites via Checked MIR interpreter, native binary, or deterministic simulator
bl test examples/ringbuf/ringbuf.bl
bl test examples/ringbuf/ringbuf.bl --native
bl test examples/dependent_types/dependent_types.bl --native
bl test examples/ringbuf/ringbuf.bl --sim --seed 42 --check

# Compile to native code (certified runtime-check erasure requires --release --verified)
bl build examples/ringbuf/ringbuf.bl --release --verified -o target/ringbuf.o

# Inspect trust boundary (@trusted, .expect(), capabilities, max stack frame)
bl audit examples/ledger/ledger.bl

# Emit compact LLM-oriented package interface (.blmeta + contracts)
bl doc examples/dependent_types/dependent_types.bl --llm

# Canonical formatting + F070 70-line function body cap (supports --check and --write)
bl fmt examples/ringbuf/ringbuf.bl
```

## Running the Test Suite

All compiler checks—including LL(1) parsing of every code block in the specification and documentation site, all 23 conformance mutants (`M01`–`M23`), dependent-type verification, deterministic simulation, native C11 codegen, and CLI integration—run through Cargo:

```sh
# Full workspace suite
cargo test --workspace

# Targeted suites
cargo test -p bl-parser --test corpus        # Parses all spec, docs, and README code blocks + syntax mutants
cargo test -p bl-verify --test conformance   # Verifies all showcases + M01–M23 mutant matrix
cargo test -p bl-verify --test dependent_types
cargo test -p bl-sim
cargo test -p bl-codegen
cargo test -p bl-cli --test cli_e2e
```

## Workspace Structure

| Path | Description |
| --- | --- |
| `crates/bl-diag` | Deterministic diagnostics, source spans, and §6.7 JSON rendering |
| `crates/bl-ast` | Concrete and typed syntax trees (including R83 dependent-type nodes) |
| `crates/bl-lexer` | Zero-copy UTF-8 lexer (50 reserved keywords, closed `@`-intrinsics) |
| `crates/bl-parser` | Zero-backtracking LL(1) parser and spec/docs corpus tests |
| `crates/bl-fmt` | Canonical source formatter and `F070` body-length enforcement |
| `crates/bl-hir` | Package loader, name/type resolution, layouts, `.blmeta`, hermetic `comptime` |
| `crates/bl-typeck` | Solver-free Tier-0 checker (modes, exclusivity, linearity, caps, ghost/dependent scoping) |
| `crates/bl-mir` | Checked MIR lowering and reference interpreter |
| `crates/bl-verify` | Native SMT verifier (DPLL(T), Dual Simplex, arrays, reducers, `MirCert`) and `M01`–`M23` gate |
| `crates/bl-sim` | Deterministic simulation runtime (D1–D15, SplitMix64 streams, `.simtrace` replay) |
| `crates/bl-codegen` | Checked MIR → ISO C11 + `cc` backend with `MirCert`-gated check erasure |
| `crates/bl-cli` | `bl` command-line interface |
| `examples/` | Verified reference packages (`ringbuf`, `ledger`, `frame_parser`, `dependent_types`) |
| `specs/` | Canonical v0.1 Constitution (`specs/constitution/`) and resolution ledger (`specs/ADJUDICATION.md`) |
| `site/` · `docs/` | Vocs specification site source and published GitHub Pages bundle |

## Docs & Benchmarks

```sh
# Rebuild the static documentation site into docs/
node scripts/build_docs.mjs

# Reproduce BPE token benchmarks (o200k_base / cl100k_base) against Rust, Verus, Zig, and Go
node scripts/token_bench.mjs
```
