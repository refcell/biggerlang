# BiggerLang v0.1 Canonical Constitution & Adjudication

*Mode: draft plan (synthesis and adjudication), assumed. The task did not name an advisor mode, and the required title has to be line 1, so this note is on line 2.*

**Bottom line.** This document takes Proposal A's surface syntax and verification design and adds B's soundness, ABI and concurrency rules. It adopts the fixes for every blocker raised in Audits 01–08 and replaces all three grammars with one strictly LL(1) grammar. That grammar has mandatory `;`, no ASI, 50 keywords, and bitwise/arithmetic mixing that the grammar itself rejects. The three showcase programs at the end are written in this grammar only.

**How this was checked.** I read all 8 audits in full, all of Proposals A and B, and the sections of C that the audits cite. The grammar's LL(1) property, the showcase parses and the proof sketches were all checked by hand. No BiggerLang toolchain exists, so nothing here has been run. Treat every number below as a budget, not a measurement.

---

## PART 1: Adversarial Resolution Ledger

Legend: **A**, **B** and **C** are the proposals. "Failed" means the proposal has the defect or lacks the feature. § numbers point into Part 2.

### 1.1 Grammar and surface syntax (Audit 08, plus parts of 02, 03 and 05)

| # | Source | Defect | Failed | Canonical v0.1 decision | § |
|---|---|---|---|---|---|
| R01 | 08 A1, C3 | The `⟨ns⟩` parameter is dropped (A), or `ExprNoStruct` is never defined (C). As a result `if x { }` has no derivation. | A, C | `⟨ns⟩` is threaded through **every** level of the precedence ladder. `StructLit` exists only in `Postfix⟨f⟩`. Conditions, scrutinees, iterables, clauses, `with` right-hand sides and `bound` operands use `⟨t⟩`. Every delimiter resets to `⟨f⟩`. | 3.4 |
| R02 | 08 A3, D2 | The grammar admits `f(x) { … }` but a static rule bans it. | A | The grammar admits `StructLit` only in `⟨f⟩`. Rule **W1**, applied by the parser, fixes the shape of the head. No grammar rule and static rule contradict each other. | 3.4, 3.8 |
| R03 | 08 trap 1, A12; 02 §1 | Generic-vs-index is left to an undocumented resolver rule, and `f[?T](x)` does not parse. | A, C | There is one bracket-suffix AST node and a single total rule **R-INST** decides between them. Type arguments in expression position must be written as expressions (`Option[T]`, `Result[T, E]`, `[T]`, `[T; N]`). | 3.7 |
| R04 | 03 §2.3; 06 | In `[T, N: Cap]` you cannot tell a type parameter from a value parameter. | A, B | Value parameters must be written `const N: T`. | 3.2 |
| R05 | 08 C1/C2/A7/A8; 03 #7; 05 | ASI breaks multi-line signatures, method chains and `}` match arms. C's `SEMI` token cannot be consumed by its grammar. | A, C | No ASI and no `NEWLINE` token; newlines are trivia. `;` is mandatory. Tail values follow Rust's rule through `ExprTail`. | 1.3, 3.5 |
| R06 | 08 A2, C4 | A trailing `,` before `invariant` has no derivation (A). Doubled commas and `=> {` are ambiguous (C). | A, C | `List⟨X⟩` is recursive with an optional trailing comma. Struct invariants end with `;`. `ArmBody` has a separate `Block` alternative. | 3.2, 3.4 |
| R07 | 08 trap 3 | `T ! E` vs prefix `!`. | B (no `!` in types), C (`not`) | `!` is prefix NOT in expressions and the error-union operator in types. The two positions never meet. | 3.3 |
| R08 | 08 trap 6, A5, C10 | The "parenthesize bitwise when mixing with arithmetic" rule cannot be enforced because there is no `Paren` node. C gives bitwise operators arithmetic precedence. | A, C | **Enforced by the grammar:** a bit chain uses a single operator over `Unary` operands and cannot mix with arithmetic. A comparison may take a bit chain as an operand, so `x & 0x0F == 1` means `(x & 0x0F) == 1`. `&&` and `||` cannot be mixed without parentheses. | 3.4 |
| R09 | 08 trap 7, C13; 05 §1 | Ranges vs floats; no open-ended ranges. | B, C | Fixed maximal-munch rule, and a float needs a digit after the `.`. Open forms `a..`, `..b` and `..` are allowed only inside index brackets (**W5**). `..=` must have an end. | 3.1, 3.4 |
| R10 | 08 trap 5, C2, A9, A10 | Contracts conflict with the body `{`. Traits can have bodies. Clause order is arbitrary. | C (A partly) | Clauses start with a keyword, come after the signature, and are parsed in `⟨t⟩`. `FnSig` ends with `;` and `FnDecl` ends with a `Block`. Clause order is fixed by **W2**. | 3.2 |
| R11 | 08 C5 | The keyword ledger does not match the grammar (42 claimed, 63 actual). | C | Exactly **50** keywords, each used by a production. `@` tokens form a separate closed set. | 2 |
| R12 | 08 B1 | Match arms cannot diverge. | B | `ArmBody` = `Expr` \| `Block` \| `return` \| `fail` \| `break` \| `continue`. | 3.4 |
| R13 | 08 B2 | A result type cannot be named for a field, local or parameter. | B | `Type = TypeTerm ["!" ErrType]` everywhere. | 3.3 |
| R14 | 08 B4; 03 §2.2; 05 | No `for`, `+=`, bitwise operators, hex literals, strings or `break`. | B | All of them exist. | 3 |
| R15 | 08 A6; 05 §2 | A refutable `let` has no failure path, while `let … else` is banned. | A | `let PAT = e else { diverge };`. A refutable pattern without `else` is error R030. | 3.5 |
| R16 | 08 C9 | `take` and `inout` are both argument modes and prefix operators. | C | Modes appear only in `Param`, `Arg` and `RetType`. | 3.2, 3.4 |
| R17 | 08 C11 | `where` means two things, one of them ambiguous. | C | `where` is used only for refinement predicates. There are no generic `where` clauses. | 3.2 |
| R18 | 08 C7 | `@fields(T)` cannot be derived by the grammar. | C | A closed set of `@` tokens: attributes at item level, intrinsics at expression level. Reflection uses `meta.*` paths. | 2.2 |
| R19 | 08 B5 | `type` requires a `where`. | B | `type X = T;` is a transparent alias. `type X = T where P;` is a nominal refinement. | 4.4 |
| R20 | 08 B8 | A generic whose parameter appears only in the return type cannot be called. | B | Explicit instantiation: `empty[u32]()`. | 3.7 |

### 1.2 Verification soundness (Audit 01, plus parts of 02 and 06)

| # | Source | Defect | Failed | Canonical v0.1 decision | § |
|---|---|---|---|---|---|
| R21 | 01 S1 | `assume` discharges safety checks that release builds then erase. | A, C | **There is no `assume`.** A check is removed only in `bl build --release --verified`, and only when its obligation has a certificate and a closed dependency graph. | 6.6 |
| R22 | 01 S2; 02 §4 | The proof cache is keyed on callee contracts, but the verifier unfolds callee bodies. | A, C | The VC key includes the hash of every unfolded body, every contract and law projection, layouts, the arithmetic semantics, and the encoder and checker versions. | 6.6 |
| R23 | 01 S3; 04 §3 | Specs use mathematical `int`, but runtime contract checks use machine arithmetic (for example, C's max-balance assert traps). | A, C | Specs are evaluated over `int`. When a spec runs, it runs in **statically widened exact arithmetic**. A body `assert` cannot mention `old`. | 6.2 |
| R24 | 01 S4 | Spec calls do not check the callee's own safety obligations. | A, C | A spec call must satisfy the callee's `requires`, every safety VC of its body, and range VCs on its arguments. Otherwise the call is contract-only. | 6.3 |
| R25 | 01 S5 | `<<` semantics are undefined, and a shift count ≥ width is unchecked. | A, C | `<<` is **checked**: it needs `k < width` and traps if bits are lost. `@wrap_shl` gives modular shifting. | 4.2 |
| R26 | 01 S6 | Signed `/` and `%` are encoded as SMT's floor `div`/`mod`. | A, C | Truncation semantics. `MIN / -1` and division by zero are VCs. | 6.2 |
| R27 | 01 S7 | Ghost state can leak through control flow, indices, derives or layout. | A, C | Full ghost non-interference (G1–G6). | 6.4 |
| R28 | 01 S8 | No rule says when invariants may be assumed. Public fields can break invariants. | A, C | Fixed list of assumption and assertion points. Fields are written only in the defining module. | 6.5 |
| R29 | 01 S9; 06 §1; 04 §1 | `zero(inout p: Port)` writes 0. `inout s.a` can break `S`'s invariant. | A, C | **Mode invariance:** an `inout` argument must have exactly the parameter's type. An `inout` sub-place of an invariant-bearing aggregate is allowed only in the defining module, followed by a restoration VC. | 5.3, 4.4 |
| R30 | 01 S10; 04 #1 | Order of evaluating place indices is unspecified. | A, C | Indices are evaluated once, left to right, and frozen. Earlier loans stay protected. | 5.3 |
| R31 | 01 S11 | `old` is ambiguous. | A, C | `old` replaces mutable roots with their values at function entry. Inside a loop invariant it still means function entry. | 6.1 |
| R32 | 01 S12 | Failure-path postconditions; order of defers. | C (A partly) | `ensures` / `ensures err`. `result` and `error` are scoped to their clause kinds. Postconditions are checked after all defers run. Unmentioned `inout` parameters get a default failure frame. | 6.1 |
| R33 | 01 S13; 04 #5 | Exhausting a `bound` is unspecified. | C | Fuel is evaluated once at loop entry. If the guard is true and fuel is 0, the loop traps (and that is a VC). A loop with only `decreases` gets fuel from its measure. | 4.6 |
| R34 | 01 S14; 06 §2.6, §3 | Recursion through function values or trait witnesses. | A (witnesses), C | No function values or closures. Trait-impl bodies must be **witness-free** (W-FREE). The direct call graph must be acyclic. | 4.7 |
| R35 | 01 S15; 06 §2.3–2.5 | Trait contracts, inadequate `Ord` laws, circular law proofs, float derives. | A, C | Impls inherit contracts verbatim. Adequate `Eq` and `Ord` laws. Law proofs are non-circular. Float derives are banned. Law sets are vacuity-checked. | 4.7 |
| R36 | 01 S16; 07 §4 | Simulated handlers are not checked against capability contracts. | A, C | Every simulator model is verified against, or conformance-tested against, its provider contract. | 7.6 |
| R37 | 01 S17 | An unproved, non-executable `requires` leaves the callee's erased checks unsafe. | A, C | Covered by R21: erasure needs a closed, certified graph. | 6.6 |
| R38 | 01 §2 | `exists` goals; "`unknown` is a compiler bug"; the array-property-fragment claim. | A, C | Goals are skolemized. Hypotheses are instantiated in one round at ground index terms. This is always sound; when it is incomplete the result is `unproved`. An `exists` goal needs a ground witness. | 6.3 |
| R39 | 01 §2; 03 #6 | Recursive `sum` without fuel; inductive lemmas for every point update. | A | Built-in `@sum` / `@count` with **certified** split and point-update axioms. Recursive ghost functions use `@fuel(k)`. | 6.3 |
| R40 | 01 §2 | `Seq` concat and subsequence are claimed decidable. | A | No `Seq`, `Map` or `Bag` in v0.1. Ghost types are `int`, arrays and nominal data. | 4.1 |
| R41 | 01 §2 | B's bit-blasting cliff. | B | Linear integer arithmetic (LIA) by default. Bit-vector (BV) solving only inside `@bits` functions, for widths ≤ 64. | 6.2 |
| R42 | 01 §3 | A's `parse_all` lacks `count <= FRAMES_MAX`. | A | Showcase (c) carries the complete invariants. | 9c |
| R43 | 01 §3; 03 §1.2 | C's FIFO contract is vacuous. | C | Showcase (a) has full frame clauses. | 9a |
| R44 | 01 §3; 03 §2.1 | C's `by bits` blocks are opaque terms with no relation to each other. | C | Constant shifts, masks and disjoint packings are normalized into LIA. `@bits` applies to whole functions only. | 6.2 |
| R45 | 01 #21 | No conformance gate. | all | Gate: the showcases plus single-fault mutants must be rejected. | 9 |

### 1.3 Compiler speed (Audit 02)

| # | Source | Defect | Failed | Canonical v0.1 decision | § |
|---|---|---|---|---|---|
| R46 | 02 §1 | The parser consults other phases; macros. | A, C | One forward parser, nesting cap 128, no rewinds, symbol lookups or comptime during parsing. | 8.1 |
| R47 | 02 §2 | Inference search; path-sensitive refinement during typing. | C | First-order inference only. Nominal checked refinements. **No SMT on the type-check or runnable path.** | 4.4, 8 |
| R48 | 02 §3 | A debug local whose size depends on a generic parameter has no allocation rule. | A, C | Layout-descriptor ABI. The frame extension is computed at entry from descriptors. `generic_local_max` = 4 KiB. Stack is budgeted per instantiation. | 8.3 |
| R49 | 02 §3 | Debug and release semantics diverge (proof-based erasure, size-dependent copies). | A, C | One checked MIR. Proofs change code only in an explicit `--release --verified` build. | 8.3 |
| R50 | 02 §4 | Growing a callee's frame can break stack budgets with no change to signatures. | B | Resource summaries are recomputed along reverse edges, with a separate p95 budget. Publication fails if a budget is exceeded. | 8.2 |
| R51 | 02 §4 | Comptime memo key too weak. | A | Key = typed body + argument values + transitive dependencies + target layout. | 4.8 |
| R52 | 02 rule 7 | The <50 ms figure measured `check`, not a runnable result. | A | The gate is measured through a runnable executable and atomic runner publication. | 8.2 |

### 1.4 Agent tokens and ergonomics (Audits 03, 05)

| # | Source | Defect | Failed | Canonical v0.1 decision | § |
|---|---|---|---|---|---|
| R53 | 03 §1.1 | C's token table is understated by ≥ 37.7%. | C | C's numbers are rejected. Token counts must use the published BPE protocol and include contracts. | 8.2 |
| R54 | 03 §1.4–1.5 | B writes each guard three times. A makes authors write inductive lemmas. | A, B | No `fails` tables and no `edit` blocks. `@sum` axioms remove the lemma tax. | 6.3 |
| R55 | 03 #2 | Error enums are copy-pasted. | A | Enum spread: `enum StreamErr { ..FrameErr, TooMany }`. | 7.1 |
| R56 | 03 #4; 07 | `with` is overloaded three ways; capability names are threaded everywhere. | A, C | Capabilities are **parameters**. `with` has one meaning: a scoped exclusive region. Capability bundles are caps with sub-cap fields. | 5.5, 7.2 |
| R57 | 03 #1 | Mixture of syntaxes (`and`/`or`/`not`, `:=`, `make`, headless impls). | B, C | A surface that matches Rust and Zig habits. Those forms are banned. | 1.4 |
| R58 | 03 #3 | Failure-rollback boilerplate. | all | Default failure frame (R32). | 6.1 |
| R59 | 03 #8 | Counterexamples dump whole arrays and raw 20-digit integers. | A, B, C | Sparse arrays, symbolic boundary integers, line plus byte spans, about 200 tokens per diagnostic. | 6.7 |
| R60 | 03 #3 | Common names (`err`, `ok`, `result`) reserved globally. | C | Only `err` is reserved, and only because the charter requires `ensures err` and LL(1) needs a keyword there. `result`, `error` and `old` are contextual. | 2 |
| R61 | 05 §1 | No reference values makes cursors, map entries and returned slices impossible. | A, B, C | `view struct`, borrowed returns `-> [u8] from p`, and projections `-> inout V from self` used through `with`. No lifetime parameters. | 5.4 |
| R62 | 05 §2 | Only one `try` per expression. | A | Any number of `try`s, evaluated left to right. | 7.1 |
| R63 | 05 §1 | No executable map. | A, B, C | std `Vec[T]` and `HashMap[K, V, const N]` with projection-based access. | 5.6 |
| R64 | 05 §2 | No `str` and no `b"…"`. | A, B | `str` view and `b"…"` (type `[u8; N]`). | 4.1 |
| R65 | 05 §3 | Guessed `bound` values become production crashes. | A, B | `decreases` alone bounds a `while`. `for` needs no bound. | 4.6 |
| R66 | 05 §2 | Traps, wildcards, UFCS collisions, the 4 GiB index cap. | A, C | `.expect("why")` counted by `bl audit`. `_` allowed in `.Err(_)`. `impl` blocks. `usize` is 64-bit. | 4.1, 7.1 |

### 1.5 Systems, type theory and concurrency (Audits 04, 06, 07)

| # | Source | Defect | Failed | Canonical v0.1 decision | § |
|---|---|---|---|---|---|
| R67 | 04 §2 | 1 MiB constructors build a stack temporary first. | A, C | **Result-slot rule** (in-place construction is guaranteed). `value_stack_max` = 64 KiB. `alloc.make(init)` constructs directly in the new block. | 5.2 |
| R68 | 04 §3 | Arithmetic edge cases and the half-open/closed range disagreement. | A, B, C | Complete arithmetic table. `a..b` is half-open everywhere. `for` invariants have defined semantics. | 4.2, 4.6 |
| R69 | 04 §4 | Linear ownership with `defer` and `errdefer`; double-close; leaks. | A, C | Ownership states Owned / Reserved / ErrReserved, checked on every ordinary exit. | 5.7 |
| R70 | 04 §4; 06 §2.7 | Handles from two pools with the same brand can be confused. | A, C | Handles carry pool **instance identity**. Exhausted slots are retired. | 5.6 |
| R71 | 04 #3 | Native layout, wire format and C ABI are mixed together. | A, C | No user FFI, no `@repr(C)`, no packed layouts. Wire formats use explicit codecs. | 5.2 |
| R72 | 04 #5 | `bound forever` service loops. | A, C | No `forever`. Services expose a bounded `step` that the host drives. | 7.5 |
| R73 | 04 #4 vs task | Should production assertions be strippable? | A | Default release keeps **every** check. Only `--verified` removes certified ones (task mandate). | 6.6 |
| R74 | 06 §2.1–2.2 | Overlapping conditional impls; associated types. | C | Closed coherence: no associated types, blanket, conditional, orphan or overlapping impls, and no specialization. | 4.7 |
| R75 | 06 §3 | Error widening compares names only. | C | A tag's identity is its name plus payload type. | 7.1 |
| R76 | 06 §4 | Comptime depends on runtime values; reflection bypasses privacy. | A, C | Comptime is hermetic, typed and metered. Reflection respects privacy. | 4.8 |
| R77 | 07 §1 | Ambient capability bundle; attenuation does not seize the parent; spawn copies the entry bundle. | A, C | Caps are a sealed sort, passed as parameters. Attenuation **seizes** the parent for a `with` region. | 7.2 |
| R78 | 07 §1 | No user attenuation in B; host grants can alias. | B | std narrowing operations. Each cap root is lent at most once at a time. The runtime rejects manifests with aliased grants. | 7.2 |
| R79 | 07 §2 | Cancellation drops linear results; spawn count is unbounded; a trap kills siblings. | A, B, C | Static `spawn` list of 1–64 items, **no cancellation**, the `join` block consumes every result. Traps are job-local in simulation. | 7.3 |
| R80 | 07 §2 | Blocking channels deadlock; no `select`. | A, C | Only non-blocking `Spsc` queues with linear ends. No `select`. | 7.4 |
| R81 | 07 §3 | 20 sources of DST nondeterminism (hash seeds, address order, RNG coupling, tie-breaks, floats, FFI, solver races). | all | Determinism rules D1–D15. | 7.6 |
| R82 | 07 #14 vs task | Floats. | — | Floats exist under a **canonical float mode**. They are banned from specs, `Eq`/`Ord`/`Hash` derives, map keys and libm calls. | 4.3 |

### 1.6 Rationale by cluster

- **Grammar (R01–R20).** B was the only grammar that parsed its own examples, and it got there by deleting features. v0.1 keeps A's feature set and gets B's determinism from three mechanisms. First, semicolons are mandatory and newlines carry no meaning. Second, the struct-literal parameter `⟨ns⟩` is threaded through every level. Third, bitwise operators cannot mix with arithmetic, and the grammar itself enforces that. Every remaining choice between alternatives is made on a single token.
- **Soundness (R21–R45).** B's rules are adopted: no `assume`, certificates are checked, refinements are nominal, only the owning module writes fields, and loans open left to right. They are added to A's expressive design: `int` specs, ghost state, `ensures`/`ensures err`. The VC encoding is made exact for machine semantics.
- **Speed (R46–R52).** The runnable path never waits on a solver. Debug builds compile one body per generic definition, and a descriptor ABI handles generic-sized locals. Caches hash exactly the inputs the compiler read.
- **Tokens and ergonomics (R53–R66).** The surface follows Rust habits so agents get it right on the first turn. `@sum` replaces induction lemmas. Second-class views and projections remove the "no reference values" wall without adding lifetimes.
- **Concurrency and determinism (R77–R82).** B's skeleton (sealed caps, a static job list, no cancellation, separate RNG streams) is extended with the attenuation and job-local trap rules from Audit 07.

### 1.7 Places where this Constitution overrides an audit recommendation

| Audit recommendation | Ruling | Why |
|---|---|---|
| 07 #14: ban floats | Floats are kept under a canonical float mode | The task requires `f32` and `f64`. IEEE-754 basic operations are deterministic once FP state is pinned, NaNs are canonicalized, and contraction, reassociation and libm are banned. |
| 04 #4: never strip authored asserts | Default release keeps all checks. Only `--release --verified` strips **certified** obligations | The task mandates this. Ordinary builds never change behaviour because of proofs (Audit 02). |
| 03 #3: do not reserve `err` | `err` is a keyword | The task requires `ensures err`. An identifier there would need LL(2). |
| 07 #4: no borrows into jobs | `in` and disjoint `inout` arguments are allowed in `spawn` | The parent cannot run between launch and join, and spawn loans are checked exactly like the arguments of one call, so no race is possible. |
| 05 #10: infer `bound` | Every `while` needs `decreases` or `bound`; inference is not done | TigerStyle bounds stay explicit. `decreases` alone is sufficient, and `for` needs neither. |
| 05: allow shadowing | Shadowing is banned | Counterexamples and specs name variables. Renaming costs about one token. |
| 05 #14: non-capturing `fn` values | Rejected | Audits 06 #13 and 07 #4 identify recursion and capture holes. Projections cover the main use case. |
| 05 #4: add `catch` | Rejected; use `match` | One way to handle errors. Audit 07 showed `catch` swallowing `Cancel`. |
| 08 D1: a block's value ignores `;` | Rust rule: an expression with no `;` before `}` is the value | It is LL(1) through `ExprTail`, and a non-void expression statement ending in `;` is a must-use error. |

---

## PART 2: BiggerLang v0.1 Canonical Specification Constitution (Single Source of Truth)

Normative words: **must**, **must not**, **may**. Error codes: `L` lexical, `P` parse, `R` resolve, `T` type, `O` ownership and exclusivity, `K` kinds and linearity, `C` comptime, `V` verification, `S` simulation.

### 1. Language identity and hard bans

#### 1.1 Identity

| Item | Value |
|---|---|
| Name | **BiggerLang** |
| Source extension | **`.bl`**, UTF-8. Identifiers and operators are ASCII; Unicode is allowed only inside string, character and comment text. |
| Binary interface summary | **`.blmeta`**, one per package |
| CLI | **`bl`** |
| Manifest | `bl.toml` |
| Simulation trace | `*.simtrace` |
| Package | **One directory is one package.** All `*.bl` files in it share one scope. Imports must form an acyclic graph (DAG). |

#### 1.2 CLI surface (normative)

`bl check` · `bl build` · `bl build --release` · `bl build --release --verified` · `bl verify` · `bl test` · `bl test --sim --seed N` · `bl test --sim --seeds K` · `bl test --sim --check` · `bl test --replay F.simtrace` · `bl test --conformance` · `bl fmt` · `bl audit` · `bl doc --llm` · `bl fix`

#### 1.3 Statement termination and canonical formatting

1. **Newlines are trivia.** There is no automatic semicolon insertion and no layout rule. Any token may be followed by any amount of whitespace, so every construct can span lines.
2. **`;` is mandatory** after these statements: `let`, `var`, `ghost let`, `ghost var`, assignments and compound assignments, expression statements, `return`, `fail`, `break`, `continue`, `assert`, and `defer`/`errdefer` when their operand is an expression. Also after the items `use`, `const`, `type` and `comptime assert`, after trait and cap method signatures, after trait law signatures, after struct `invariant` lines, and after each `spawn`.
3. **No `;` follows a construct that ends with `}`.** That covers `if`, `match`, `while`, `for`, `with`, `scope … join { }`, blocks, function and lemma bodies, and `struct`/`enum`/`trait`/`impl`/`cap` declarations.
4. **Block value.** An expression with no `;` immediately before the closing `}`, or a trailing `if`, `match`, block or `scope` statement, is the block's value. Any other block has value `void`. An expression statement ending in `;` must have type `void`; anything else is error T040 "unused value", and this is how `T ! E` results are made must-use.
5. **`bl fmt` output is canonical, and there is exactly one.**
   - 4-space indentation, 100-column limit, K&R braces, `} else {` on one line.
   - One statement per line.
   - Each contract clause on its own line, indented 4 spaces past `fn`. When clauses are present, the body's `{` goes on its own line; otherwise it ends the signature line.
   - Trailing comma if and only if the list spans more than one line.
   - Spaces around binary operators, none inside brackets.
   - Parentheses are kept as written.
   - A final `return e;` is rewritten to the tail expression `e`.
   - Loop clauses are ordered `invariant`*, then `decreases`, then `bound`.
   - Function bodies are limited to 70 lines (lint `F070`).

#### 1.4 Hard bans (v0.1)

| Banned | Replacement |
|---|---|
| Macros of every kind, preprocessors, user-defined attributes or derives | Typed `comptime`; closed `@derive` set |
| `<…>` generics, turbofish, `::` paths | `Name[T]`; `.` is the only path separator |
| ASI, significant newlines or indentation, block comments `/* */` | `;`; `//` and `///` |
| Lifetimes, reference or pointer types, address-of, stored references | Parameter modes, scoped views, `from` borrowed returns, `Pool` + `Handle` |
| `null` / `nil` | `?T` |
| Exceptions, unwinding, recoverable panics | `T ! E`. Defects trap deterministically. |
| Implicit numeric conversions, truthiness, implicit widening (two exceptions in §4.4 and §4.2) | `T(x)`, `T.exact`, `T.wrap`, `T.check` |
| Operator overloading, function overloading, default or named arguments, variadics | Named methods |
| Classes, inheritance, `dyn`, trait objects | `enum`, static traits |
| Closures, lambdas, function pointers, function-typed values | Traits, function items in `spawn`, projections |
| Recursion in executable code (direct, mutual, or through witnesses) | Bounded loops. Recursion only in `ghost fn` and `lemma`. |
| `loop`, unbounded `while`, `forever` | `for`; `while c decreases m` / `bound n`; host-driven `step` |
| Global mutable state, `static mut`, init hooks | State passed `inout`; `const` items |
| Ambient I/O, time, randomness, environment or allocation; ambient capability bundles | `cap` parameters |
| `async`/`await`, threads, atomics, locks, blocking channels, `select`, implicit cancellation | `scope … join`, non-blocking `Spsc` |
| Garbage collection, reference counting, implicit `Drop` or destructors | Value semantics, `defer`/`errdefer`, `linear` |
| `isize`; target-dependent integer widths | Fixed widths. `usize` is always 64 bits in v0.1. |
| User `unsafe`, user FFI, `@repr(C)`, packed layouts, transmute | Trusted std behind capabilities; explicit codecs |
| Runtime reflection; comptime that returns types or generates declarations | `meta.*` values at comptime |
| Associated types, specialization, blanket, conditional, orphan or overlapping impls, higher-kinded types, generic traits | Fixed trait signatures; one impl per (trait, type) pair |
| Tuples, tuple structs, anonymous structs, C unions, positional construction (`make`) | Named `struct`, named field literals |
| Shadowing (including predeclared names) | Rename |
| `assume`, user triggers, unbounded quantifiers | Bounded `forall` / `exists`, lemmas |
| Import cycles, glob imports, re-exports | Explicit `use` over a DAG |
| `and` / `or` / `not`, `:=`, postfix `?`, `catch`, `if let` | `&&` `||` `!`, `let`, prefix `try`, `match`, `let … else` |
| Float fast-math, FMA contraction, reassociation, libm transcendentals; floats in specs, derives or map keys | Canonical float mode (§4.3) |
| Per-process random hash seeds; ordering by address | Fixed hash keys; insertion or key order |
| Writable slice splitting | Element-wise APIs, `xs.swap(i, j)` |
| `@trusted` / `@affine` outside std | — |

### 2. Reserved keyword table (exactly 50)

#### 2.1 True keywords

| # | Keyword | Category | Used by production |
|---|---|---|---|
| 1 | `use` | items & modules | `Use` |
| 2 | `pub` | items & modules | `Item`, `ImplItem`, `Field` |
| 3 | `fn` | items & modules | `FnHead` |
| 4 | `struct` | items & modules | `StructDecl` |
| 5 | `enum` | items & modules | `EnumDecl` |
| 6 | `trait` | items & modules | `TraitDecl` |
| 7 | `impl` | items & modules | `ImplDecl` |
| 8 | `type` | items & modules | `TypeDecl` |
| 9 | `const` | items & modules | `ConstDecl`, `TParam` |
| 10 | `comptime` | items & modules | `Decl` (`comptime fn`, `comptime assert`) |
| 11 | `linear` | type modifiers | `Decl` (`linear struct`) |
| 12 | `view` | type modifiers | `Decl` (`view struct`) |
| 13 | `let` | bindings | `LetStmt` |
| 14 | `var` | bindings | `VarStmt` |
| 15 | `if` | control | `IfExpr`, `Arm` guard |
| 16 | `else` | control | `IfExpr`, `LetInit` |
| 17 | `match` | control | `MatchExpr` |
| 18 | `for` | control | `ForStmt`, `ImplDecl` |
| 19 | `in` | control | `ForStmt`, quantifiers, aggregates |
| 20 | `while` | control | `WhileStmt` |
| 21 | `bound` | control | `LoopClause` |
| 22 | `break` | control | `KwStmt`, `ArmBody` |
| 23 | `continue` | control | `KwStmt`, `ArmBody` |
| 24 | `return` | control | `KwStmt`, `ArmBody` |
| 25 | `try` | errors & cleanup | `Unary` |
| 26 | `fail` | errors & cleanup | `KwStmt`, `ArmBody` |
| 27 | `defer` | errors & cleanup | `KwStmt` |
| 28 | `errdefer` | errors & cleanup | `KwStmt` |
| 29 | `inout` | ownership & borrowing | `Param`, `Arg`, `RetType`, `WithStmt` |
| 30 | `take` | ownership & borrowing | `Param`, `Arg` |
| 31 | `copy` | ownership & borrowing | `Unary` |
| 32 | `from` | ownership & borrowing | `RetType` |
| 33 | `with` | ownership & borrowing | `WithStmt` |
| 34 | `cap` | capabilities & concurrency | `CapDecl`, `Param`, `Arg`, `RetType`, `WithStmt`, `ScopeStmt` |
| 35 | `scope` | capabilities & concurrency | `ScopeStmt` |
| 36 | `spawn` | capabilities & concurrency | `Spawn` |
| 37 | `join` | capabilities & concurrency | `ScopeStmt` |
| 38 | `requires` | specification | `Clause` |
| 39 | `ensures` | specification | `Clause` |
| 40 | `err` | specification | `Clause` (`ensures err`) |
| 41 | `invariant` | specification | `Invariant`, `LoopClause` |
| 42 | `decreases` | specification | `Clause`, `LoopClause` |
| 43 | `assert` | specification | `KwStmt`, `Decl` |
| 44 | `where` | specification | `TypeDecl` |
| 45 | `forall` | specification | `Atom` |
| 46 | `exists` | specification | `Atom` |
| 47 | `ghost` | specification | `Decl`, `ImplItem`, `KwStmt`, `Field` |
| 48 | `lemma` | specification | `L