# Research 05: Best Modern Language Features

BiggerLang synthesizes proven mechanisms from 15 modern languages while ruthlessly discarding features that degrade compilation speed, decidable verification, deterministic execution, or LLM token efficiency. Every design choice is filtered through six constraints: **LL(1) parseability**, **Go-speed incremental compilation**, **SMT-decidable verification**, **TigerStyle explicit safety**, **deterministic simulation testing (DST)**, and **single-canonical-way agent ergonomics**.

## Cross-Language Survey Matrix

| Language | Cherry-Picked Mechanisms for BiggerLang | Rejected Complexity / Anti-Patterns |
| :--- | :--- | :--- |
| **Koka** | Row-polymorphic effect clauses (`uses [...]`); evidence-passing compilation to direct C/native calls without monadic wrappers. | Multi-shot resumable continuations (breaks linear resource drop invariants and SMT control-flow graphs). |
| **Gleam** | Minimalist syntax surface; zero-exception `Result` discipline; `use` callback flattening; single-way batteries-included tooling. | Erlang BEAM dynamic typing escape hatches (`external`); lack of unboxed value layout control. |
| **Roc** | Pure-by-default application cores vs effectful platform boundary; fast monomorphized compilation; structural tag ergonomics. | Full structural row-polymorphic open records/tags across module boundaries (triggers constraint-solver blowups). |
| **Swift** | Value semantics with copy-on-write/in-place `inout` mutation; `guard let ... else` early exits; typed throws (`throws(E)`). | Reference-counted `class` hierarchies, Objective-C legacy, exponential operator-overload type inference. |
| **OCaml** | Exhaustive Maranget pattern-matching compilation; algebraic data types; fast separate compilation via module summaries. | Unchecked exceptions; separate `.mli` signature maintenance burden; curried-by-default call ambiguity; GC pauses. |
| **Haskell** | Newtype zero-cost wrappers; Liquid Haskell refinement predicates; strict purity boundary separating logic from `IO`. | Lazy evaluation (space leaks, unpredictable latency); monad transformer stacks; custom infix operators; typeclass coherence puzzles. |
| **Elixir** | Pipe operator (`\|>`) for linear left-to-right data flow; explicit pattern matching in bindings; supervision fault isolation. | Dynamic typing; runtime monkey-patching/macros; implicit process mailbox bottlenecks without typed schemas. |
| **Odin** | Context/allocator passing conventions; directory-as-package compilation; zero header files; explicit data-oriented layouts. | Unchecked nil pointers; lack of exhaustive sum-type safety; manual memory unsafety without static verification. |
| **Nim** | `distinct` types with selective operation borrowing; built-in integer subranges (`range[1..100]`); zero-cost AST metaprogramming. | Identifier style-insensitivity (`foo_bar == fooBar`); unrestricted template/macro hygiene hazards; exceptions. |
| **Mojo** | Parameterized `comptime` specialization; explicit value ownership (`owned`, `borrowed`, `mut`) without Rust `'a` lifetime noise. | Python dynamic object fallback (`def` vs `fn` duality); implicit dunder method magic. |
| **MoonBit** | WASM/native fast incremental compiler; algebraic effects + error unions (`!E`); LLM-friendly flat syntax; built-in test/fmt/doc CLI. | Tracing garbage collection for heap structures; lack of native SMT contract verification. |
| **Move** | Linear resource abilities (`copy`, `drop`, `store`, `key`); built-in formal specification blocks (`spec`); zero dynamic dispatch. | Blockchain-specific global storage operators (`move_to`/`borrow_global`) instead of explicit capability parameters. |
| **Unison** | Ability/effect signatures (`{IO, Exception}`); content-addressed AST/verification caching by semantic hash rather than file mtime. | Mandatory non-file codebase database (breaks standard Git diffs, Unix tooling, and LLM file-based workflows). |
| **Ante** | Unification of algebraic effects with lifetime-free safe references and decidable refinement types (`Int where x > 0`). | Incomplete HM + subtyping inference edge cases that require global constraint solving. |
| **Lean 4** | Functional-but-in-place (FBIP) mutation optimization; `do`-notation lowering to pure state transformers; theorem/code fusion. | Undecidable dependent type checking; manual interactive tactic proofs (`simp`, `omega`) in routine systems code. |

---

## 1. Algebraic Effects & Explicit Capability Passing

Inspired by **Koka**, **Roc**, **Unison**, **Austral**, **Ante**, and **Scala Caprese**, BiggerLang replaces ad-hoc side effects, ambient authority, and monadic `async` coloring with **scoped lexical effect capabilities** declared via a `uses` clause:

```bl
fn process_batch(items: []Item) -> []Receipt ! BatchErr
  uses [Alloc, Clock, Log]
  requires items.len > 0 and items.len <= 1024
```

1. **Pure-by-Default Semantics & Formal Verification**: A function with no `uses` clause is mathematically pure, deterministic, and total (modulo explicit bounds). Because pure functions cannot access global state, I/O, clocks, randomness, or nondeterministic allocation, the compiler lowers them directly into pure mathematical functions in SMT-LIB. This allows **80–90% of a systems codebase** (consensus state machines, parsers, schedulers, pricing engines) to be formally verified without heap-separation logic or mocks.
2. **Zero Function Coloring via Evidence Passing**: Following Koka's evidence-passing translation, `uses [Io, Clock]` compiles to an implicit pointer to a static or stack-allocated capability vtable (`__cap_ctx`). Synchronous and asynchronous/simulated execution share identical call syntax—eliminating the `async`/`await` viral bifurcation of Rust/JS and the monadic `>>=` refactoring tax of Haskell.
3. **One-Shot Lexical Handlers Only (No Multi-Shot Continuations)**: While general algebraic effects in Koka/Eff allow capturing multi-shot continuations (`resume(x)` called twice), doing so duplicates stack frames, invalidates unique/linear resource ownership (Move/Rust), and destroys static control-flow graphs required by TigerStyle bounds analysis and SMT verification. BiggerLang restricts effect handlers to **scoped lexical capabilities** (at-most-once resumption / direct dispatch), enabling aggressive inlining and zero heap allocation for closures.
4. **Effortless Dependency Injection & Deterministic Simulation Testing (DST)**: Because `Clock`, `Rng`, `Net`, `Fs`, and `Alloc` are standard library capabilities rather than ambient OS syscalls, swapping production capabilities for a deterministic fault-injecting simulator requires a single handler swap at `main` or test entry:
   ```bl
   with Clock = SimClock.new(seed: 0x5EED), Net = ChaosNet.new(drop_rate: 0.05) {
     cluster.step_ticks(10_000)?
   }
   ```
5. **Least-Privilege Security Sandboxing**: Capability sets propagate transitively up the call graph and are checked at package boundaries. A third-party parsing package whose exported functions declare `uses [Alloc]` is statically guaranteed never to open sockets, read environment variables, or touch the filesystem.

---

## 2. Algebraic Data Types, Exhaustive Pattern Matching & Error Unions

BiggerLang adopts closed nominal ADTs and expression-oriented pattern matching from **Rust**, **OCaml**, **Gleam**, and **MoonBit**, while rejecting open row-polymorphism at module boundaries to preserve $O(n)$ typechecking and predictable memory layouts.

1. **Closed Sum & Product Types with Niche Optimization**: `struct` defines product types with explicit field layouts; `enum` defines tagged unions. There is no `null` or `nil` in the language; optionality is strictly `Option[T]`, which guarantees zero-space overhead on non-zero pointers and constrained integers via compiler niche optimization.
2. **Maranget Decision-Tree Pattern Matching**: `match` expressions compile via Luc Maranget's matrix specialization algorithm into optimal jump tables and decision trees, guaranteeing both **compile-time exhaustiveness** and **redundancy rejection**. Patterns support deep structural destructuring, slice prefix/suffix matching (`[head, ..tail]`), range patterns (`200..=299`), and pure boolean guards (`if retries < MAX_RETRIES`).
3. **Flat Control Flow via `let ... else`**: Borrowing from **Swift** (`guard let`) and **Rust/Gleam**, refutable patterns can unpack on the happy path with mandatory diverging `else` blocks (`let Some(conn) = pool.acquire() else { return Err(PoolExhausted) }`), enforcing TigerStyle shallow nesting without right-ward drift.
4. **First-Class Error Unions (`T ! E`)**: Combining **MoonBit** and **Zig** error ergonomics with **Rust/Gleam** type safety, `fn read(fd: Fd) -> Bytes ! IoErr` is canonical syntax for `Result[Bytes, IoErr]`. Errors propagate explicitly via postfix `?`, transform via `map_err`, and can be matched exhaustively. Unused `T ! E` values are a hard compile error.

---

## 3. Refinement Types, Newtypes & Resource Capabilities

To catch TigerStyle domain invariants at compile time without requiring Lean 4/Coq manual proof engineering, BiggerLang integrates **decidable refinement types** (**Liquid Haskell**, **Ada**, **Nim**, **F\***) and **linear type abilities** (**Move**, **Austral**).

1. **Decidable Refinement Subtypes (`where` Clauses)**: Any base type or struct can carry a quantifier-free refinement predicate restricted to the decidable SMT theories `QF_LIA` (linear integer arithmetic), `QF_BV` (bitvectors), and `QF_UF` (uninterpreted functions):
   ```bl
   type Port      = u16 where self >= 1024
   type Pct       = u8  where self in 0..=100
   type NonEmpty[T] = []T where self.len > 0
   ```
   Subtyping (`Port <: u16`) and arithmetic bounds (`Pct + Pct` fits in `0..=200`) are discharged automatically by the embedded SMT solver in `<10ms` per function using local path conditions (`if x >= 1024 { use_port(x) }`).
2. **Zero-Cost `distinct` Newtypes for Unit Safety**: Inspired by **Nim** (`distinct`) and **Ada**, `distinct type Millis = u64` and `distinct type Nanos = u64` share identical runtime representation (`u64`) but have disjoint type identities. Implicit mixing (`timeout_ms + latency_ns`) is a compile-time error. Operations are selectively opted in via `deriving [Eq, Ord, Add]` without boilerplate wrapper structs.
3. **Move-Style Linear Abilities (`copy`, `drop`, `linear`)**: By default, primitive and aggregate value types derive `copy` and `drop`. Resource handles (`File`, `TxLock`, `ArenaReceipt`, financial `Coin`) omit `drop`, making them **linear obligations**: every control-flow path must explicitly consume them (e.g., `tx.commit()` or `tx.rollback()`), preventing resource leaks and double-spend/double-free bugs statically.

---

## 4. Module System, Content-Aware Tooling & Single-Canonical-Way

Drawing from **Go**, **Gleam**, **MoonBit**, **Odin**, and **Unison**, BiggerLang treats compilation speed, deterministic tooling, and syntactic canonicality as core language semantics:

1. **Directory-as-Package & Acyclic Module Graph**: Following **Go** and **Odin**, every directory is a single package; all `.bl` files in a directory share package scope without forward declarations or intra-package `import` statements. Package imports form a strict Directed Acyclic Graph (DAG)—circular dependencies are rejected immediately.
2. **Compiler-Generated Interface Summaries & Unison-Style Semantic Caching**: Rather than forcing humans or LLMs to maintain duplicate `.h` or `.mli` files, the compiler extracts a compact binary interface summary (`.blmeta`: exported type layouts, `uses` effect sets, `requires`/`ensures` contracts, and semantic AST hashes). Inspired by **Unison**, verification obligations are cached by the **Merkle hash of a function's normalized AST + callee contract hashes**. Formatting changes, comments, or unrelated functions in the same file never invalidate cached SMT proofs.
3. **Single-Canonical-Way Syntax & Monolithic Toolchain**: Following **Gleam** and **Go**, there is exactly one way to format code, declare functions, handle errors, and iterate (`for item in slice bound MAX`). The single `bl` binary ships `bl fmt`, `bl check`, `bl verify`, `bl test`, `bl sim` (deterministic chaos runner), `bl bench`, and `bl doc --llm` (which emits token-dense API + contract summaries for coding agents).

---

## 5. The Anti-Feature Ledger: What BiggerLang Explicitly Rejects

| Rejected Feature | Origin Languages | Why It Hurts Safety, Speed, Verification, or LLM Agent Accuracy |
| :--- | :--- | :--- |
| **1. Inheritance & OOP Classes** | C++, Java, Python, Swift | Virtual dispatch obscures call targets, blocking inlining and modular SMT verification; fragile base classes couple state across hierarchy layers. Replaced by flat `struct` + `enum` + closed `trait` bounds. |
| **2. `null` / `nil` / Zero-Init Pointers** | C, Go, Odin, Java | Injects an implicit failure branch into every pointer dereference and forces defensive nil-checks everywhere. Replaced by niche-optimized `Option[T]` and non-null references. |
| **3. Unchecked Exceptions & Stack Unwinding** | C++, Java, OCaml, Python, Nim | Creates invisible control-flow edges out of every call site, violating TigerStyle explicit failure discipline and corrupting invariants during stack unwinding. Replaced by `T ! E` return unions and explicit `panic` abort for violated invariants. |
| **4. Implicit Type Coercions & Truthiness** | C, C++, JS, Nim | Silent sign/width promotions (`u32` to `i32`, float-to-int truncation) cause subtle overflow bugs and mismatch SMT bitvector sorts. Every numeric conversion requires explicit `.as[T]()` or checked `.try_into[T]()`. |
| **5. Arbitrary Operator Overloading** | Haskell, Scala, C++, Nim, Swift | Custom infix operators (`<\|>`, `^?`, `>>=`) break LL(1) parsing without precedence tables, trigger exponential typechecker blowups (Swift), hide heap allocations in `+`, and degrade LLM pass@1 accuracy. |
| **6. C Preprocessor & Token-Tree Macros** | C, C++, Rust (`macro_rules!`), Elixir | Textual/token macros create private syntax dialects, break IDE jump-to-definition, obscure compiler diagnostics, and cannot be verified prior to expansion. Replaced by typed `comptime` functions over reflected types. |
| **7. Separate Header / `.mli` Files** | C, C++, OCaml | Doubles token footprint in LLM context windows and causes chronic signature-implementation drift. Replaced by automatic compiler-extracted `.blmeta` package summaries. |
| **8. Global Mutable State & `init()` Hooks** | C, Go, Python | Module-load side effects create import-order bugs, destroy referential transparency, and make multi-node deterministic simulation testing (DST) impossible in a single address space. |
| **9. Tracing Stop-the-World GC** | Go, OCaml, Haskell, Gleam, MoonBit | Unpredictable tail-latency pauses and hidden memory overhead violate systems determinism. Replaced by value semantics, lexical ownership, and explicit arena/pool `Alloc` capabilities. |
| **10. Runtime Reflection & Monkey-Patching** | Ruby, Python, Elixir, Java | Dynamic method synthesis invalidates closed-world dead-code elimination, static call-graph analysis, and soundness proofs. All introspection happens strictly at `comptime`. |