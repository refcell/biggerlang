---
title: Showcase conformance gate
description: The three reference programs, their required checks, and the first diagnostic each of 23 single-fault mutants must produce.
---

# Showcase conformance gate

A conforming implementation accepts three complete programs and rejects 23 variants. Acceptance checks that the language features work together. Rejection checks that the implementation enforces the rule on which each program relies. A compiler that rejects a mutant for the wrong reason fails the gate.

| Program | Property under test |
|---|---|
| [Ring buffer](/specs/showcase/ringbuf) | A fixed-capacity FIFO preserves logical order across wraparound. Neither overflow nor underflow changes the queue. |
| [Ledger](/specs/showcase/ledger) | A one-use authorization permits a transfer, not the creation of money. An execution failure leaves the ledger unchanged. |
| [Frame parser](/specs/showcase/frame-parser) | Parsing makes bounded progress and may return a valid prefix on failure. A payload slice borrows the input, not the parser's output storage. |

The public contracts refer to private representation fields defined in the same package. Outside the package those fields are opaque, read-only terms: callers can use a certified relationship without acquiring permission to write the representation.

## Run the mechanical check

From the repository root, check the canonical source and its lexical and syntactic mutants:

```sh
python3 scripts/check_specs.py --mutants specs/constitution/02-memory-verify-effects-compiler-showcases.md
```

The expected totals are `Parsed 5/5 BiggerLang blocks.` and `Rejected 3/3 mutants with their expected diagnostic.` The five blocks include the resource-cleanup and scoped-channel examples as well as the three showcases. To check the published copies too, supply both inputs:

```sh
python3 scripts/check_specs.py --mutants \
  specs/constitution/02-memory-verify-effects-compiler-showcases.md \
  site/docs/pages/specs/showcase
```

The script reads the Markdown fences directly. For M07, M20 and M21 it mutates canonical §9c and checks the diagnostic code, location and expected message. It does **not** resolve names, type-check, run tests or discharge verification conditions (VCs). Passing it is evidence about the grammar, not a proof certificate for the programs.

## Full toolchain gate

`bl test --conformance` must run `bl fmt --check`, `bl check`, `bl verify` and every `@test` on the three **unmodified** programs. All obligations must be proved: a refutation fails the positive case, and the permitted count of `unproved` is zero.

Start each negative case from a fresh copy of the corresponding program. Apply just the specified edit. The **first diagnostic in deterministic source order** must have the designated code for the indicated fault. Finding that code later, after an unrelated error, does not count.

| ID | Single edit | Required first diagnostic |
|---|---|---|
| M01 | Ring: raise the upper bound in `Cap` to `4_294_967_295`. | `V004` — `self.head + i` may overflow in `slot`. |
| M02 | Ring: exchange the first two `ensures` clauses of `push`. | `V009` — the argument range for `at` is not established. |
| M03 | Ring: replace the head update in `pop` with `self.head = self.slot(1);`. | `V001` — `i < N` fails for `N = 1`. |
| M04 | Ring: insert `self.head = 0;` before `fail .Full;`. | `V003` — the default failure frame `self == old(self)` no longer holds. |
| M05 | Ring: replace `fail .Full;` in `push` with `fail .Empty;`. | `V003` — the failure violates `error == .Full`. |
| M06 | Ring: change `RingBuf[u32, 4]` in the test to `RingBuf[u32, 0]`. | `C010` — zero does not satisfy the const parameter refinement. |
| M07 | Parser: replace `@wrap_add(acc, src[i])` with `acc +% src[i]`. | `L010` — forbidden wrapping token. |
| M08 | Ledger: delete `l.accounts[dst].balance += amount;`. | `V002` — `apply` no longer conserves the total. |
| M09 | Ledger: move the call to `apply` above the journal `if`. | `V003` — journal failure can violate `l == old(l)`. |
| M10 | Ledger: remove `..TransferErr` from `ExecErr`. | `T080` — `try validate` in `execute` cannot widen the error. |
| M11 | Ledger: change `take g: Grant` to `g: Grant`. | `K031` — the callee cannot consume a grant it does not own. |
| M12 | Ledger: delete `try validate(…);` in `execute`. | `V001` — the call to `apply` lacks its preconditions. |
| M13 | Ledger: replace `accounts[0].balance = seed;` with `accounts[0].balance = 0;`. | `V002` — `total(result) == seed` fails for `seed = 1`. |
| M14 | Parser: replace `out.items[out.count] = f;` with `out.items[out.count + FRAMES_MAX] = f;`. | `V005` — destination index out of bounds. |
| M15 | Parser: delete both `ensures err` clauses of `parse_all`. | `V003` — the restored default frame `out == old(out)` is false. |
| M16 | Parser: replace `at = f.next;` with `at = at;`. | `V007` — the loop measure does not decrease. |
| M17 | Parser: replace `@wrap_add(acc, src[i])` with `acc + src[i]`. | `V004` — checked addition may overflow. |
| M18 | Parser: in `be16`, replace `<< 8` with `<< 7`. | `V010` — the packing condition `usize(lo) < 2^7` is not established. |
| M19 | Parser: delete the second `requires` of `payload_bytes`. | `V005` — the payload slice is not known to fit this input. |
| M20 | Parser: replace `forall(k in …: …)` in the success contract of `parse_all` with `forall k in …: …`. | `P001` — expected `(`. |
| M21 | Parser: remove the `;` after `fail .TooMany`. | `P001` — expected `;`. |
| M22 | Parser: replace `decreases src.len - at` with `decreases @count(j in at..src.len: true)`. | `G005` — a spec-only reducer cannot supply executable fuel. This takes precedence over `T062`. |
| M23 | Parser: add `impl Span { pub fn hi_mut(inout self) -> inout usize from self { self.hi } }`. | `O003` — a type with an invariant cannot expose a public mutable projection from `self`. |
