# Research 06: Agent-First & Token-Minimal Design

**Bottom line:** optimize *expected tokens to verified code*, not characters or first-draft tokens. Familiar syntax, explicit braces, local contracts, canonical formatting, and actionable diagnostics outperform minification; full specifications also have a real token cost that must not be hidden in comparisons.

## 1. What coding agents actually process

- During **reading**, agents consume serialized source, line numbers, diffs, diagnostics, tool schemas, and retrieved documentation—not an AST. Comments, duplicated context, and irrelevant files compete with code.
- During **generation**, the model emits tokens autoregressively. Token boundaries need not align with identifiers, operators, or AST nodes; syntactic validity comes from learned sequence modeling and tool feedback, not from BPE.
- During **editing**, exact-string replacement and unified diffs make stable formatting, unique local context, and explicit block terminators valuable. A cheaper token encoding does not make a stale or ambiguous edit anchor safer.
- During **repair**, every attempt can reread source, regenerate a declaration, consume diagnostics, and emit a patch. Diagnostic quality and contract locality therefore multiply first-draft savings—or losses.
- `o200k_base` and `cl100k_base` are public byte-level BPE vocabularies with regex pre-tokenization. Punctuation runs, identifier fragments, numbers, whitespace, and newlines merge context-sensitively.
- `o200k_base` is not universally smaller: below, `std::collections::HashMap` costs **5 cl100k / 6 o200k** tokens; larger vocabularies and changed pre-tokenizers alter boundaries rather than guaranteeing compression.
- Claude and Gemini expose token-counting APIs, but their exact production vocabularies and pre-tokenization should not be assumed to be either public or stable. Count the target model and complete structured request; never convert using a universal “characters per token” constant.
- Pin tokenizer/model versions in experiments. Count system prompts, retrieved interfaces, tool results, generated patches, and diagnostics separately: generated and repair tokens are usually the portions language syntax directly controls.

## 2. Token-cost anatomy

| ASCII fragment | cl100k / o200k tokens | Design interpretation |
|---|---:|---|
| `::<T>` | 3 / 3 | Turbofish adds punctuation without adding type information beyond the arguments themselves. |
| `&'a mut` | 4 / 4 | Mutability is essential; an explicit named lifetime usually is not local contract information. |
| `pub(crate)` | 3 / 3 | A large visibility lattice creates many similar forms and non-local questions. |
| `#[derive(Debug, Clone)]` | 6 / 6 | Derivation has semantics, but token-tree attributes are noisy and may hide substantial generated behavior. |
| `std::collections::HashMap` | 5 / 6 | Repeated qualification duplicates import and namespace information. |
| `-> Result<T, Box<dyn Error>>` | 8 / 9 | Expensive *and* imprecise: exact failures, allocation, and dynamic dispatch are obscured. |
| `return Err(TransferError::Closed);` | 8 / 8 | Repetitive qualified error construction taxes every validation branch. |
| `fail .Closed` | 3 / 3 | A typed, canonical failure expression preserves the same local information. |
| `\n    ` versus `\n  ` | 2 / 2 each | Four-space indentation is **not automatically** twice the tokens, nor necessarily any more tokens. |

- BPE prices **recurring byte strings**, not semantic weight. A long familiar word may be one token; a short rare identifier or glyph may be several.
- Sigils become harmful when they repeat compiler derivable structure: lifetimes, turbofish, namespace paths, dynamic-error wrappers, and redundant local annotations.
- Do not delete semantically necessary constructs and call it minimalism. Replace an erased `Box<dyn Error>` with an exact error union, not with an undocumented exception or panic.
- Braces are high-value tokens: they provide edit anchors, parser recovery points, and visible nesting. Removing them to save roughly one token per block is usually a poor correctness trade.
- Indentation is not free, but newline-plus-indent runs often merge. Two spaces should be justified by canonical diffs, shorter lines, and reduced visual depth—not a fictitious universal 50% indentation saving.
- Canonical single-line forms help small guards such as `if n == 0 { fail .Zero }`; minified multi-statement lines harm anchors, diagnostics, review, and subsequent edits.
- Repetitive `if err != nil { return ..., err }`, handwritten interface/header declarations, `impl` signature duplication, and grouped-import duplication scale linearly with API size.
- Infer **local** types where the initializer determines them. Keep parameter, return, error, mutation, and effect types mandatory even when inference could recover them.
- CodeBPE found punctuation grouping could reduce sequence length without inherent quality loss, while more aggressive compression sometimes traded quality away; tokenizer compression is not a language-goodness metric.

## 3. Lessons from existing agent-target languages

| Language | Useful transfer | Agent/token liability to avoid |
|---|---|---|
| Rust | ADTs, exhaustive matching, explicit `Result`, mature diagnostics | Lifetimes, turbofish, macro/attribute noise, long paths, duplicate `impl` signatures |
| Zig | Explicit allocation and errors, `comptime`, bounded control flow | Cast/pointer punctuation, inferred public error sets, no native contracts |
| Go | Small grammar, `gofmt`, braces, fast tooling | Repeated nil-error branches, stringly errors, implicit interfaces, hidden panic/nil behavior |
| Python | Enormous prior, low declaration ceremony | Significant indentation during partial edits, optional signatures, hidden exceptions/effects |
| TypeScript | Strong prior, braces, unions, typed signatures | Overload duplication, `any`, structural non-locality, exceptions and configuration-dependent semantics |
| Gleam | Compact `fn`, ADTs/`case`, explicit `Result`, no exceptions | Smaller training corpus; no native capability or verification contracts |
| MoonBit | Braces, final expressions, signature-visible `raise`, compact tests | Smaller prior and syntax-version drift; agents may reproduce stale examples |

- APL is the warning: tiny glyphs and extreme density do not supply familiar identifier cues, straightforward edit anchors, or explicit local contracts.
- Likewise, one-letter exported names, Unicode operator soup, and minified layouts can reduce tokens while increasing semantic entropy and retry cost.
- BiggerLang should remain recognizably Rust/Gleam/MoonBit-adjacent, borrow Zig’s explicit failures, and use Go-style canonical formatting—not invent novelty at every production.

## 4. First-shot accuracy is the primary objective

- Measure `E[Tverified] = Σk Pr(N ≥ k) · (readk + writek + diagnostick + patchk)`, where `N` includes compile, test, and verifier repair rounds.
- Report verified pass@1, parse/type-check pass@1, attempts to verified success, diagnostic tokens, retrieved files, patch churn, and p50/p95 total tokens. Raw source tokens are only one covariate.
- **Familiarity bias:** common lexical shapes activate pretrained priors even when a new construct happens to tokenize poorly. A rare one-token operator can be worse than a familiar three-token phrase.
- **One Canonical Form:** one declaration spelling, one import form, one error-propagation form, one formatter output, and no optional keyword synonyms. TIMTOWTDI increases both generation entropy and review variants.
- **Context locality:** a signature must answer what is read, what is caller-visibly mutated, what can fail, whether it allocates, and which external effects occur without opening another file.
- Pure by default should mean no IO, clock, randomness, network, or allocation; `inout` marks caller-visible mutation, `!E` lists failures, and `uses Alloc|IO|Net|Clock|Rng` declares capabilities.
- Generate package summaries containing signatures, contracts, refinement constraints, and concrete effect sets. Agents should retrieve these summaries instead of eight implementation files.
- **Anchorability:** mandatory braces, stable two-space formatting, unique declaration names, and exact diagnostic spans improve partial edits. Significant whitespace is not impossible for agents, but invisible depth makes stale-context patches more fragile.
- **Verifier locality:** put `requires`, `ensures`, `invariant`, `decreases`, and reusable specification functions beside the implementation. Non-local proof searches defeat token savings and first-shot correctness.
- Allow ordinary pure functions in specifications. Separating executable and specification implementations duplicates tokens and invites model drift.
- Do not abbreviate `requires`/`ensures` into cryptic symbols merely to save a token. The precondition vocabulary has value beyond BPE frequency.
- A 30% shorter first draft that needs two repairs loses to a longer draft verified immediately. Syntax changes must pass an A/B verified-generation benchmark before adoption.

## 5. Quantitative token budget

Method: matched ASCII implementations of a fixed four-slot ring (`new/push/pop`), checked account transfer, and bounded binary frame parser; no Markdown fences, imports, comments, or trailing newline. Rust/Zig use four spaces, Go uses tabs, BiggerLang uses two. Cells are approximate **cl100k / o200k** counts from the public byte-BPE data. “Full” retains local preconditions, invariants, success/failure state, and resource bounds; it is not a claim of whole-program functional verification.

| Snippet | Rust core | Rust + Verus full | Zig core | Go core | BiggerLang full | Saving vs verified Rust |
|---|---:|---:|---:|---:|---:|---:|
| Bounded ring | 189 / 190 | ~380 / ~381 | 170 / 170 | 144 / 145 | 270 / 273 | ~28% |
| Validated transfer | 167 / 168 | ~329 / ~331 | 139 / 140 | 132 / 133 | 219 / 221 | ~33% |
| Framed parser | 231 / 230 | ~442 / ~449 | 215 / 214 | 187 / 187 | 327 / 332 | ~26% |
| **Total** | **587 / 588** | **~1151 / ~1161** | **524 / 524** | **463 / 465** | **816 / 826** | **~29%** |

- Only the Rust+Verus comparison is remotely assurance-equivalent. Zig, Go, and Rust core lack the same static contracts; their lower counts are not evidence of better verified-code economics.
- Against **contract-free** Rust, BiggerLang full source is about **40% larger**. Claiming “30–45% smaller than Rust with full contracts” against that baseline would conceal specification tokens.
- The honest **30–45% target** is therefore a stretch goal against verification-equivalent Rust, or an amortized project-level target using shared specifications and automatic framing. This isolated microcorpus reaches roughly 26–33%, not a guaranteed 30–45%.
- Rust+Verus varies with contract spelling and frame detail, so treat those cells as planning estimates. Publish full corpus files and rerun exact tokenizers before making the target normative.

Representative BiggerLang forms used by the corpus:

```bigger
struct Ring {
  buf: [u32; 4],
  head: u8,
  len: u8,
  invariant head < 4 && len <= 4
}
fn push(r: inout Ring, x: u32) ! Full
  requires r.len < 4
  ensures ok, r.len == old r.len + 1, r.head == old r.head,
          r.buf[(old r.head + old r.len) % 4] == x {
  at := (r.head + r.len) % 4
  r.buf[at] = x
  r.len += 1
}
```

```bigger
spec can(a: Account, b: Account, n: u64) -> bool {
  a.status == .Open && b.status == .Open && n > 0 &&
  n <= a.bal && b.bal <= u64.max - n
}
fn transfer(a: inout Account, b: inout Account, n: u64) ! TransferErr
  ensures ok == can(old a, old b, n),
          ok ==> a.bal == old a.bal - n && b.bal == old b.bal + n,
          !ok ==> a == old a && b == old b {
  if a.status != .Open || b.status != .Open { fail .Closed }
  if n == 0 { fail .Zero }
  if a.bal < n { fail .Insufficient }
  if b.bal > u64.max - n { fail .Overflow }
  a.bal -= n
  b.bal += n
}
```

```bigger
fn size(src: Bytes, at: u64) -> u64
  requires at + 3 < src.len {
  u64(src[at + 2] & 15) << 8 | u64(src[at + 3])
}
spec valid(src: Bytes, at: u64) -> bool {
  at <= src.len && src.len <= u64.max - 4 && src.len - at >= 4 &&
  src[at] >> 4 == 1 && size(src, at) <= 1024 &&
  at + 4 + size(src, at) <= src.len
}
fn parse(src: Bytes, at: u64) -> Packet ! ParseErr
  ensures ok == valid(src, at),
          ok ==> result.first == at + 4 &&
                 result.last == at + 4 + size(src, at) && result.last <= src.len {
  if at > src.len || src.len - at < 4 { fail .Truncated }
  if src[at] >> 4 != 1 { fail .BadVersion }
  channel := u16(src[at + 1]) << 4 | u16(src[at + 2] >> 4)
  n := size(src, at)
  if n > 1024 { fail .Oversize }
  if src.len - at - 4 < n { fail .Truncated }
  Packet { channel, first: at + 4, last: at + 4 + n }
}
```

## 6. Compiler and verifier output is part of the syntax

- Default agent output should be stable JSONL: version, stable error code, severity, UTF-8 byte span, AST path, related spans, contract/obligation identifier, and a short message.
- Verifier results must distinguish `unsat`, `sat`, `unknown`, `timeout`, and `unsupported`; never fabricate a counterexample for an unknown result.
- A counterexample should contain concrete old/new values, inputs, relevant sequence/map entries, assumptions, and the violated expression. Replay candidate models before labeling them confirmed; raw SMT models can be misleading.
- Suggested fixes need exact edits, a source-content hash, applicability, and verification status. “Machine applicable” must mean the compiler rechecked the edit, not merely that text replacement succeeded.

```json
{"v":1,"code":"V104","span":{"file":"ring.bg","bytes":[212,241],"ast":"push/ensures[2]"},"contract":"r.len == old r.len + 1","status":"sat","cex":{"old r.len":3,"r.len":3,"r.head":1,"x":19},"fix":{"bytes":[198,198],"insert":"r.len += 1\n","applicability":"verified"}}
```

- Offer compact diagnostic-only responses by default; source excerpts and human prose are opt-in. Translate byte spans to LSP UTF-16 ranges at the protocol boundary rather than conflating offsets.

## 7. Normative BiggerLang syntax rules

- Use `fn`, `struct`, `enum`, `trait`, `match`, `if`, `for`, `comptime`, `requires`, `ensures`, `invariant`, and `decreases`; reject aliases such as `function`, `elif`, or `where`-clause variants.
- Use square generic application `Ring[T]` and `identity[T](x)`; no turbofish and no user-written lifetime syntax.
- Use `x := expr` for inferred immutable locals and `var x := expr` for mutable locals; forbid redundant annotations when the initializer determines the type.
- Require explicit types, `inout`, `!E`, and `uses` capabilities on every function signature, including private functions.
- Make blocks brace-delimited and indentation semantically irrelevant. Newlines are explicit LL(1) statement separators—no context-sensitive semicolon insertion; if that grammar becomes ambiguous, retain mandatory `;`.
- Require braces for every control-flow body. Final expressions omit `return`; early success uses `return`, and failure uses only `fail`.
- Use one error-propagation operator, preferably explicit `try`; do not provide both `try` and postfix `?`.
- Default declarations to private and expose only `pub`; exclude `pub(crate)`, `pub(super)`, and equivalent visibility spellings from v0.1.
- Provide grouped canonical imports and generated package summaries; prohibit handwritten headers, forward declarations, and duplicate interface/implementation signatures.
- Replace token-tree attributes and derive macros with typed `comptime` declarations whose generated behavior appears in package summaries.
- Let one deterministic formatter choose line breaks, trailing commas, guard layout, and contract wrapping. Never accept multiple “pretty” outputs.
- Do not shorten domain names or introduce Unicode operators for token savings. Optimize repeated grammar and proof boilerplate first.
- Gate the specification on a multilingual agent benchmark: familiarity, canonical-form, brace, locality, and diagnostic variants must each improve verified pass@1 without increasing total repair tokens.

References: [tiktoken](https://github.com/openai/tiktoken), [Claude token counting](https://platform.claude.com/docs/en/build-with-claude/token-counting), [Gemini tokens](https://ai.google.dev/gemini-api/docs/tokens), [CodeBPE](https://openreview.net/pdf?id=htL4UZ344nF), [tokenizer domain adaptation](https://proceedings.mlr.press/v235/dagan24a.html), [rustc JSON](https://doc.rust-lang.org/rustc/json.html), [Verus syntax](https://verus-lang.github.io/verus/guide/syntax.html), and [Dafny counterexamples](https://dafny.org/latest/DafnyRef/DafnyRef.html).