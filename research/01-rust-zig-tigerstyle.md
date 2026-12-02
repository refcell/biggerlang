# Research 01: Rust, Zig & TigerStyle Syntax Synthesis

*Scope: Wave 1 / Track 1. This is a syntax and surface-semantics synthesis for BiggerLang, built from public prior art (Rust, Zig, the TigerStyle guide). It is written against the charter pillars 1, 2, 3 and 6. The figures and examples are design judgments from prior art, not measurements, except where marked.*

## 0. Bottom line
- Take Rust's declarative skeleton: ADTs, exhaustive `match`, traits with impls, expression blocks, and a module tree.
- Take Zig's and TigerStyle's operational honesty: visible control flow, visible allocation, bounded everything, and assertions as a language feature.
- Delete the syntax that costs tokens and parse time: turbofish, lifetime sigils, token-tree macros, and repeated bound lists.
- Make every construct have one canonical form, with an LL(1) grammar and a formatter that produces byte-identical output.

## 1. Rust: what is great and what hurts

### 1.1 What is great (keep)
- **ADTs make illegal states unrepresentable.** `enum` with payloads is a sum type, and `struct` is a product type. Together they encode protocol state machines directly (`Connecting | Open{fd} | Closed{reason}`).
- **Exhaustive `match` turns "I forgot a case" into a compile error.** Adding a variant becomes a guided refactor. It also gives verification a free obligation: every arm is a case split, and the compiler already checks coverage.
- **Traits separate behavior from data.** `impl Trait for Type` blocks are coherent, so there is one impl per (trait, type) pair and no ambient-scope surprises. Static dispatch is the default, with monomorphization and no vtable cost unless you ask for `dyn`.
- **Expression-oriented blocks.** `let x = if c { a } else { b };` and `match` as an expression remove "declare, then assign in a branch" patterns. They also remove the uninitialized-variable class of bugs.
- **Module tree plus visibility.** `pub`, `pub(crate)` and a file-to-module mapping give clean boundaries and give tooling a cheap summary of the public interface.
- **`Option`/`Result` instead of null and exceptions.** The error path is typed, and `?` makes propagation one character.
- **Move semantics by default.** Ownership is the basis of alias-free mutation, which pillar 4 needs for automatic framing in specs.

### 1.2 Where Rust syntax hurts (fix or delete)
| Pain | Example | Cost |
|---|---|---|
| Turbofish | `iter.collect::<Vec<_>>()`, `parse::<u32>()` | The `::<` token is needed only because `<` is ambiguous between generics and less-than. It forces context-sensitive parsing and extra tokens, and agents often drop it. |
| Lifetime sigils | `fn f<'a, 'b: 'a>(x: &'a T, y: &'b U) -> &'a V` | Heavy visual and token noise. It is a second type-level language and a frequent source of agent compile loops. Most uses are elision-recoverable, and the rest signal an ownership design problem. |
| Macro DSLs | `macro_rules!`, `vec![]`, `println!`, `format_args!`, proc-macros | Token trees bypass the grammar, so tooling and error messages degrade. Macro expansion is opaque and compile-time cost is hard to bound. Hygiene rules are subtle. |
| Bound repetition | `where T: Clone + Debug + Send + 'static, U: ...` restated on every impl and fn | Quadratic boilerplate. Agents must reproduce bound lists verbatim across `impl`, `fn` and `struct` sites. |
| Item/expression inconsistency | Items end with `}`, `let` ends with `;`, a trailing expression has no `;`, `match` arms take a `,` or a block | The "forgot or added a semicolon" failure mode. The unit-versus-value distinction hides in one character. |
| Many spellings per concept | `impl Trait` vs `<T: Trait>` vs `where`; `return x;` vs a tail expression; `if let` vs `let else` vs `match`; `for`/`while`/`loop` vs iterator chains | Violates "one canonical form". Agents and humans pick differently and diffs get noisy. |
| `::` overload | Paths, associated items, turbofish, enum variants, trait-qualified calls (`<T as Trait>::f`) | Qualified-path syntax is the worst offender for readability. |
| Closure and iterator chains | `.iter().map(\|x\| ..).filter(..).fold(..)` | Concise, but the allocation, loop bound and control flow are invisible. Error types are enormous and inference is nonlocal. |
| Type-checking cost | Trait solving with associated types and blanket impls, plus heavy monomorphization | Generic-heavy code is notoriously slow to compile. Rust is not exponential in the common case, but trait-solver and codegen blowups are real. |
| Implicit `Drop` | Destructors run at scope exit, including during unwinding | Hidden control flow. It is great for safety and bad for "what runs here?" readability. |
| `async`/`await` coloring | Function color split plus `Pin` | Outside this track's scope, but it is another syntax tax. |

## 2. Zig + TigerStyle: what is extraordinary

### 2.1 Zig properties to keep
- **No hidden control flow.** There is no operator overloading, no exceptions and no implicit destructors. If it looks like a call or a branch, it is one, and nothing else is.
- **No hidden allocation.** The standard library takes an explicit `Allocator` parameter. Functions that allocate say so in their signature, so allocation is auditable by reading signatures.
- **Explicit error unions.** `!T`, `try`, `catch` and `errdefer` make failure paths first-class and visible. Error sets are inferable and exhaustively `switch`able.
- **`comptime` instead of macros and templates.** The same language runs at compile time. `fn List(comptime T: type) type` is generics as ordinary functions, with no second sublanguage.
- **Explicit bit-widths and casts.** `u8`, `u32`, `i64` and arbitrary widths like `u3`. Narrowing is `@intCast`, which is checked in safe builds, and wrapping is the explicit `+%`. There is no silent promotion.
- **`defer` and `errdefer`.** Cleanup is written next to the acquisition and is visible in the source. It runs at scope exit and does not change the control-flow graph invisibly.
- **Zero undefined behavior as a goal in safe modes.** Overflow, out-of-bounds and invalid-cast checks are on, and `unreachable` is a checked assertion in safe modes. Unsafe modes are opt-in per scope.
- **Fast compile.** The grammar is simple, there is no trait solver, and lazy analysis skips unused declarations.

### 2.2 TigerStyle rules to keep (from TigerBeetle's public style guide)
- **Put a limit on everything.** All loops and queues have a fixed upper bound. This is why static maximums are encoded in the language, not left to convention. Where a loop cannot terminate (an event loop), that must be asserted explicitly.
- **No recursion.** Execution is bounded and stack depth is statically analyzable.
- **Static allocation after init.** Memory is allocated at startup, never afterward. This kills use-after-free, fragmentation and allocation-failure paths at runtime.
- **Assertions are plentiful.** The guide asks for at least two per function on average. They are **paired**: assert before writing and again after reading, and assert both the **positive space** (what must hold) and the **negative space** (what must not). Compile-time assertions check relationships between constants, such as `comptime assert(batch_max * entry_size <= buf_size)`. Assertions stay on in production.
- **Function size cap of 70 lines**, which fits a screen and forces decomposition. Centralize control flow in a parent and keep leaves pure. "Push `if`s up and `for`s down."
- **Explicit-size types**, such as `u32` instead of `usize`, to avoid architecture-dependent behavior.
- **Naming conventions.** Units and qualifiers go last: `latency_ms_max`, not `max_latency`. Use no abbreviations. Distinguish `index`, `count` and `size`. State invariants positively, and avoid double negatives.
- **Simple control flow.** Split compound conditions into nested `if`/`else`. Handle every error. Run at the strictest compiler warnings.
- **"Always motivate, always say why."** Comments state reasoning and not mechanics.
- **Formatting.** 100-column limit, 4-space indent, and braces on `if` unless the body fits on one line.
- **Don't react directly to external events.** Control flow is in your hands, and you poll and batch.

## 3. Collision points and sharpest syntheses

| # | Rust | Zig/TigerStyle | Collision | Synthesis for BiggerLang |
|---|---|---|---|---|
| 1 | `Drop` (implicit, scope-based RAII) | `defer`/`errdefer` (explicit) | Implicit cleanup is hidden control flow, but forgetting cleanup is a real bug class. | **`defer`/`errdefer` are the only cleanup syntax.** Add a checker rule: a value of a `resource` type must be consumed by a visible call or `defer` before scope end, or it is a compile error (affine/linear for resources only). This gives Rust's no-leak guarantee and Zig's visibility. There are no `Drop` impls. |
| 2 | Implicit moves; `Copy`/`Clone` traits | Everything is value-copy, with explicit pointers | Silent moves make aliasing reasoning hard. `.clone()` is noisy but explicit. | **Value semantics by default.** Types are small copyable values or resources. Moves are visible: `move x` at call sites for resources, and plain `x` for copyable types. Large copies use an explicit `copy x`. Copyability is declared with the keyword `plain` on the type. Resources are never silently copied. |
| 3 | Iterator/closure chains | Explicit bounded `for`/`while` | Chains hide the bound and the allocation. Loops are verbose but auditable. | **No closures capturing environment in v0.1.** `for x in slice` is bounded by the slice length. `while cond bound N` takes a static max. Provide pure combinators as comptime-expanded, bounded `for` forms only if they desugar to an explicit loop. |
| 4 | `<T: Bound>` plus `where` | `comptime T: type` plus anytype duck typing | Rust's bounds are checked and documented but verbose. Zig's duck typing gives poor errors and a signature that doesn't state requirements. | **Typed comptime parameters with named constraints**, and no angle brackets: `fn max(comptime T: Ord, a: T, b: T) T`. The constraint is a trait name written once, at the introduction. Call sites infer `T`, so there is no turbofish. Explicit instantiation uses a call-like form `List(u32)`. |
| 5 | `let` / `let mut` | `const` / `var` | Rust defaults to immutable and annotates mutation. Zig has two keywords of equal weight. | **`let` for immutable and `var` for mutable.** Both are short and visually distinct, and neither is a modifier. Parameters are immutable. Mutation through a reference takes the explicit parameter marker `mut`, and the call site repeats it (`push(mut list, x)`) so mutation is visible at both ends. |
| 6 | `Result<T,E>`, `?` operator | `!T`, `try`, `catch`, error sets | Both are explicit. Rust errors are an arbitrary type and Zig's are a set of tags. | **Error sets as enums, `!T` return type, prefix `try`.** Prefix `try` reads left to right as "may fail here" and is greppable. `catch` handles inline. The error set is inferred inside a package and written at API boundaries. |
| 7 | `panic!` + unwinding | `unreachable`, asserts abort | Unwinding is hidden control flow. | **Assertion failure aborts (no unwinding).** Contracts live in the same family: `assert` is runtime, `requires`/`ensures` are verified statically and optionally checked at runtime. |
| 8 | `unsafe { }` | `@ptrCast` etc. | Both have escape hatches, with different granularity. | **No `unsafe` in v0.1 user code.** Foreign and low-level operations go through explicit capability values (pillar 5), which keeps hazards visible in signatures. |
| 9 | Macros (`println!`, `vec!`, `matches!`) | `comptime` + builtins `@name` | Macros are token-tree escapes from the grammar. | **No macros.** Comptime functions produce values and types only. Syntax-extending forms are built-in keywords with a grammar entry (`assert`, `fmt`). |
| 10 | Pattern syntax with bindings and guards | `switch` with ranges and captures | Rust patterns are richer. | **`match` is exhaustive with no fallthrough, and guards use `if`.** Patterns are limited to constructors, literals, ranges and bindings. No `|` inside nested positions (use a top-level `|` between arms) so the grammar stays LL(1). |
| 11 | Trailing-expression returns | Explicit `return` | Both exist in Rust, which is a canonical-form violation. | **Pick one: a block's value is its last expression, with no `;` after it.** `return` exists only for early exit. Style rule: use `return` for early exit only, never as the final statement. |
| 12 | Integer defaults (`i32` inference, `usize` for indices) | Explicit widths, `u32` for counts | `usize` is architecture-dependent. | **No `usize`/`isize`.** Indices are `u32` by default (or `u64` if declared). No implicit widening or narrowing: use `as` for lossless widening and `try narrow` / `wrap` / `sat` for the rest. |

## 4. Concrete syntax recommendations

### 4.1 Keywords (small, fixed, 3-6 letters mostly)
`fn`, `let`, `var`, `struct`, `enum`, `trait`, `impl`, `match`, `if`, `else`, `for`, `while`, `bound`, `return`, `break`, `continue`, `try`, `catch`, `defer`, `errdefer`, `assert`, `pub`, `use`, `mod`, `comptime`, `requires`, `ensures`, `invariant`, `decreases`, `move`, `mut`, `plain`, `resource`.
- Reserve: `async`, `unsafe`, `macro`, `class`.
- No `loop`: infinite loops are `while true bound ...` and must be explicit, with an annotation such as `forever` for event loops.

### 4.2 Declarations: side-by-side

```text
// Rust                                     // BiggerLang
struct Point { x: i32, y: i32 }             struct Point { x: i32, y: i32 }
enum Shape { Circle(f32), Rect{w:f32,h:f32}}  enum Shape { Circle(f32), Rect { w: f32, h: f32 } }
impl Point { fn new(x:i32,y:i32)->Self {..} } impl Point { fn new(x: i32, y: i32) Point { .. } }
fn id<T>(x: T) -> T { x }                   fn id(comptime T: type, x: T) T { x }
fn f<'a>(s: &'a str) -> &'a str             fn f(s: str) str      // no lifetimes; see 4.7
let v = Vec::<u32>::new();                  let v = List(u32).new(alloc);
```
- **Return type with no arrow** (Zig-like), or keep `->`? Recommendation: **keep `->`**. It is one extra token and it makes the signature LL(1)-trivial and visually scannable: `fn f(x: u32) -> u32`.
- **Type parameters are ordinary comptime parameters**, so `<` and `>` never appear in type position. This removes turbofish by construction, since `<` is always less-than.
- Generics use call syntax: `List(u32)`, `Map(str, u32)`.
- **Traits state constraints once, at the introduction:**

```text
trait Ord { fn cmp(self, other: Self) -> Ordering }
fn max(comptime T: Ord, a: T, b: T) -> T { if a.cmp(b) == .Gt { a } else { b } }
```

### 4.3 Blocks and expressions
- Every block is an expression and its value is its last expression without `;`.
- `;` terminates statements only, and `let` is a statement. Rule: an item (`fn`, `struct`, ...) never needs `;`.
- `if`/`match` require braces on every arm (no one-line `if` without braces, which removes "goto fail"-style bugs). Single-line `if c { x } else { y }` is allowed.
- Enum variants in expressions use a leading dot: `.Circle(1.0)`, and the type is inferred from context. Qualified form `Shape.Circle(1.0)` is also allowed. Only `.` is used for paths and members (no `::`) and modules are referenced as `mod.name`. This fixes `::` overload.

### 4.4 Loops: bounded by construction

```text
// Zig/TigerStyle idiom               // BiggerLang
var i: u32 = 0;                         for i in 0..n { ... }            // bound = n, a u32, must be proven <= const max
while (i < n) : (i += 1) {..}           while cond bound 1024 { ... }    // static max; exceeding aborts
while (true) { poll(); }                while true forever { poll() }    // only legal inside a fn marked `loop_forever`
```
- `bound N` takes a comptime constant (or a `const` expression).
- Recursion is a compile error, enforced via a call-graph cycle check. This is linear and cheap, and mutual recursion is covered.
- `decreases` is an optional measure for the verifier. `bound` doubles as the default termination argument.
- `for` iterates only over slices, ranges and fixed arrays. It has no iterator protocol and no lazy chains.

### 4.5 Assertions and contracts

```text
fn pop(mut self: Stack) -> u32 {
    requires self.len > 0                      // checked statically where possible
    ensures  self.len == old(self.len) - 1
    assert self.len <= Stack.cap_max           // positive space
    let v = self.items[self.len - 1]
    self.len -= 1
    assert self.len < Stack.cap_max            // paired: after-state
    v
}
const _ = comptime assert(Stack.cap_max * 4 <= buf_bytes)   // relation between constants
```
- `assert` is a keyword with the form `assert cond` or `assert cond, "why"`. It is always on in release and has no macro form.
- A **paired** assertion is a style rule the linter can check: a function that writes a field or buffer should have an `assert` on both sides.
- `requires`/`ensures`/`invariant` appear as the first statements of the body, which keeps signatures short and local. Ghost state is marked `ghost` and erased.
- Lint: the average assertion count is at least 2 per function, as in TigerStyle. This is advisory, because a hard error would produce noise assertions from agents.

### 4.6 Error propagation

```text
fn read_header(r: Reader) -> Header !ParseError { ... }   // `!E` after the return type
let h = try read_header(r)                                 // propagate
let h = read_header(r) catch |e| match e { .Eof => default_header(), else => return e }
errdefer free(alloc, buf)
```
- **Choose `-> T !E`** (value type, then error set) or the Zig form `-> E!T`. Recommendation: `-> T !E`, because the success type is read first.
- `try` is prefix and may appear at most once per expression. This keeps the evaluation order obvious and the diagnostics local.
- `catch` takes a `match`-shaped handler and is exhaustive over the error set.
- Error sets are enums. Function-level inference is allowed inside a package, and public functions must write the set (pillar 3: package summary interfaces).
- No `unwrap`/`expect`. The only equivalent is `x catch unreachable` or `assert`, which are greppable.

### 4.7 Ownership and allocation (syntactic surface only)
- Allocation takes an explicit capability parameter: `fn push(mut self: List(T), alloc: Alloc, x: T) -> void !OutOfMemory`. There is no ambient global allocator, so every allocating function says so in its signature.
- A reference is not a first-class stored type in v0.1. Parameters have modes (`let`/`mut`/`move`) and are borrowed for the duration of the call only. This eliminates lifetime sigils because borrows cannot outlive the call. Types that need to refer to storage use indices (`u32` handles) into arenas or pools, which is the TigerStyle and ECS-style answer. This is the sharpest cut from Rust and the design's biggest tradeoff (see Risks).
- Cleanup is `defer`/`errdefer` only (see 3.1).

### 4.8 Formatting rules (enforced by a canonical formatter, no options)
- 100 columns, 4-space indent, LF line endings, and a trailing newline.
- One statement per line. Trailing commas are required in multiline lists, so diffs stay minimal.
- `snake_case` for values and functions, `PascalCase` for types, and `SCREAMING_CASE` is not used.
- Units and qualifiers go last: `timeout_ms_max`. Counts, indices and sizes get separate suffixes: `_count`, `_index`, `_bytes`.
- A function is at most 70 lines (formatter-measured), and a lint error beyond that. `pub` items require a leading `///` doc comment stating *why* the item exists.
- No operator precedence surprises: bitwise and shift operators need parentheses with comparison operators, and `a < b < c` is rejected. Do not mix `and`/`or` without parentheses. Use the keywords `and`, `or` and `not` instead of `&&`, `||` and `!`. Each is one token and reads clearly.
- Imports are explicit and sorted: `use std.io`. There are no globs and no circular imports, and the module graph must be a DAG (a check linear in edges).

### 4.9 LL(1) grammar concerns to pre-empt
- Struct-literal-versus-block ambiguity (`if x == S { .. }`). Require the type name in struct literals as `S{ ... }` only in non-condition position, or use `.{ ... }` as Zig does. Recommendation: **`S { a: 1 }` is disallowed directly in a condition head. Use parentheses.**
- Generic call versus index versus comparison disappears because there are no angle brackets.
- `|` is used only in `catch |e|`, closure-free capture and top-level `match` alternatives, and the grammar keeps those contexts disjoint.
- Statement versus expression ambiguity is resolved by a keyword-led statement set (`let`, `var`, `defer`, `assert`, `return`...) and a last-expression rule.

## 5. Ranked recommendations (value versus cost)
1. **Delete angle-bracket generics, turbofish, lifetimes and macros.** Benefit: LL(1) parsing, large token and agent-error reduction. Cost: expressive loss, mitigated by `comptime` and index handles.
2. **Bounded loops plus no-recursion plus static maxima in syntax.** Benefit: termination is free for the verifier. Cost: some algorithms need explicit fuel, which is acceptable in a systems language.
3. **Explicit capability parameters (allocators, IO).** Benefit: determinism and testability. Cost: signature verbosity, offset by a one-token `Alloc` type.
4. **`defer`/`errdefer` plus a resource-consumption check.** Benefit: leak-freedom with visible cleanup. Cost: needs a small linearity analysis.
5. **Prefix `try`, error-set enums and exhaustive `catch`.** Cheap and high-value.
6. **Formatter-enforced canonical form, plus lints for 70 lines and assertion density.** Cheap and consistent.

## 6. Risks and open questions
- **Borrow-free design.** Call-scoped borrows with no stored references forbid views stored in structs (iterators, slices-in-structs). This needs a Wave 1 decision with the ownership and value-semantics track. Fallbacks: scoped-region references, or second-class references only.
- **Closure-free language.** Callbacks and higher-order APIs become awkward. Comptime function parameters or a `fn` pointer type with no capture may suffice.
- **`comptime` cost.** Unbounded comptime evaluation hurts the Go-speed goal. Apply the same rule: comptime evaluation has a step budget (`comptime bound`), reported as a structured diagnostic.
- **`T !E` order versus Zig's `E!T`.** Cosmetic, but pick one and freeze it.
- **Assertion-density lint.** Risk of agents inserting vacuous assertions. Prefer lints on paired structure over raw count.
- **Dot-prefixed variants (`.Circle`).** They save tokens but can hurt grep-ability. Allow both forms and let the formatter canonicalize to one (recommendation: qualified in `pub` signatures and bare elsewhere).
- **Open:** whether `trait` supports associated types in v0.1. Recommendation: no, use comptime parameters on the trait.

## 7. Start-here summary for later waves
- **Keep from Rust:** `struct`/`enum`/`trait`/`impl`, exhaustive `match`, expression blocks, module tree, `try`-like propagation.
- **Keep from Zig/TigerStyle:** `defer`/`errdefer`, error unions, `comptime`, explicit widths, explicit allocators, limits on everything, paired assertions, the 70-line rule.
- **Kill:** `<T>`, `::<`, `'a`, `macro_rules!`, `Drop`, `usize`, closures-by-default, iterator chains, `unsafe` blocks, `::` paths.
- **Invent or tighten:** `bound N` loops, the `forever` marker, `requires`/`ensures` as first body statements, parameter modes (`let`/`mut`/`move`) visible at the call site, resource linearity, and a formatter-defined single canonical form.