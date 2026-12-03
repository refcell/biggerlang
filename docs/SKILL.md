# BiggerLang v0.1 Agent Skill

Use this guide when writing, reviewing, or repairing BiggerLang (`.bl`) programs.
Full specification index: https://refcell.github.io/biggerlang/llms.txt
Complete single-file specification: https://refcell.github.io/biggerlang/llms-full.txt

## 1. Non-negotiable lexical and syntax rules

- **Mandatory semicolons (`;`)** — no ASI, newlines are trivia. Semicolons are determined by the outer production (`let`, `var`, `return`, `fail`, `break`, `continue`, `assert`, `spawn`, assignments, expression statements, `use`, `const`, `type`, `invariant`, bodiless signatures all end with `;` even when an operand ends in `}`). Block/control forms (`if`, `match`, `while`, `for`, `with`, `scope … join`, declarations with `{}`) take no `;`.
- **Single canonical spellings (banned forms are errors)**:
  - Use `&&`, `||`, `!` (never `and`, `or`, `not`).
  - Use `let` / `var` (never `:=` or `let mut`).
  - Use `Name[T, const N: Cap]` for generics (never `<T>` or `::<T>`).
  - Use `.` for paths (never `::`).
  - Use prefix `try expr` (never postfix `?` or `catch`).
  - Use `let PAT = expr else { diverge };` or `match` (never `if let`).
  - Use `@wrap_add`, `@wrap_sub`, `@wrap_mul`, `@wrap_shl` (never `+%`, `-%`, `*%`).
  - Use `u8(0)` constructors (never numeric type suffixes like `0u8`).
  - Use `//` and `///` comments (never `/* */`).
  - Parenthesize bitwise expressions (`&`, `|`, `^`, `<<`, `>>`) when mixing operators or combining with arithmetic; do not mix `&&` and `||` without parentheses.
- **No shadowing** of locals, parameters, or predeclared names.

## 2. Exact 50 reserved keywords

`use`, `pub`, `fn`, `struct`, `enum`, `trait`, `impl`, `type`, `const`, `comptime`, `linear`, `view`, `let`, `var`, `if`, `else`, `match`, `for`, `in`, `while`, `bound`, `break`, `continue`, `return`, `try`, `fail`, `defer`, `errdefer`, `inout`, `take`, `copy`, `from`, `with`, `cap`, `scope`, `spawn`, `join`, `requires`, `ensures`, `err`, `invariant`, `decreases`, `assert`, `where`, `forall`, `exists`, `ghost`, `lemma`, `true`, `false`.

## 3. Ownership, modes, views, and linearity

- **Modes**: `in` (default immutable), `inout` (exclusive mutable, exact type match — nominal refinements are invariant), `take` (move — must write `take` at call sites except on `self`), `cap` (sealed second-class capability).
- **Zero lifetimes**: no stored references. Return borrowed slices/views with `-> [u8] from src`; borrow mutable projections lexically with `with inout v = x.proj() { ... }`. Never declare a `pub` `inout` projection on a struct that has an `invariant` (`O003`).
- **Linear structs (`linear struct`)**: must be consumed exactly once on every ordinary exit (`take`, return, destructure, or `defer`/`errdefer`). Never put a reachable `try`/`fail` after consuming an `errdefer`-guarded value (`K032`). Never use a linear type as a generic type argument (`K010`) or `Spsc` element (`K012`).

## 4. Verification contracts and decidable SMT core

- **Clause order (W2)**: `requires`* -> `ensures`* -> `ensures err`* -> optional `decreases`. Loop clauses: `invariant`* -> optional `decreases` -> optional `bound`.
- **Sequential well-formedness**: each `requires` may assume earlier `requires`; each postcondition may assume established `requires` and earlier postconditions on the same exit path.
- **Error postconditions**: use `ensures err` with contextual identifier `error` (never `err`). Every `inout x` receives an implicit default frame `ensures err x == old(x)` unless `x` (or a projection of `x`) appears outside `old(...)` in an `ensures err` clause.
- **Quantifiers & reducers**: always parenthesize `forall(k in lo..hi: pred)`, `exists(k in lo..hi: pred)`, `@sum(i in lo..hi: expr)`, `@count(i in lo..hi: pred)`.
- **No `assume`**: never emit `assume`. Use `requires`, `assert`, `lemma`, or `.expect("why")`.
- **Bounded loops**: `for i in lo..hi` is bounded automatically. Every `while` requires an executable non-ghost `decreases` and/or `bound`.

## 5. Capabilities, concurrency, and DST

- Pass all effects explicitly as `cap` parameters (`cap clock: Clock`, `cap alloc: Alloc`).
- Attenuate lexically with `with cap narrow = parent.only(...) { ... }` (seizes `parent` for the block).
- Launch 1–64 static jobs with `scope cap tasks { spawn a = work(inout x); } join { ... }`. Never split `inout` fields of an invariant-bearing struct across sibling `spawn` jobs.
- Validate syntax locally with: `python3 scripts/check_specs.py --mutants <files>`
