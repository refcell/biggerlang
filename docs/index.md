> Source: https://refcell.github.io/biggerlang/

# BiggerLang

  A declarative, Go-fast, natively verifiable systems language designed from first principles for static safety, bounded execution, and low-token coding-agent ergonomics.

BiggerLang combines **Rust-style algebraic structure**, **Zig and TigerStyle operational honesty**, **Go-speed compilation**, **alias-free native formal verification**, **lexical capability discipline**, and **deterministic simulation testing** inside a single strictly LL(1) grammar with 50 reserved keywords.

  
    <strong>Agent-legible specification</strong>
    <span>Every page is published as clean Markdown alongside an index, complete corpus, and coding-agent skill.</span>
  
  
    [llms.txt](/biggerlang/llms.txt)
    [llms-full.txt](/biggerlang/llms-full.txt)
    [SKILL.md](/biggerlang/SKILL.md)
    [grammar.md](/biggerlang/specs/syntax/grammar.md)
  

## Design at a glance

```bl
pub type Cap = u32 where self > 0 && self <= 1_048_576;
pub enum RingErr { Full, Empty }

pub struct RingBuf[T, const N: Cap] {
    items: [T; usize(N)],
    head: u32,
    count: u32,
    invariant self.head < N && self.count <= N;
}

impl[T, const N: Cap] RingBuf[T, N] {
    pub fn push(inout self, take v: T) -> void ! RingErr
        ensures self.count == old(self.count) + 1
        ensures self.at(self.count - 1) == v
        ensures forall(k in 0..old(self.count): self.at(k) == old(self.at(k)))
        ensures err old(self.count) == N
        ensures err error == .Full
    {
        if self.count == N { fail .Full; }
        let s = self.slot(self.count);
        self.items[usize(s)] = v;
        self.count += 1;
    }
}
```

Every `bl` code block in this specification is mechanically parsed against BiggerLang's deterministic, zero-backtracking LL(1) grammar.

## Explore the specification

  - [Philosophy](/biggerlang/philosophy) — Six core pillars, explicit hard bans, and what BiggerLang adopts versus rejects.

  - [Language Specifications](/biggerlang/specs/overview) — Complete normative reference: 50 keywords, LL(1) EBNF grammar, types, memory, and semantics.

  - [Native Formal Verification](/biggerlang/specs/verification/overview) — Tier 0/1/2 proofs, decidable LIA and bounded quantifiers, certified reducers, and compact counterexamples.

  - [Capabilities &amp; DST](/biggerlang/specs/concurrency/dst) — Sealed capability parameters, structured scopes, non-blocking queues, and bit-for-bit simulation replay.

  - [Verified Showcases](/biggerlang/specs/showcase/overview) — RingBuf, Ledger Transfer, and Frame Parser plus the 23-mutant conformance gate.

  - [Go-Speed Compiler](/biggerlang/compiler/architecture) — Single-pass frontend, .blmeta package DAG, layout-descriptor debug ABI, and latency budgets.

  - [Agent &amp; Token Benchmarks](/biggerlang/compiler/agent-tokens) — Measured o200k_base and cl100k_base BPE counts against Rust, Verus, Zig, and Go.

  - [Adversarial Swarm Debates](/biggerlang/research/debates) — How 8 research tracks, 3 competing architectures, and 10 red-team audits hardened v0.1.

## Six architectural invariants

| Pillar | Concrete guarantee in BiggerLang v0.1 |
| --- | --- |
| **Declarative structure** | Nominal `struct`, `linear struct`, `view struct`, algebraic `enum` with spread, exhaustive `match`, static traits with `lemma` laws. |
| **Zig & TigerStyle discipline** | Explicit bounds on every loop, checked arithmetic by default, `value_stack_max = 64 KiB`, guaranteed NRVO, zero hidden allocations or control flow. |
| **Go-speed compilation** | Strictly LL(1) grammar, no macros, acyclic directory packages (`.blmeta`), no SMT on `bl check`/`bl build`, layout-descriptor debug ABI. |
| **Native formal verification** | Alias-free value semantics give automatic framing; no `assume`; certified check erasure only in `bl build --release --verified`. |
| **Effects & deterministic simulation** | Sealed `cap` parameters with path-sensitive exclusivity, lexical attenuation, static `scope … join`, and bit-for-bit `bl test --sim --seed N`. |
| **Agent-first token economy** | One canonical spelling per construct, zero lifetimes or turbofish, local self-contained signatures, ~200-token JSON counterexamples. |
