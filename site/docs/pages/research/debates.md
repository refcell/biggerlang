---
title: Research & Adversarial Debates
description: How a multi-model research swarm, three competing architectures and layered red-team audits produced the BiggerLang v0.1 Constitution, and why each winning rule survived.
---

# Research & Adversarial Debates

BiggerLang v0.1 was not designed by one author. Eight research agents surveyed prior art, three architects wrote competing languages, and separate adversaries tried to break every draft. **Every rule in the specification is the survivor of a named attack.** The complete list of attacks and rulings is the [Adversarial Resolution Ledger](/research/ledger).

## The four-wave method

| Wave | Who | Output |
|---|---|---|
| 1. Domain research | 8 tracks: Rust, Zig and TigerStyle syntax; Go-speed compilers; native verification; ownership and value semantics; modern features; agent token cost; errors, effects and simulation; comptime and traits | Reports `01`–`08` |
| 2. Competing architectures | 3 independent architects, each with a different objective | Proposals A, B, C |
| 3. Adversarial audit | 8 domain red teams, 2 Round-2 constitutional gate audits, 1 final cross-part audit, 1 mechanical LL(1) parser gate | Audits `01`–`10`, ledger R01–R82, gate rulings, patches F01–F13 |
| 4. Publication | Example verification, then this site | Every `bl` code block parsed by the gate |

### Wave 2: three architectures, three biases

| Proposal | Objective | Kept in the Constitution | Broke under attack |
|---|---|---|---|
| **A: Verification-First** | Cheap proofs, automatic framing | No reference values, `inout` places, contracts, ghost code | Semicolon insertion, `assume`, three-way `with`, hand-written induction lemmas |
| **B: Go-Speed & TigerStyle** | Predictable compile time, bounded behaviour | Nominal refinements, no `assume`, checked certificates, sealed capabilities, one body per generic | A grammar that parsed only after deleting `for`, strings and `+=`; guards written three times |
| **C: Agent-First Token-Minimal** | Fewest tokens to verified code | `[T]` generics, zero lifetime sigils, structured counterexamples | An undefined struct-literal context, structural subtyping, a wrong keyword count, an understated token table |

### Wave 3: layers of attack

1. **Eight domain audits**, one risk each (verification, speed, tokens, systems safety, ergonomics, type theory, concurrency, grammar). Findings cite proposal text by line.
2. **Adjudication** merges A's surface and verification design, B's soundness, ABI and concurrency rules, and C's diagnostics into one strictly LL(1) grammar.
3. **Round-2 gate audits** attack the merged text. Gate 1 (grammar, types, compiler) found 7 blockers. Gate 2 (verification, systems, concurrency) found 14, including a truncated constitution file and showcases that could not verify.
4. **A final cross-part audit** read Part 1 against Part 2 and produced 13 consistency patches.
5. **A mechanical gate.** `scripts/check_specs.py` is an executable LL(1) parser. The conformance matrix (M01–M23) applies one fault at a time, and a mutant passes only if its **first** diagnostic carries the designated code.

The adjudicator may overrule an audit but must say why. The [ledger](/research/ledger#where-the-constitution-overruled-an-audit) records nine overrides.

## The major battles

### 1. `[T]` against `<T>` generics

**Attack.** `<` is also less-than and `>>` is also right shift, so `f(a < b, c > (d))` needs symbol lookup or a turbofish. Square brackets were not free either: Audit 08 showed that generic-versus-index was left to an undocumented resolver rule.

**Ruling (R03, R04, R20).** Square brackets, one bracket-suffix node, and a single total rule (R-INST) that decides instantiation or indexing without reading declarations. Value parameters are `const N: T`.

**Why it survived.** `<` and `>>` keep one meaning, so the parser needs no symbol table.

```bl
fn empty[T]() -> ?T {
    .None
}

fn first[T, const N: usize](xs: [T; N]) -> T
    requires N > 0
{
    xs[0]
}
```

See [generics and traits](/specs/types/generics-traits).

### 2. Mandatory `;` against Go-style ASI

**Attack.** Audit 08 broke automatic insertion on multi-line signatures, method chains and `}`-closed match arms. C's `SEMI` token was never consumed by its own grammar.

**Ruling (R05, G1-#2).** No ASI and no newline token. The outer production decides termination, not the last token: `let p = e else { diverge };` needs `;`, while a standalone `if`, `match`, `while`, `for`, `with` or `scope` does not.

**Why it survived.** A forgotten `;` is a one-token fix with a precise diagnostic. A wrong ASI guess silently changes meaning.

```bl
fn total(a: u32, b: u32, c: u32) -> u32 {
    let ab = a
        + b;
    ab + c
}
```

See [grammar](/specs/syntax/grammar).

### 3. Second-class views and `from p` against no references, or lifetimes

**Attack.** Audit 05 gave all three proposals one test: write a zero-copy parser cursor and a map lookup. All failed, because no callee could return a borrowed slice.

**Ruling (R61, G2-#8, F04).** `view struct`, borrowed returns `-> [u8] from p`, and projections `-> inout V from self` consumed only by `with`. Every `from p` result must derive its storage from the named parameter. Public `inout` projections on invariant-bearing structs are banned.

**Why it survived.** Naming one source parameter gives the checker the loan extent without lifetime variables: one intraprocedural pass, no SMT.

```bl
pub fn head(src: [u8]) -> [u8] from src
    requires src.len > 0
{
    src[0..1]
}
```

See [views and handles](/specs/memory/views-handles).

### 4. Nominal, `inout`-invariant refinements against subtyping

**Attack.** C narrowed refinements by subtyping and widened error sets structurally. Audit 01 (S9) showed that `zero(inout p: Port)` can write 0 through a refinement, and that `inout s.a` can break the invariant of `S`. Gate 1 added that `1 / self > 0` is a partial predicate.

**Ruling (R19, R29, R47, R75, G1-#6).** `type X = T;` is a transparent alias. `type X = T where P;` is a nominal refinement built by a checked conversion. An `inout` argument must have exactly the parameter's type. Predicates must be pure, executable and defined on every base value. An error tag's identity is its name plus its payload type.

**Why it survived.** No solver sits on the type-check path, and no write escapes a predicate it never saw. See [refinements](/specs/types/refinements).

### 5. Banning `assume`, with certified erasure on a closed graph

**Attack.** Audit 01 (S1): a debug-only `assume` can discharge a safety check that a release build then erases. A and C offered `assume`.

**Ruling (R21, R22, R37, R73).** No `assume`. Default release builds keep every check. Only `bl build --release --verified` removes checks, and only when each obligation has a certificate and its whole dependency graph is certified.

**Why it survived.** Ordinary builds never change behaviour because of a proof. See [verification overview](/specs/verification/overview).

### 6. Transitive `may_call_witness` ban

**Attack.** Rule R34 checked only direct trait-impl bodies. Gate 1 found the loop `dispatcher -> witness -> impl -> helper -> dispatcher`.

**Ruling (G1-#4, F08).** The executable call graph, including generated helpers, must be acyclic. `may_call_witness` is a transitive closure, and any trait-impl method for which it holds is K020. Recursive `ghost fn` and `lemma` cycles need a proved `decreases`; `@fuel(k)` bounds only SMT unfolding.

**Why it survived.** It closes indirect recursion without whole-program target search. See [witness-free impls](/specs/types/generics-traits).

### 7. `@sum` certified reducers against manual induction lemmas

**Attack.** A required a recursive `ghost fn sum` plus a `lemma sum_update` for every point update (Audit 03). Gate 2 then found that a slice-only sum cannot add `l.accounts[i].balance` over an array of structs.

**Ruling (R39, G2-#3, F10).** Built-in `@sum(i in lo..hi: e)` and `@count(i in lo..hi: p)` with field projection. Split, point-update and disjoint-field axioms are certified once in the standard proof corpus. The point-update shortcut applies only after every other summand is proved unchanged.

**Why it survived.** The ledger showcase sheds about 260 tokens, and the axioms are checked once. See [SMT core](/specs/verification/smt-core).

### 8. Sealed `cap` parameters and path-sensitive exclusivity against ambient bundles

**Attack.** Audit 07: attenuation did not seize its parent, and `spawn` copied the entry bundle. Gate 2 then showed that root-only exclusivity stops a bundle lending `app.net` and `app.clock` together.

**Ruling (R56, R77, R78, G2-#13).** Capabilities are sealed and passed only as `cap` parameters. Exclusivity is per path, attenuation seizes the parent for one `with` block, and the host rejects manifests whose leaf grants overlap.

**Why it survived.** A function without `cap` parameters has no ambient effect.

```bl
pub cap App {
    net: std.net.Net,
    clock: std.time.Clock,
}

fn use_two(cap net: std.net.Net, cap clock: std.time.Clock) {
}

fn lend_disjoint(cap app: App) {
    use_two(cap app.net, cap app.clock);
}
```

See [errors and capabilities](/specs/concurrency/errors-caps).

### 9. Canonical float mode and D1–D15 bit-for-bit simulation

**Attack.** Audit 07 listed 20 sources of simulation nondeterminism and advised banning floats, but the project requires `f32` and `f64`. Gate 2 added that float-to-int casts and `min(-0.0, +0.0)` differ between x86_64 and ARM64.

**Ruling (R81, R82, G2-#14).** Floats stay under a canonical mode: pinned round-to-nearest-even with subnormals on, canonical NaNs, no FMA, reassociation or libm. Float-to-int conversion traps on NaN or out-of-range input, and `min` and `max` order `-0.0` below `+0.0`. Rules D1–D15 fix scheduling, randomness, hash order and allocation order.

**Why it survived.** `bl test --sim --check` runs each seed twice and compares trace hashes, so a violation is a failing test. See [deterministic simulation](/specs/concurrency/dst).

### 10. An honest BPE protocol against understated claims

**Attack.** C reported 718 tokens for its three showcases. Audit 03 used a tokenizer pre-split lower bound and measured at least 1,153, so the table was understated by at least 37.7%.

**Ruling (R52, R53).** C's numbers are rejected. Counts use a pinned public vocabulary, are measured on `bl fmt` output with contracts included, and are published raw beside Go and Rust programs that pass identical tests.

**Why it survived.** A language that promises token economy must publish reproducible evidence. See [compiler architecture](/compiler/architecture).

## What this is not

No BiggerLang toolchain exists yet. Every number in the specification is a budget, not a measurement. The gate shows only that examples parse. Type checking and proofs were checked by hand.
