---
title: Adversarial Resolution Ledger
description: Every adversarial finding against the BiggerLang v0.1 proposals (R01–R82), the Round-2 gate blockers (G1, G2), the final cross-part patches (F01–F13), and the rule that resolved each one.
---

# Adversarial Resolution Ledger

Each row is one attack and the rule that resolved it, linked to the page that specifies it. For the story behind the biggest rulings, see [Research & Adversarial Debates](/research/debates).

**How to read it.** `A`, `B` and `C` are the three competing proposals, and **Failed** names the proposals that had the defect or lacked the feature. `G1-#n` and `G2-#n` are blockers from the two Round-2 gate audits. `F01`–`F13` index the patches applied when the final cross-part audit closed.

## Grammar and surface syntax

| ID | Rule that won | Failed | Spec |
|---|---|---|---|
| R01 | The struct-literal flag `<ns>` is threaded through every precedence level, so `if x { }` derives | A, C | [grammar] |
| R02 | `StructLit` exists only in the `<f>` context. Rule W1 fixes the head shape, so no grammar and static rule conflict | A | [grammar] |
| R03 | One bracket-suffix node and a total rule R-INST decide generic or index | A, C | [generics] |
| R04 | Value parameters are written `const N: T` | A, B | [generics] |
| R05 | No ASI and no newline token. `;` is mandatory, and tail values use `ExprTail` | A, C | [syntax] |
| R06 | Recursive lists with an optional trailing comma. Struct invariants end in `;`. A block arm body is its own alternative | A, C | [grammar] |
| R07 | `!` is prefix NOT in expressions and the error-union operator in types. The positions never meet | B, C | [operators] |
| R08 | The grammar forbids mixing bit and arithmetic operators. `x & 0x0F == 1` means `(x & 0x0F) == 1`. `&&` and `\|\|` need parentheses to mix | A, C | [operators] |
| R09 | A float needs a digit after `.`. Open ranges only inside index brackets (W5). `..=` needs an end | B, C | [lexical] |
| R10 | Clauses start with a keyword, follow the signature and have fixed order (W2). `FnSig` ends in `;` | C, A | [syntax] |
| R11 | Exactly 50 keywords, each used by a production. `@` tokens are a separate closed set | C | [grammar] |
| R12 | A match arm body may be an expression, block, `return`, `fail`, `break` or `continue` | B | [control flow] |
| R13 | `Type = TypeTerm ["!" ErrType]` everywhere, so a result type can be named | B | [data types] |
| R14 | `for`, `+=`, bitwise operators, hex literals, strings and `break` all exist | B | [expressions] |
| R15 | `let PAT = e else { diverge };`. A refutable pattern without `else` is R030 | A | [variables] |
| R16 | Modes appear only in `Param`, `Arg` and `RetType`, never as general prefix operators | C | [ownership] |
| R17 | `where` is used only for refinement predicates | C | [refinements] |
| R18 | A closed `@` set: attributes at item level, intrinsics in expressions. Reflection uses `meta.*` paths | C | [comptime] |
| R19 | `type X = T;` is a transparent alias. `type X = T where P;` is a nominal refinement | B | [refinements] |
| R20 | Explicit instantiation such as `empty[u32]()` when a parameter appears only in the return type | B | [generics] |

## Verification soundness

| ID | Rule that won | Failed | Spec |
|---|---|---|---|
| R21 | No `assume`. Checks are erased only by `--release --verified`, with a certificate and a closed graph | A, C | [verification] |
| R22 | The VC cache key hashes every unfolded body, contract, layout and tool version | A, C | [verification] |
| R23 | Specs are evaluated over `int`. Runtime spec checks use statically widened exact arithmetic. A body `assert` cannot mention `old` | A, C | [SMT core] |
| R24 | A spec call must satisfy the callee's `requires`, its body safety VCs and argument ranges, else it is contract-only | A, C | [SMT core] |
| R25 | `<<` is checked: it needs `k < width` and traps on lost bits. `@wrap_shl` is modular | A, C | [types] |
| R26 | Signed `/` and `%` truncate. `MIN / -1` and division by zero are VCs | A, C | [SMT core] |
| R27 | Ghost non-interference rules G001–G006 | A, C | [contracts] |
| R28 | A fixed list of points where invariants are assumed and asserted. Fields are written only in the defining module | A, C | [contracts] |
| R29 | Mode invariance: an `inout` argument has exactly the parameter's type. Sub-place access carries a restoration VC | A, C | [refinements] |
| R30 | Place indices are evaluated once, left to right, and frozen | A, C | [ownership] |
| R31 | `old` means the value at function entry, even inside a loop invariant | A, C | [contracts] |
| R32 | `ensures` and `ensures err`, checked after defers. Unmentioned `inout` parameters get a default failure frame | A, C | [contracts] |
| R33 | Fuel is evaluated once at loop entry. Guard true with zero fuel traps, and that is a VC | C | [types] |
| R34 | No function values or closures. Trait impls are witness-free and the call graph is acyclic | A, C | [generics] |
| R35 | Impls inherit contracts. Adequate `Eq` and `Ord` laws, non-circular proofs, no float derives, vacuity checks | A, C | [generics] |
| R36 | Every simulator model is verified or conformance-tested against its provider contract | A, C | [DST] |
| R37 | Covered by R21: erasure needs a closed, certified graph | A, C | [verification] |
| R38 | Goals are skolemized, hypotheses get one instantiation round, `exists` needs a ground witness | A, C | [SMT core] |
| R39 | Built-in `@sum` and `@count` with certified axioms. Recursive ghost code uses `@fuel(k)` | A | [SMT core] |
| R40 | No `Seq`, `Map` or `Bag` in v0.1. Ghost types are `int`, arrays and nominal data | A | [data types] |
| R41 | LIA by default. Bit-vectors only inside `@bits` functions, widths up to 64 | B | [SMT core] |
| R42 | The frame-parser showcase carries the complete invariants | A | [frame parser] |
| R43 | The ring-buffer showcase has full frame clauses | C | [ring buffer] |
| R44 | Constant shifts, masks and disjoint packings normalize into LIA. `@bits` applies to whole functions | C | [SMT core] |
| R45 | Conformance gate: showcases verify, single-fault mutants are rejected | All | [showcases] |

## Compiler speed

| ID | Rule that won | Failed | Spec |
|---|---|---|---|
| R46 | One forward parser, nesting cap 128, no rewinds, symbol lookups or comptime | A, C | [architecture] |
| R47 | First-order inference and nominal checked refinements. No SMT on the type-check or runnable path | C | [refinements] |
| R48 | Layout-descriptor ABI. Frame extension computed at entry. `generic_local_max` is 4 KiB | A, C | [comptime] |
| R49 | One checked MIR. Proofs change code only in `--release --verified` | A, C | [architecture] |
| R50 | Resource summaries recomputed along reverse edges with a p95 budget. Publication fails over budget | B | [architecture] |
| R51 | Comptime memo key is typed body, argument values, transitive dependencies and target layout | A | [comptime] |
| R52 | The latency gate is measured through a runnable executable and atomic publication | A | [architecture] |

## Agent tokens and ergonomics

| ID | Rule that won | Failed | Spec |
|---|---|---|---|
| R53 | C's token table is rejected. Counts use a published BPE protocol and include contracts | C | [architecture] |
| R54 | No `fails` tables or `edit` blocks. `@sum` axioms remove the lemma tax | A, B | [SMT core] |
| R55 | Enum spread: `enum StreamErr { ..FrameErr, TooMany }` | A | [errors] |
| R56 | Capabilities are parameters. `with` means one scoped exclusive region. Bundles are caps with sub-caps | A, C | [errors] |
| R57 | A Rust and Zig surface. `and`, `or`, `not`, `:=` and headless impls are banned | B, C | [philosophy] |
| R58 | The default failure frame removes rollback boilerplate | All | [contracts] |
| R59 | Counterexamples use sparse arrays, symbolic boundaries and spans, about 200 tokens each | A, B, C | [diagnostics] |
| R60 | Only `err` is reserved. `result`, `error` and `old` are contextual | C | [identifiers] |
| R61 | `view struct`, `-> [u8] from p` and `-> inout V from self` via `with`. No lifetimes | A, B, C | [views] |
| R62 | Any number of `try` per expression, evaluated left to right | A | [errors] |
| R63 | Standard `Vec[T]` and `HashMap[K, V, const N]` with projection access | A, B, C | [stdlib] |
| R64 | A `str` view and `b"…"` literals of type `[u8; N]` | A, B | [data types] |
| R65 | `decreases` alone bounds a `while`. `for` needs no bound | A, B | [types] |
| R66 | `.expect("why")` counted by `bl audit`. `_` in `.Err(_)`. `impl` blocks. 64-bit `usize` | A, C | [errors] |

## Systems, types and concurrency

| ID | Rule that won | Failed | Spec |
|---|---|---|---|
| R67 | Result-slot rule: in-place construction. `value_stack_max` is 64 KiB. `alloc.make` builds in the new block | A, C | [linear and alloc] |
| R68 | A complete arithmetic table. `a..b` is half-open everywhere | A, B, C | [types] |
| R69 | Ownership states Owned, Reserved and ErrReserved, checked on every ordinary exit | A, C | [linear and alloc] |
| R70 | Handles carry pool instance identity. Exhausted slots are retired | A, C | [views] |
| R71 | No user FFI, `@repr(C)` or packed layout. Wire formats use explicit codecs | A, C | [linear and alloc] |
| R72 | No `forever`. Services expose a bounded `step` driven by the host | A, C | [errors] |
| R73 | Default release keeps every check. Only `--verified` removes certified ones | A | [verification] |
| R74 | Closed coherence: no associated types, blanket, conditional, orphan or overlapping impls | C | [generics] |
| R75 | An error tag's identity is its name plus payload type | C | [errors] |
| R76 | Comptime is hermetic, typed and metered. Reflection respects privacy | A, C | [comptime] |
| R77 | Sealed caps passed as parameters. Attenuation seizes the parent for its `with` region | A, C | [errors] |
| R78 | Standard narrowing operations. Each cap is lent once at a time. The host rejects aliased grants | B | [errors] |
| R79 | Static `spawn` list of 1–64 jobs, no cancellation, `join` consumes every result | A, B, C | [errors] |
| R80 | Only non-blocking `Spsc` queues with linear ends. No `select` | A, C | [errors] |
| R81 | Determinism rules D1–D15 | All | [DST] |
| R82 | Floats under a canonical float mode, banned from specs, derives and map keys | None | [types] |
| R83 | Decidable dependent types: QTT-0 `ghost` value-index params, Π-type param/return `where` & binders, Σ-type field `where`, `T061`/`T063`/`V013` | None | [dependent types](/specs/types/dependent-types) |

## Round-2 gate 1: grammar, types, compiler

| ID | Blocker and resolution | Spec |
|---|---|---|
| G1-#1 | Gate polarity: all three showcases must verify unmodified, and each mutant must fail its designated check first | [showcases] |
| G1-#2 | Termination is set by the outer production: items need `;` even after `}`, standalone block statements take none | [grammar] |
| G1-#3 | `take` appears in `Param` and `Arg`. `inout` also appears in `RetType` and `with`. Neither is a unary operator | [ownership] |
| G1-#4 | `may_call_witness` is transitive. Reject every trait impl for which it holds (K020) | [generics] |
| G1-#5 | A failed precondition supplies no postcondition. Contract use needs it discharged | [SMT core] |
| G1-#6 | Refinement predicates must be pure, executable and defined on every base value | [refinements] |
| G1-#7 | Instantiation count and byte budgets reject excess. The 4 KiB limit covers the whole frame extension. No clone or heap fallback | [comptime] |

## Round-2 gate 2: verification, systems, concurrency

| ID | Blocker and resolution | Spec |
|---|---|---|
| G2-#1 | The truncated constitution was completed through the showcases and the mutant matrix | [overview] |
| G2-#2 | Default failure frame survives `old(...)` mentions. `parse_all` states an explicit `ensures err` | [contracts] |
| G2-#3 | `@sum` and `@count` accept field projections with certified point-update and frame axioms | [SMT core] |
| G2-#4 | Element invariants are assumed on read and asserted on indexed write. The parser uses `usize` and a loop invariant | [frame parser] |
| G2-#5 | `Cap` is a refinement. Clauses are well-formed left to right | [ring buffer] |
| G2-#6 | Fuel from `decreases` must be executable and non-ghost (T062, G005) | [types] |
| G2-#7 | Shift and pack normalization needs range VCs and unsigned types | [SMT core] |
| G2-#8 | No public `inout` projection on an invariant-bearing struct | [views] |
| G2-#9 | An `inout` loan conflicts with overlapping `in`, `inout` and `from` loans. Sibling field splits need an invariant-free root | [ownership] |
| G2-#10 | Single-binding NRVO. `old` snapshots live in a scratch arena, never on the stack | [linear and alloc] |
| G2-#11 | A job trap in simulation lets siblings finish, reclaims the scope and ends with `simulation_trap` | [DST] |
| G2-#12 | `Spsc` rejects linear elements (K012). Ends pass `inout` to jobs and the parent closes after `join` | [errors] |
| G2-#13 | Capability exclusivity is per path. The host checks every leaf grant pairwise | [errors] |
| G2-#14 | Checked float-to-int conversion, `-0.0 < +0.0` in `min` and `max`, pinned `FTZ=0` and `DAZ=0` | [types] |

## Final cross-part audit patches

These patches reconcile Part 1 with Part 2 and ship with the mechanical LL(1) gate, `scripts/check_specs.py`.

| ID | Patch | Spec |
|---|---|---|
| F01 | `bl fmt --check` joins the CLI. Short single-expression conditionals stay inline within 100 columns | [tooling] |
| F02 | Type operands of `@bitcast`, `@size_of` and `@align_of` use expression-form syntax | [lexical] |
| F03 | Lexical classes for character, string and ASCII literals are defined exactly | [lexical] |
| F04 | A `from p` result must derive storage only from `p` or a projection of `p` on every return path | [views] |
| F05 | Each `requires` is checked from earlier `requires`. Each postcondition from established `requires` and earlier postconditions on that path | [contracts] |
| F06 | A block-bodied match arm may be followed by `,`, `}` or the next pattern. Expression arms need `,` | [grammar] |
| F07 | Duplicate variant names are R032. A linear `Spsc` element reports K012, not K010 | [data types] |
| F08 | The executable call graph is acyclic. Recursive ghost cycles need a proved `decreases`. `@fuel` limits unfolding only | [generics] |
| F09 | An aggregate failure frame lowers to leaf equalities in scratch, or becomes proof-only | [contracts] |
| F10 | The `@sum` point-update shortcut needs all other summands proved unchanged. Repeat literals use `max(0, hi - lo)` | [SMT core] |
| F11 | G005 takes precedence over T062 for forbidden ghost forms in loop fuel | [types] |
| F12 | A write dirties enclosing invariants in every mode. Restore before any dependent read, call, spawn or return | [contracts] |
| F13 | Showcases and the mutant matrix repaired (`take` on pushed literals, a stronger `genesis` invariant, new mutants M13 and M14), and all examples parse under the gate | [showcases] |

## Where the Constitution overruled an audit

Nine rulings overrode an audit, each with a stated reason. Floats stay under canonical float mode (R82). Default release keeps every check, and only `--verified` strips certified ones (R73). `err` is a keyword, because an identifier after `ensures` would need two tokens of lookahead. `in` and disjoint `inout` arguments are allowed in `spawn`, later tightened by G2-#9. Every `while` needs `decreases` or `bound`. Shadowing is banned. Non-capturing `fn` values and `catch` are rejected. A block's value follows Rust's tail rule, which keeps the grammar LL(1).

[architecture]: /compiler/architecture
[comptime]: /specs/types/comptime
[contracts]: /specs/verification/contracts
[control flow]: /specs/syntax/control-flow
[data types]: /specs/types/data-types
[diagnostics]: /specs/verification/diagnostics
[dst]: /specs/concurrency/dst
[errors]: /specs/concurrency/errors-caps
[expressions]: /specs/syntax/expressions
[frame parser]: /specs/showcase/frame-parser
[generics]: /specs/types/generics-traits
[grammar]: /specs/syntax/grammar
[identifiers]: /specs/syntax/identifiers
[lexical]: /specs/syntax/lexical
[linear and alloc]: /specs/memory/linear-alloc
[operators]: /specs/syntax/operators
[overview]: /specs/overview
[ownership]: /specs/memory/ownership
[philosophy]: /philosophy
[refinements]: /specs/types/refinements
[ring buffer]: /specs/showcase/ringbuf
[showcases]: /specs/showcase/overview
[smt core]: /specs/verification/smt-core
[stdlib]: /specs/stdlib
[syntax]: /specs/syntax/overview
[tooling]: /compiler/tooling
[types]: /specs/types/overview
[variables]: /specs/syntax/variables
[verification]: /specs/verification/overview
[views]: /specs/memory/views-handles
