# Adversarial Audit 03: Agent Ergonomics & Token Economy

**Bottom line:** None of the three proposals can be adopted as-is without burning LLM repair turns and inflating $\mathbb{E}[T_{\text{verified}}]$.
- **Proposal C** claims a 37.6% token reduction in its §8 benchmark table using numbers that are **mathematically impossible** under `cl100k_base` / `o200k_base` pre-tokenization (under-reporting its own code by **38%–42%**), quietly drops the array-frame postcondition on `Ring.push` so FIFO preservation cannot verify, violates its own "Zero TIMTOWTDI" law in 5 places, and introduces a Rust/Go/Python syntactic chimera (`fn`/`struct`/`match` + `:=` + `and`/`or`/`not` + mandatory `by bits { ... }`) whose own §8 examples **fail to parse** under its §3.1 EBNF grammar.
- **Proposal B** achieves fast compilation by turning every function body into an **edit-anchor and token-duplication disaster**: every guard is written twice (`fails .Tag if P;` in the signature + `if P { fail .Tag; }` in the body) and a third time in `edit r before P { set ... } after Q;` with manual `let` snapshots, lacks a `for` loop, bans named struct construction in favor of positional bug-magnet `make Ledger(id, source, target)`, and strips parameter lists/types from `impl` blocks (`less { return u16(x) < u16(y); }`).
- **Proposal A** has the cleanest, most self-consistent LL(1) grammar, best contract separation (`ensures` vs `ensures fail`), and highest-probability pretrained priors (`let`/`var`, `&&`/`||`/`!`), but **blows the token budget by 2.2×** in §8 by forcing agents to hand-write Tier-2 inductive prefix-sum lemmas (`lemma sum_update`) and `ghost let` snapshots for routine state transitions, overloading `with` for three different constructs, and relying on Go-style lexical ASI that breaks multi-line signature wrapping.

---

## 1. Dishonest or Noisy Syntax: Hidden Verbosity & Benchmark Audit

### 1.1 Mathematical Proof that Proposal C's §8 Token Table Is Understated by 38%–42%

In `cl100k_base` and `o200k_base`, the regex pre-tokenizer runs *before* byte-pair merging:
$$\texttt{pat} = \texttt{r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[\^{}\backslash r\backslash n\backslash p\{L\}\backslash p\{N\}]?\backslash p\{L\}+|\backslash p\{N\}\{1,3\}| ?[\^{}\backslash s\backslash p\{L\}\backslash p\{N\}]+[\backslash r\backslash n]*|\backslash s*[\backslash r\backslash n]+|\backslash s+(?!\backslash S)|\backslash s+"}$$
Because `tiktoken` encodes each regex match independently and BPE **never merges across regex pre-tokenizer boundaries**, the number of regex pre-tokenizer matches is a **strict mathematical lower bound** on the `cl100k_base` token count (actual token counts are 6%–10% higher where punctuation runs like `):`, `],`, or compound identifiers split further).

Running the exact `cl100k_base` pre-tokenizer regex on the comment-stripped §8 code blocks of Proposals A, B, and C reveals:

| Worked Example (Comment-Stripped) | Proposal A (`min cl100k` / LOC / chars) | Proposal B (`min cl100k` / LOC / chars) | Proposal C Actual (`min cl100k` / LOC / chars) | Proposal C Claimed (§8 Table) | Proposal C Under-Report Error |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **(a) Bounded Ring Buffer** | `>= 623` (73 LOC / 2,077 B) | `>= 469` (48 LOC / 1,241 B) | **`>= 411`** (40 LOC / 1,120 B) | `238 / 240` | **Understated by $\ge 42.1\%$** |
| **(b) Ledger Transfer** | `>= 1,081` (103 LOC / 3,952 B) | `>= 375` (40 LOC / 1,223 B) | **`>= 322`** (28 LOC / 1,041 B) | `206 / 208` | **Understated by $\ge 36.0\%$** |
| **(c) Binary Frame Parser** | `>= 812` (85 LOC / 2,699 B) | `>= 334` (37 LOC / 1,010 B) | **`>= 420`** (35 LOC / 1,266 B) | `274 / 277` | **Understated by $\ge 34.8\%$** |
| **Combined Suite Total** | **`>= 2,516`** (261 LOC / 8,728 B) | **`>= 1,178`** (125 LOC / 3,474 B) | **`>= 1,153`** (103 LOC / 3,427 B) | `718 / 725` | **Understated by $\ge 37.7\%$** |

**What happened in Proposal C:** Proposal C copied the `1,151 / 1,161` Rust+Verus baseline from `research/06-agent-token-design.md` §5, expanded the three BiggerLang programs with extra `enum` declarations, `assert` pairs, `body_size` helper contracts, and four `by bits { ... }` blocks (growing them to $\ge 1,153$ tokens, ~1,255 actual `cl100k` tokens), and then fabricated numbers (`238`, `206`, `274`) lower than `research/06`'s smaller `816`-token snippets.

### 1.2 Where Each Proposal Hides Verbosity or Cheats on Contracts

1. **Proposal C cheats on `Ring.push` verification to save ~22 tokens (§8.1):**
   - In Proposal C §8.1, `push(inout r: Ring, x: u32)` has the postcondition:
     ```bl
     ensures ok == (old(r.len) < 4),
             ok ==> r.len == old(r.len) + 1 and r.head == old(r.head) and
                    r.buf[(old(r.head) + old(r.len)) % 4] == x,
             not ok ==> err == .Full and r == old(r)
     ```
   - Because `r` is passed `inout`, the caller's entire `r` (including `r.buf[0..4]`) is havoced across the call. Proposal C **omits the array frame condition** stating that previously pushed slots of `r.buf` are preserved (which Proposal A proves via `ensures forall i in 0..old(self.count): self.at(i) == old(self.at(i))` and Proposal B proves via `ensures r.buf == store(old(r.buf), (old(r.head) + old(r.len)) % 4, x)`). Under Proposal C's contract, calling `push(inout r, 10)` then `push(inout r, 20)` then `pop(inout r)` **cannot prove that `pop` returns `10`**!
2. **Proposal C's UFCS ban on inherent `impl` blocks (§1.3 Law 4) secretly explodes tokens on generic types:**
   - Proposal C claims omitting `impl Type { ... }` saves wrapper boilerplate, and demonstrates this in §8.1 by **hardcoding `Ring` to a non-generic `[u32; 4]`** instead of implementing the requested generic `RingBuf[T, N]`.
   - On a generic type `Ring[T, const N: Cap]` with 5 functions (`new`, `slot`, `at`, `push`, `pop`), banning `impl[T, const N: Cap] Ring[T, N] { ... }` forces repeating `[T, const N: Cap](inout r: Ring[T, N], ...)` on every function signature—costing **523 min-BPE tokens** vs **496 min-BPE tokens** with an `impl` block (**+27 net tokens burned** for 5 methods, and +14 tokens for every additional method).
   - Worse, allowing both `push(inout r, x)` and `r.push(x)` (where `r.push(x)` hides the mandatory `inout` call-site marker!) violates Proposal C's own Law 1 (Zero TIMTOWTDI) and hides in-place mutation at the call site.
3. **Proposal C's single-clause `ensures` (`ok == ...`, `ok ==> ...`, `not ok ==> ...`) is MORE verbose than Proposal A's `ensures` / `ensures fail`:**
   - Measuring `Ring.push` head-to-head (including Proposal A's full `forall` FIFO preservation clause that Proposal C omitted):
     - **Proposal A `push`**: **136 min-BPE tokens** (14 lines, full FIFO proof).
     - **Proposal C `push`**: **158 min-BPE tokens** (13 lines, missing FIFO proof).
     - **Proposal B `push`**: **170 min-BPE tokens** (16 lines, full FIFO proof).
   - Proposal C burns 22 more tokens than Proposal A on `push` while proving less, because C forces every fallible function to repeat `ok == (...)`, `ok ==> ... and ...`, and `not ok ==> err == .Tag and ...` with deep hanging-indent whitespace instead of separating success `ensures` from failure `ensures fail`.
4. **Proposal B's Triple-Duplication Tax (`fails .Tag if` + `if ... fail` + `edit ... before ... after`):**
   - In Proposal B §8.B (`transfer`), every precondition and postcondition is written **three times**:
     1. In the signature decision table (`fails .Funds if n > l.source; fails .Overflow if n > u64.max - l.target; ensures ...`);
     2. In the entry guard cascade (`if n > l.source { fail .Funds; } if n > u64.max - l.target { fail .Overflow; }`);
     3. In the mandatory `edit` block (`let a = l.source; let b = l.target; edit l before n <= l.source && n <= u64.max - l.target { set l.source = a - n; set l.target = b + n; } after l.source == a - n && l.target == b + n;`).
   - Over **42% of the body tokens** in Proposal B's `push`, `pop`, and `transfer` are pure `let`-snapshot + `edit ... before ... after` + `set` ceremony. Proposal B only kept its total §8 token count down (`1,178`) by **simplifying the problem statements** (a 2-field `Ledger { source, target }` with no accounts collection or status enum, and a 16-byte ASCII frame check instead of bit-packed frame headers).
5. **Proposal A's Tier-2 Inductive Lemma Tax (`lemma sum_update` + `ghost let` threading):**
   - Proposal A's §8(b) `ledger.bl` consumes **>= 1,081 min-BPE tokens** (103 comment-stripped lines)—**3.3× larger than B and C**—because it models a 1,024-account array and forces the author to write a recursive `ghost fn sum`, an inductive `lemma sum_update` with `decreases n`, and manual `ghost let before = l.accounts` / `ghost let mid = l.accounts` snapshots inside `apply`. Requiring LLMs to synthesize inductive array-prefix lemmas for point updates will collapse turn-1 verified `pass@1`.
6. **Proposal A's Error-Enum Copy-Paste & Capability Threading Tax:**
   - Because Proposal A's `ErrType = TypePath | "{" List⟨Ident⟩ "}"` cannot compose or union existing error enums, `ledger.bl` (§8b) has to copy-paste all 5 variants of `TransferErr` into `ExecErr`:
     ```bl
     pub enum TransferErr { SameAccount, ZeroAmount, Frozen, Insufficient, Overflow }
     pub enum ExecErr { SameAccount, ZeroAmount, Frozen, Insufficient, Overflow, JournalFull }
     ```
   - Similarly, Proposal A's `with Clock, Rng, Net, Disk, Alloc, Task` and Proposal C's `uses [Clock, Rng, Net, Disk, Alloc, Task]` provide no capability-set alias (`type AppCaps = ...` or `cap bundle`), forcing every helper in an application call graph to repeat 5–8 capability names on every signature.
7. **Awkward Pool/Handle Indexing in Proposal C vs Proposal A:**
   - Proposal A indexes pools directly as places (`pool[h].val += 1` with VC `pool.live(h)`).
   - Proposal C (§4.4) requires `(try nodes.get(h)).val` for reads and a closure callback `try nodes.update(h, |inout n| { n.val += 1 })` for writes—burning 14 tokens for a single field increment and using a closure syntax (`|inout n| { ... }`) that **does not even exist in Proposal C's §3.1 grammar**!

---

## 2. Hallucination Magnets, Pretrained-Prior Traps & Grammar Bugs

Frontier coding LLMs have overwhelming pretrained priors from Rust, Go, Zig, TypeScript, and Python. When a language's outer frame looks like Rust (`fn`, `pub`, `struct`, `enum`, `trait`, `impl Trait for Type`, `match`, `->`), departing from Rust/C/Go priors on basic expressions and statements guarantees turn-1 syntax errors.

### 2.1 Turn-1 Hallucination Magnets in Proposal C

1. **The Rust/Python/Go Chimera Trap (`and`/`or`/`not` + `:=` inside `fn ... -> ... {}`):**
   - Proposal C uses Rust item syntax (`fn`, `pub`, `struct`, `enum`, `match x { .A => ... }`), bans `&&`, `||`, and prefix `!` in favor of Python's `and`, `or`, `not`, and bans `let` in favor of Go's `x := expr` (while still requiring `=` in `const x: T = e`, `var x: T = e`, and `guard .Some(v) = e`).
   - Even `research/06-agent-token-design.md` §5 (the Wave 1 token-economy paper!) wrote `&&`, `||`, and `!ok` in its BiggerLang reference snippets.
   - In `cl100k_base` and `o200k_base`, ` &&` (1 token) vs ` and` (1 token), ` ||` (1 token) vs ` or` (1 token), and `!x` (1 token for `!`) vs `not x` (1 token for `not` + space) save **zero BPE tokens** while guaranteeing turn-1 parse failures whenever an LLM emits `&&`, `||`, `!`, or `let`.
2. **Global Reservation of Common Variable Names (`err`, `ok`, `result`, `old`, `all`, `any`, `in`):**
   - Proposal C §2.2 reserves `err`, `ok`, `result`, `old`, `all`, `any`, and `in` as expression keywords across the entire language. Every LLM trained on Go, Rust, or Zig routinely writes `err := ...`, `ok := ...`, or `result := ...` in ordinary function bodies—all of which are hard syntax errors in Proposal C.
3. **Mandatory `by bits { ... }` Around Trivial Bit Shifts/Masks (§5.2, §8.3):**
   - In Proposal C's `parser.bl`, extracting a 4-bit version requires `if by bits { src[at] >> 4 } != 1 { fail .BadVersion }` (`by bits` appears 4 times in 35 lines). Any LLM writing standard systems code `if (src[at] >> 4) != 1` fails compilation on turn 1. Proposal A solves this cleanly at the compiler level by normalizing constant shifts (`>> k`, `<< k`) and power-of-2 masks (`& (2^k - 1)`) into `QF_LIA` `div`/`mul`/`mod` automatically.
4. **The `ensures ok ==> P, Q` Comma Precedence Trap:**
   - In Proposal C (`ContractSpec ::= 'ensures' ExprList`), `ensures` takes a comma-separated list of expressions. If an agent writes:
     ```bl
     ensures ok ==> a.bal == old(a.bal) - n,
             b.bal == old(b.bal) + n
     ```
     with a `,` instead of `and`, the second line is parsed as an **unconditional** postcondition required on the **error path (`not ok`) as well**, causing an opaque SMT verification failure.
5. **Proposal C's §3.1 Grammar Rejects Its Own §4–§8 Examples (5 Formal Grammar Bugs):**
   - **Broken `Semi` (ASI) Rule:** §3.1 defines `Semi ::= ';' | NEWLINE_AFTER_CLOSER` (where closers are `Ident`, `Lit`, `)`, `]`, `}`). In `FnDecl`, `ContractSpec`, `ForStmt`, `WhileStmt`, and `StructMember`, the EBNF does **not** permit `Semi` after `ReturnSig`, `UsesClause`, `ContractSpec`, loop headers, or `invariant Expr`. Every multi-line function signature, contract, struct invariant, and loop in §8 ends a line with an `Ident`, `Lit`, `)`, or `]`, emitting a lexer `Semi` token that causes an immediate parse error under §3.1.
   - **`Arg` vs `PrefixOp` LL(1) Conflict:** §3.1 defines `PrefixOp ::= '-' | '~' | 'not' | 'try' | 'take' | 'inout' | 'set' | 'copy'` AND `Arg ::= ( Ident ':' )? ( 'inout' | 'take' | 'set' )? Expr`. Because `Expr` derives `PrefixOp`, `Arg` has a blatant `FIRST/FIRST` conflict on `'inout'`, `'take'`, and `'set'`, and `PrefixOp` illegally allows `-inout take x` inside arbitrary expressions.
   - **`TypeOrConst ::= Type | ConstExpr` LL(1) Conflict:** Both `Type` and `ConstExpr` start with `Ident` and `'('`.
   - **Unparseable Closures & `@` Intrinsics:** `|inout n| { n.val += 1 }` (§4.4) and `@fields(T)` / `@size(f.ty)` (§7.3) have no productions in §3.1.

### 2.2 Turn-1 Hallucination Magnets in Proposal B

1. **No `for` Loop, No `+=`/`-=`, and Mandatory `set` / `do` Keywords:**
   - Every LLM writes `for i in 0..n` and `i += 1`. Proposal B bans both, forcing `var i: u32 = 0; while i < n bound 16 invariant ... decreases n - i; { ... set i = i + 1; }` and `do log(x);`.
2. **Positional `make Type(a, b, c)` Instead of Named Struct Literals `Type { a, b, c }`:**
   - In `make Ledger(id, source, target)` (§8.B), `source` and `target` are both `u64`. Swapping them (`make Ledger(id, target, source)`) is a silent logic bug that named fields (`Ledger { id, source, target }`) prevent by construction.
3. **Headless `impl` Methods (`less { return u16(x) < u16(y); }`):**
   - Proposal B's `impl` grammar (`"impl" Q "for" ty "{" (id block)+ "}"`) forbids `fn`, parameter lists, and return types in `impl` blocks. Every LLM will write `fn less(x: Port, y: Port) -> bool` on turn 1 and hit a syntax error.
4. **Bespoke `view v = b from s count n { ... }` Statement & `all(k, 16, ...)` (`N <= 32`) Cap:**
   - Replacing `b[s..s+n]` with a 4-keyword statement block and capping quantifiers at compile-time `N <= 32` makes normal protocol buffers (`N = 1024`) unspecifiable.

### 2.3 Turn-1 Hallucination Magnets in Proposal A

1. **Top-Level `let` Instead of `const` (`pub let PAYLOAD_MAX: u32 = 1024`):**
   - In Rust and Zig, item-level `let` is a syntax error; constants use `const`.
2. **Indistinguishable Type vs. Value Generic Parameters (`[T, N: Cap]`):**
   - In Proposal A (§7.1), `[X: B]` is a type parameter if `B` is a trait and a value parameter if `B` is a type. Without `const N: Cap`, neither the parser nor an agent reading a signature in isolation knows whether `N` is a type or a constant integer.
3. **Three-Way Overloading of `with`:**
   - Proposal A uses `with` for (a) signature capability sets (`fn f() with Clock`), (b) dynamic capability handler overrides (`with Clock = SimClock.at(0) { ... }`), and (c) local variable RAII bindings (`with s = Task.scope() { ... }`). Worse, (b) and (c) share the identical syntax `with Ident = Expr { ... }`, making it impossible to tell locally whether `Ident` overrides a capability trait or introduces a local variable.
4. **Lexical ASI Traps on Multi-Line Signatures:**
   - Because Proposal A's scanner inserts `SEMI` after `Ident`, `Literal`, `)`, `]`, or `}` regardless of bracket/signature context, wrapping a long function signature across lines before `->`, `!`, or `with` inserts an illegal `SEMI` inside `FnDecl`.

---

## 3. Context-Window & Edit-Anchor Ergonomics

### 3.1 Understanding a Function from Its Signature Alone

| Requirement | Proposal A | Proposal B | Proposal C | Winner & Why |
| :--- | :--- | :--- | :--- | :--- |
| **Receiver type visible on `fn` line?** | **No** inside `impl[T, N: Cap] RingBuf[T, N]` (`self` omits type; header may be 60 lines up). | **Yes** on free fns (`mut r: Ring`), **No** in `impl` (`less { ... }` hides all params!). | **Yes** on UFCS fns (`inout r: Ring`), **No** on generic types where UFCS repeats type params. | **Explicit receiver or `self: Type` / short `impl`**: never strip parameter types in `impl` (ban B's headless `impl`). |
| **Type vs. const generic clarity?** | **Poor**: `[T, N: Cap]` requires looking up `Cap` to know `N` is a `u32`. | **Poor**: `[T: type, N: Cap]` uses lowercase `type` keyword vs `Q`. | **Excellent**: `[T: Ord, const N: u32]` is 100% self-describing. | **Proposal C (`const N: Type`)**. |
| **Mutation & ownership clarity?** | **Excellent**: `inout`, `take` at both decl and call site. | **Good**: `mut`, `take`, `cap` at both decl and call site. | **Mixed**: `inout`, `take`, `set`, but UFCS `r.push(x)` hides `inout` at call site. | **Proposal A (`inout` / `take`)**. |
| **Contract outcome separation?** | **Excellent**: line-per-clause `requires`, `ensures`, `ensures fail`. | **Verbose**: `requires`, `fails .Tag if`, `ensures`, `onerror`. | **Poor**: comma-separated `ensures` mixing `ok ==`, `ok ==>`, `not ok ==>`. | **Proposal A (`requires` / `ensures` / `ensures fail`)**. |

### 3.2 Single-Function Edit-Anchor Ergonomics (`str_replace` / Diff Safety)

- **Proposal B is hostile to partial edits:** Changing a validation condition or field update in `transfer` requires coordinated edits across **4 locations** in the same function (`fails .Tag if`, `ensures`, `if ... { fail .Tag; }`, and `let` snapshots + `edit ... before ... after`).
- **Proposal C's comma-chained `ensures` and `:=` hurt line-atomic diffs:** Adding/removing a postcondition in C requires editing the trailing comma of the neighboring line and adjusting 10–17 spaces of hanging indentation. In Proposal A, every `requires`, `ensures`, and `ensures fail` is a self-contained line starting with its keyword—an agent can insert, delete, or replace a single clause with zero impact on adjacent lines.

### 3.3 Counterexample JSONL Context-Window Audit

| Metric / Property | Proposal A (§5.6) | Proposal B (§5) | Proposal C (§5.3) |
| :--- | :---: | :---: | :---: |
| **Raw / Minified Token Count (`cl100k`)** | `>= 171` / `>= 165` | **`>= 159`** / **`>= 159`** | `>= 468` (34 lines!) / `>= 327` |
| **Includes line numbers in `span`?** | **No** (bytes only `[812,851]`) | **No** (bytes only `[318,351]`) | **Yes** (`"bytes"` + `"lines"`) |
| **Trace token efficiency** | **High**: only taken state updates + `<exit>` | **Too terse**: `["entry","edit","return"]` (no lines/vals) | **Bloated**: dumps non-taken branches + full source text |
| **Boundary integer formatting** | Minimized small ints | Minimized small ints | **Broken**: dumps `18446744073709551610` (7 BPE tokens × 3) |
| **Large array (`[Account; 1024]`) protection?** | **Fails** (dumps full array `"items":[0,7,9,0]`) | **Fails** (dumps `"buf":[0,0,0,0]`) | **N/A** (no array in example, no sparse rule) |

**Critical Context-Window Vulnerability Across All Three Proposals:** None of A, B, or C caps array/slice serialization in counterexample witnesses. In Proposal A's `ledger.bl` (`accounts: [Account; 1024]`) or `frame.bl` (`items: [Frame; 256]`), dumping a counterexample witness in the schema of §5.6 (`"items":[...]`) will emit **1,024 JSON objects (~15,000 tokens) per failed VC**, instantly blowing the agent's context window. Counterexamples **must** use sparse index projections (`{"len": 1024, "at": {"0": ..., "1": ...}, "_": ...}`).

---

## 4. Side-by-Side Comparison of the 3 Worked Examples (A vs. B vs. C)

### Example 1: Bounded Ring Buffer (`RingBuf` / `Ring`)

| Dimension | Proposal A (`ring.bl`) | Proposal B (`Ring`) | Proposal C (`ring.bl`) |
| :--- | :--- | :--- | :--- |
| **Generality** | Generic `RingBuf[T, N: Cap]` (`N <= 1,048,576`) | Hardcoded `[u32; 4]` | Hardcoded `[u32; 4]` |
| **Comment-Stripped Size** | 73 LOC / 2,077 chars / **`>= 623` tokens** (incl. `@test`) | 48 LOC / 1,241 chars / **`>= 469` tokens** | 40 LOC / 1,120 chars / **`>= 411` tokens** |
| **`push` Function Only** | **14 LOC / `>= 136` tokens** | 16 LOC / `>= 170` tokens | 13 LOC / `>= 158` tokens |
| **Proves FIFO preservation of existing elements?** | **YES** (`forall i in 0..old(self.count): self.at(i) == old(self.at(i))`) | **YES** (`r.buf == store(old(r.buf), ..., x)`) | **NO** (omitted! `r.buf` other slots unframed) |
| **Turn-1 LLM Pass@1 Risk** | High pass@1 (familiar Rust-like syntax; minor risk on `[T, N: Cap]`) | Low pass@1 (`make Ring(...)`, `edit r before ... set ... after`) | Low pass@1 (`and`/`not`, `:=`, broken `Semi` grammar, missing frame) |

**Winner on Example 1:** **Proposal A's `push`/`pop` structure** (`136` tokens for `push`—cheaper than both B's `170` and C's `158` while being generic over `[T, const N: Cap]` and proving full FIFO element preservation).

### Example 2: Verified Ledger Transfer (`ledger.bl`)

| Dimension | Proposal A (`ledger.bl`) | Proposal B (`Ledger`) | Proposal C (`ledger.bl`) |
| :--- | :--- | :--- | :--- |
| **Problem Modeled** | 1,024-account array + linear `Grant` + `Auth`/`Journal`/`Clock` capabilities | Toy 2-field struct `Ledger { id, source, target }` + `cap grant: Debit` | Pairwise `transfer(inout a: Account, inout b: Account, n: u64)` |
| **Comment-Stripped Size** | 103 LOC / 3,952 chars / **`>= 1,081` tokens** | 40 LOC / 1,223 chars / **`>= 375` tokens** | 28 LOC / 1,041 chars / **`>= 322` tokens** |
| **Conservation Proof** | Heavy Tier-2 recursive `sum` + inductive `lemma sum_update` | `u128` cast in QF_BV (`u128(l.source) + u128(l.target)`) | Clean Tier-1 `int` spec (`a.bal + b.bal == old(a.bal) + old(b.bal)`) |
| **Reuses Pure Validation Fn in Spec?** | **YES** (`can_transfer` used in `validate` & `apply`) | **NO** (duplicates 4 `fails .Tag if` lines in body) | **YES** (`can_transfer` used in `ensures`) |

**Winner on Example 2:** **Proposal C's architectural decomposition** (pairwise `inout a: Account, inout b: Account` where the linear-time exclusivity checker guarantees `a` and `b` are disjoint accounts without needing Proposal A's 1,024-slot inductive array lemma `sum_update`, combined with Proposal A's `&&`/`||`/`!` operators and `ensures` / `ensures fail` clauses).

### Example 3: Bounded Binary Frame Parser (`frame.bl` / `parser.bl`)

| Dimension | Proposal A (`frame.bl`) | Proposal B (`Frame`) | Proposal C (`parser.bl`) |
| :--- | :--- | :--- | :--- |
| **Wire Protocol Parsed** | 4-byte bit-packed header (`magic`, `version:4`, `flags:4`, `be16 len <= 1024`) + `checksum` + `parse_all` stream loop | Toy 1-byte length (`n <= 16`) + 7-bit ASCII loop (`payload[i] <= 127`) | 4-byte bit-packed header (`version:4`, `channel:12`, `len:12 <= 1024`) |
| **Comment-Stripped Size** | 85 LOC / 2,699 chars / **`>= 812` tokens** (3 fns + stream loop) | 37 LOC / 1,010 chars / **`>= 334` tokens** (1 fn) | 35 LOC / 1,266 chars / **`>= 420` tokens** (3 fns) |
| **Single-Frame Parse Only** | **22 LOC / `>= 238` tokens** (`parse_frame` + `be16`) | 26 LOC / `>= 334` tokens (`parse`) | 35 LOC / `>= 420` tokens (`body_size` + `valid_packet` + `parse`) |
| **Bitwise Handling** | **Automatic**: `src[at + 1] >> 4` and `& 0x0F` normalize to `div 16` / `mod 16` in `QF_LIA` | Entire solver is `QF_AUFBV` (dodged bit extraction in example) | **Noisy**: 4 manual `by bits { ... }` blocks |

**Winner on Example 3:** **Proposal A (`parse_frame`)** wins decisively (**238 min-BPE tokens** vs Proposal C's **420 min-BPE tokens** for the same 4-byte bit-packed header extraction), because Proposal A normalizes constant shifts/masks automatically instead of forcing four `by bits { ... }` blocks and two helper functions.

---

## 5. Verdict & Binding Requirements for BiggerLang v0.1

To minimize $\mathbb{E}[T_{\text{verified}}]$—maximizing turn-1 verified `pass@1` while keeping source and diagnostic tokens minimal—BiggerLang v0.1 **must adopt Proposal A's core grammar and verification semantics, amended with Proposal C's `const` generic syntax, `.blmeta` / diagnostic spans, and the 12 binding rules below**:

### NON-NEGOTIABLE AGENT-ERGONOMICS & CANONICAL-SYNTAX RULES (v0.1)

1. **Preserve High-Prior Rust/C/Zig Lexical Muscle Memory (Ban Proposal C's Python/Go Chimera and Proposal B's Ceremony):**
   - **Bindings:** Use `let x = expr` (immutable), `var x = expr` (mutable), and `const NAME: Type = expr` (item-level compile-time constant). **Ban** `x := expr`, **ban** item-level `let` (Proposal A flaw), and **ban** `set x = y` / `do f()` / `edit ... before ... after` (Proposal B flaw).
   - **Boolean & Relational Operators:** Use `&&`, `||`, `!` (in expressions), `==`, `!=`, `<`, `<=`, `>`, `>=`, and `==>` (implication in specs). **Ban** word operators `and`, `or`, `not`.
   - **Struct Construction:** Use named field initialization `Point { x: 0, y: 0 }` (with field punning `Point { x, y }`). **Ban** positional `make Point(0, 0)` (Proposal B flaw).
2. **Enforce True "One Canonical Form" (Eliminate All Duplicate Spellings):**
   - **Generics:** Use `[T: Bound, const N: Type]` everywhere. `const` is **mandatory** on value generic parameters so `[T: Ord, const N: Cap]` is syntactically unambiguous without symbol-table lookup (fixing Proposal A's `[T, N: Cap]` ambiguity).
   - **Slices & Arrays:** Use `[T; N]` for fixed-size value arrays and **one** slice view spelling (`[]T` or `[T]`, never both `[]u8` and `Bytes` as in Proposal C). Use range slicing `buf[lo..hi]` (ban Proposal B's `view v = b from s count n`).
   - **Methods & Calls:** Keep inherent `impl[T, const N: Cap] Type[T, N] { ... }` for methods and require `self` / `inout self` / `take self`. **Ban** dual call-site UFCS (`push(inout r, x)` vs `r.push(x)`) and **ban** optional named arguments at call sites (Proposal C flaw). Every `impl` method **must** write its full `fn name(params) -> Ret` signature (ban Proposal B's headless `impl` blocks).
   - **Errors:** Use `-> T ! E` (and `! E` when the success type is unit—ban Proposal B's mandatory `-> unit ! E`), `fail .Variant`, and prefix `try expr`. **Ban** Proposal C's second inline handler `catch |e| { ... }` in favor of canonical `match`. Allow error enum composition `enum ExecErr = TransferErr | { JournalFull }` so error variants are never copy-pasted across enums (fixing Proposal A's `TransferErr`/`ExecErr` duplication).
3. **Line-Atomic, Outcome-Split Contracts (Ban Proposal C's `ok ==>` Comma Chains & Proposal B's `fails .Tag if` Duplication):**
   - Use separate clause keywords: `requires <expr>`, `ensures <expr>` (holds on `.Ok` path; binds contextual `result`), and `ensures fail <expr>` (holds on `.Err` path; binds contextual `error`).
   - **Default Error Frame:** Unless an `inout` parameter `x` is explicitly constrained inside an `ensures fail` clause, the verifier **automatically conjoins `ensures fail x == old(x)`** (strong failure rollback obligation by default, eliminating the repetitive `ensures fail self == old(self)` / `onerror r == old(r)` boilerplate in 95% of fallible functions).
   - **Contextual Spec Identifiers Only:** `result`, `error`, and `old` are contextual bindings inside contract clauses—**never** global lexer keywords that forbid naming local variables `err`, `ok`, or `result` in executable code (fixing Proposal C's keyword pollution).
4. **Disentangle `with` / `uses` and Provide Capability Aliases:**
   - Use distinct keywords for the three distinct concepts Proposal A overloaded onto `with`:
     - Signature capability clause: `uses [Clock, Net]` (or `with Clock, Net`), supporting package-level capability aliases (`pub cap set StorageCaps = [Disk, Clock, Log]`) so helpers do not repeat 6 capability names.
     - Capability handler injection: `with Clock = SimClock.at(0) { ... }`.
     - Structured concurrency scope: `scope s { ... }` (fixing Proposal A's ambiguous `with s = Task.scope()`).
5. **Automatic Bitwise Normalization in Tier-1 `QF_LIA` (Ban Mandatory `by bits { ... }` on Constant Shifts/Masks):**
   - The Tier-1 VC normalizer **must** automatically lower `x >> k`, `x << k`, `x & (2^k - 1)`, and disjoint bit-packings `(T(hi) << k) | T(lo)` (where `k` is a constant literal and Tier-0 range analysis proves `0 <= lo < 2^k`) into `QF_LIA` `div`/`mul`/`mod`/`+`. Reserve `@bits` (function attribute) or `by bits` strictly for non-constant bit manipulation.
6. **Built-In Collection Spec Reducers (`Seq.sum`, `Seq.count`, `store`) to Eliminate Tier-2 Induction Boilerplate:**
   - Provide standard built-in SMT axiomatized spec functions on arrays/slices (`arr.sum(lo..hi)`, `arr.count(lo..hi, v)`) with built-in single-element point-update framing axioms (`a[k] = v ==> a.sum(0..N) == old(a.sum(0..N)) - old(a[k]) + v`). Agents must **never** have to write recursive `ghost fn sum` and `lemma sum_update` boilerplate (Proposal A §8b) for single-slot balance updates.
7. **Continuation-Safe ASI or Explicit Semicolons:**
   - If Go-style lexical ASI is used (Proposal A §3.1), `FnDecl` and `LoopTail` **must** allow newlines before `->`, `!`, `uses`/`with`, `requires`, `ensures`, `invariant`, `decreases`, and `{` (either by suppressing `SEMI` when the next token is a signature/contract continuation keyword or by accepting optional `SEMI` between signature segments).
8. **Token-Bounded, Sparse Counterexample JSONL (`< 200` Tokens per Diagnostic):**
   - `bl check --json` and `bl verify --json` **must** emit true single-line JSONL containing both `"bytes": [lo, hi]` and `"lines": [start, end]` in `span`.
   - **Sparse Array Witness Rule:** Arrays and slices in `witness` / `cex` must emit **only** the indices accessed along the counterexample trace (max 4 elements + `"_"` default), never full `[T; 1024]` dumps.
   - **Symbolic Boundary Formatting:** Integers within $64$ of $2^w - 1$ or $2^{w-1}$ must be formatted alongside their symbolic offset (e.g., `"u64.MAX - 5"`), never solely as raw 20-digit decimal strings (`18446744073709551610`).
   - **Compact Trace Rule:** Emit only taken branches and state-mutating statements leading to the failure, never full source-line text strings that duplicate the file already in the agent's context window.