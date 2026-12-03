---
title: Agent token benchmark
description: Exact token counts for three matched systems programs, and the design goal of fewer tokens to reach verified code.
---

# Agent token benchmark

BiggerLang aims to reduce the tokens a coding agent spends **getting to verified code**, not just the tokens in its first draft. In this three-program corpus, BiggerLang with contracts uses 27.21% more `o200k_base` tokens than plain Rust and 37.68% fewer than the Verus proof draft. Those are source-size measurements, not verification results or agent-success measurements.

## Reproduce the counts

Run from the repository root, using a checkout with LF line endings:

```sh
pnpm --dir site install --frozen-lockfile
node scripts/token_bench.mjs
```

The script uses `gpt-tokenizer@2.9.0` and checks the SHA-256 of each bundled ESM BPE rank file before measuring:

| Encoding | SHA-256 |
| --- | --- |
| `o200k_base` | `4ea0a0dcd6a43eccfac6eadde9ff20dafaa2000a57b129aae03448ffec1803a3` |
| `cl100k_base` | `ace43b297425626cc5a1df5ef25f01939a9dd738fa13c986347eb1248701490c` |

The inputs are the exact `bl` fences from the [ring buffer](/specs/showcase/ringbuf), [ledger](/specs/showcase/ledger), and [frame parser](/specs/showcase/frame-parser) pages, and the reference implementations embedded in the script. The count excludes the fence markers and surrounding prose. It includes source whitespace, final newlines, imports, and the matching FIFO test. Each file is tokenized separately, then the counts are summed; Go's ring test is a separate source file. LOC counts non-blank lines. UTF-8 bytes count every source byte. Neither tokenizer counts prompts, tool responses, or chat framing here.

**BiggerLang full** keeps contracts, invariants, and ghost code as published. **BiggerLang core** removes those clauses and the ring capacity refinement, but keeps types, capabilities, errors, runtime guards, and tests. It also keeps the parser's `decreases` expression because it supplies executable loop fuel. The core is a source-size projection, not an alternate conformance target.

**Rust, Zig, and Go** implement the same algorithms and ordinary outcomes under the showcase preconditions, without static proofs. The FIFO test passes in all three; the canonical ledger and parser fences contain no inline tests. The language boundaries are not identical. Rust wraps errors when widening them; Zig widens error sets directly; Go returns typed errors through `error`. Go uses a caller-owned backing array for the generic ring and relies on caller discipline for read-only payload borrowing. Rust moves a grant, Go tracks consumption on a shared ticket, and Zig clears the caller's optional grant slot without preventing copies. None of these translations establishes BiggerLang's sealed capability rules.

**Rust + Verus draft** states the corresponding proof obligations, including FIFO order and failure frames, ledger conservation, and parser progress and prefix bounds. It has not been run through Verus and is not a verified baseline. These are exact counts of the listed source files, not a completed Constitution §8.2 conformance run. That run requires formatter output, equivalent passing tests, and separate verification evidence for any assurance claim. The [showcase gate](/specs/showcase/overview) explains why a grammar pass cannot supply that evidence.

To inspect the exact bytes the script counts for one variant:

```sh
node scripts/token_bench.mjs --source ledger verus
node scripts/token_bench.mjs --source ringbuf go 2
```

## Measured source size

Each cell is **`o200k_base` tokens / `cl100k_base` tokens / non-blank LOC / UTF-8 bytes**.

| Program | BiggerLang full | BiggerLang core | Rust | Rust + Verus draft | Zig | Go |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Ring buffer | 601 / 601 / 70 / 2026 | 409 / 409 / 54 / 1292 | 436 / 436 / 58 / 1454 | 995 / 991 / 110 / 3505 | 430 / 430 / 46 / 1549 | 506 / 507 / 74 / 1499 |
| Ledger | 805 / 788 / 98 / 2803 | 595 / 585 / 82 / 2031 | 651 / 646 / 91 / 2284 | 1448 / 1434 / 171 / 4987 | 541 / 541 / 51 / 1926 | 620 / 622 / 93 / 2244 |
| Frame parser | 777 / 771 / 92 / 2516 | 568 / 562 / 75 / 1731 | 629 / 625 / 87 / 2031 | 1060 / 1051 / 132 / 3514 | 576 / 571 / 57 / 1770 | 528 / 524 / 79 / 1648 |
| **Total** | 2183 / 2160 / 260 / 7345 | 1572 / 1556 / 211 / 5054 | 1716 / 1707 / 236 / 5769 | 3503 / 3476 / 413 / 12006 | 1547 / 1542 / 154 / 5245 | 1654 / 1653 / 246 / 5391 |

## Token deltas

The comparison is **BiggerLang full minus the alternative, divided by the alternative**. A positive percentage means BiggerLang full uses more tokens. Each cell shows the value rounded to two decimal places, then the exact fractional percentage. Total deltas use total tokens, not the mean of the three program percentages.

### `o200k_base`

| Program | BiggerLang core | Rust | Rust + Verus draft | Zig | Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ring buffer | +46.94% (+19200/409%) | +37.84% (+4125/109%) | -39.60% (-7880/199%) | +39.77% (+1710/43%) | +18.77% (+4750/253%) |
| Ledger | +35.29% (+600/17%) | +23.66% (+2200/93%) | -44.41% (-16075/362%) | +48.80% (+26400/541%) | +29.84% (+925/31%) |
| Frame parser | +36.80% (+5225/142%) | +23.53% (+400/17%) | -26.70% (-1415/53%) | +34.90% (+1675/48%) | +47.16% (+2075/44%) |
| **Total** | +38.87% (+15275/393%) | +27.21% (+11675/429%) | -37.68% (-132000/3503%) | +41.11% (+63600/1547%) | +31.98% (+26450/827%) |

### `cl100k_base`

| Program | BiggerLang core | Rust | Rust + Verus draft | Zig | Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ring buffer | +46.94% (+19200/409%) | +37.84% (+4125/109%) | -39.35% (-39000/991%) | +39.77% (+1710/43%) | +18.54% (+9400/507%) |
| Ledger | +34.70% (+4060/117%) | +21.98% (+7100/323%) | -45.05% (-32300/717%) | +45.66% (+24700/541%) | +26.69% (+8300/311%) |
| Frame parser | +37.19% (+10450/281%) | +23.36% (+584/25%) | -26.64% (-28000/1051%) | +35.03% (+20000/571%) | +47.14% (+6175/131%) |
| **Total** | +38.82% (+15100/389%) | +26.54% (+15100/569%) | -37.86% (-32900/869%) | +40.08% (+10300/257%) | +30.67% (+16900/551%) |

## Optimize for verified output, not a shorter draft

Use **E[T_verified]** as the design objective: the expected input and output tokens for an agent to read the relevant code, propose a change, consume checks and diagnostics, and repair it until verification succeeds. A shorter draft loses if it takes more context and retries to verify. This benchmark measures source size only. An agent study would need to fix the model, tasks, verification gate, and retry budget, then report verified pass rates and end-to-end token spend, including failed attempts, rather than dropping expensive failures from the sample.

BiggerLang removes syntax that repeats information. There are no named lifetime parameters and no turbofish: type arguments use one bracket spelling, and `from src` names a returned slice's borrow root. One canonical spelling and [formatter layout](/compiler/tooling) give agents consistent examples and stable edit boundaries. A signature keeps the facts a caller needs together: `inout` for visible mutation, `!` for the failure set, `cap` for authority, and contracts for what must hold before and after the call. Those tokens carry useful information. Shortening a precondition into an unfamiliar glyph, or removing it entirely, can make the next edit more expensive.

### Keep the repair local

The Constitution §6.7 diagnostic format targets about **200 tokens per SMT counterexample**, with a line and byte range, the failed goal, the relevant control-flow path, and a sparse model. Arrays include only touched indices and use `*` for the rest. Boundary values can appear symbolically, and a diagnostic includes at most two `bl fix` hints. For example, removing the frame parser's failure clauses makes the default unchanged-output promise fail:

```json
{"v":1,"code":"V003","fn":"frame.parse_all","at":{"f":"frame.bl","l":61,"b":[1840,1853]},
 "goal":"ensures err out == old(out)","why":"default failure frame","path":[48,57,59],
 "cex":{"out.count":{"old":"2","now":"0"},"out.items":{"0":{"body.hi":"4"},"*":"_"}},
 "fix":[{"op":"add_clause","text":"ensures err out.count <= FRAMES_MAX"}]}
```

The hint points at the right contract, but it is not the complete fix. The parser also promises that every retained span fits in the input, including on failure. Verify the revised contract before relying on it.

## Give the agent the smallest useful context

| Surface | What to read it for |
| --- | --- |
| [`llms.txt`](https://refcell.github.io/biggerlang/llms.txt) | Start with the navigation map. Retrieve the relevant spec or showcase instead of loading the whole site. |
| [`llms-full.txt`](https://refcell.github.io/biggerlang/llms-full.txt) | Use the consolidated reference for changes that cross syntax, ownership, effects, and verification rules. It avoids repeated page fetches, not the cost of reading the full corpus. |
| [`SKILL.md`](https://refcell.github.io/biggerlang/SKILL.md) | Use a short task guide for the edit, check, and verify loop. It points to reusable commands and the relevant reference sections instead of restating the language. |
| `bl doc --llm` | The specified command emits signatures, contracts, bounds, and grants without bodies. Use this interface view first, and open implementation code only when the relevant obligation requires it. |

Check syntax and static rules with `bl check`, then prove the obligations with `bl verify` when using a conforming toolchain. Retrieve the smallest interface that answers the next question, and use the counterexample to decide which code or contract to reread.
