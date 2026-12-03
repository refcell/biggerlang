# Adversarial Audit 05: Ergonomics & Rust DX

**Verdict:** I would not write a 50k-line database in B. I would write it in A only after the fixes below, and in C only after its spec holes are closed. All three fail the same test: "write a zero-copy parser/cursor and a map lookup without leaking indices." Proposal A is the best base because its language surface is the most coherent. It is also the one that most explicitly forbids what I need.

Evidence is from the three proposal files, cited by section or line. I did not compile anything, because none of these languages exists yet.

---

## 1. The "No Reference Values" pain wall

### Scenario matrix

| Scenario | A | B | C |
|---|---|---|---|
| Parser returns a slice of the input | **Forbidden.** "Returns are always owned values" (§4.2, L418). Returns a `Span{lo,hi}`, and the consumer re-slices (§8c). | **Forbidden**, and it admits so in its opening paragraph. Returns `first/length` offsets. | **Forbidden.** `Packet{first,last}` offsets (§8.3). |
| Cursor / tokenizer / iterator struct holding the input | **Impossible.** Views are banned in struct fields (§4.4, L439). You must thread `(src, inout pos)` through every call. | **Impossible.** `bytes` is never a field. Each cursor advance is an `edit … before … after` block. | **Impossible.** `Bytes` is undefined. `read_chunk() -> Bytes` (L513) returns it, which contradicts the non-escaping law. |
| `map.get(k)` without copying the value | **No executable map exists.** `Map` is listed as ghost-only (L130), yet §6.4 mentions "insertion-ordered maps". `Pool` place access `pool[h]` is the only in-place read, and it is built in. | No generic containers at all. Generic ABI is capped at 256 bytes. | `nodes.get(h)` returns a copy (L395). Copies over 64 bytes need an explicit `copy` (L379). |
| Mutable reference to a map entry | Only `pool[h].field = …`. No user-definable projection. | Not expressible without `edit`. | `nodes.update(h, \|inout n\| {…})` (L396). **There is no lambda in C's grammar**, and `fn(...)` is only a type. This is a spec hole. |
| Sub-slice | `src[lo..hi]` as a `let` or `for` source only. | `view v = src from s count n { … }`, statement-scoped. | No slicing syntax is shown at all. |

### Findings

- **The Span workaround is unsound in practice.** Nothing ties a `Span` to the buffer it came from. Pass the wrong buffer, or a mutated one, and the damage is a runtime bounds trap at best. A `Span` that outlives a mutation of its buffer can quietly point at different bytes.
- **A's own example shows the cost.** `payload_bytes` must carry both `src` and `frames`, plus a `requires forall k: frames.items[k].next <= src.len` to re-prove what the parser already knew.
- **Every container degenerates into "return an index, then subscript."** That leaks the representation. A generic `Map[K,V]` API cannot say "give me scoped mutable access to the value at k."
- **A's second-class views are the right idea, applied too narrowly.** The restriction is "no view in a field or return", with nothing in between. That is why a lexer struct is impossible.
- **Open-ended slices are a syntax error in A and C.** A's `Range = Bits [ (".." | "..=") Bits ]` (L302) and C's `RangeExpr` (L276) need both ends. `src[4..]` does not parse. A's own §8c writes `src[lo..hi]` where `hi` is computed; Rust writes `&buf[4..]`.
- **Hex and bit operators in B.** B's `num` is an unsigned decimal token, so there are no hex literals. B's `prod` (L92) has only `* / %`. B has no `& | ^ << >>` anywhere. B's "binary frame parser" is a one-length-byte format because it cannot shift or mask. B cannot write a real wire-format parser.

### Required fixes

These touch A's axiom 1, "a place is never a value". The axiom stays; what changes is its scope. Everything below is still second-class and still needs no lifetime names.

1. **View-bearing second-class aggregates.**
   - Allow `@view struct Reader { src: [u8], pos: u32 }`. It may live only as a local or parameter.
   - Containing a view makes the whole struct second-class, and that property is inferred, not annotated.
   - It cannot be a field, return value, `take` argument, or `spawn` argument.
   - While it is live, its root is frozen against writes. This is the existing §4.4 rule.
   - This makes cursors, tokenizers and iterators possible.
2. **Single-source view returns.**
   - Allow `fn next_token(src: [u8], inout pos: u32) -> [u8]`.
   - The result is a view derived from the one in-mode parameter that is a view or place.
   - If two parameters could be the source, require `-> [u8] from src`.
   - This is the same idea as Rust's elision rule, with no named lifetimes. The checker is local, and the SMT encoding is `(root, lo, hi)`, the same encoding as views today.
3. **User-definable scoped projections.**
   - A projection declaration, written `proj` or `-> yield`, takes `(in|inout) self` and returns a *place* valid only within the caller's block.
   - Call-site syntax reuses A's existing scoped binder: `with v = inout map.entry(k) { v.count += 1 }`. Read-only: `with v = map.at(k) { … }`.
   - The verifier models a projection as a lens. It maps `(old container, key)` to `(new container, new value)`, so framing stays automatic.
   - This is Swift `_modify` / Hylo subscripts, and it is what C's undefined `update(|inout n| …)` is trying to be.
4. **Open-ended ranges.** Accept `a..`, `..b` and `..` in slice, index and pattern position. `Range = [Bits] (".."|"..=") [Bits]` is still LL(1) because `]` and `)` are in FOLLOW.
5. **Executable collections in v0.1 std.** Ship, with documented API shapes:
   - A growable `Vec[T]` over `Block[T] + Alloc`.
   - A fixed-capacity `HashMap[K,V,N]`.
   - Both use the projection API from item 3.
   - A spec-only `Map` with no exec counterpart is a language without a map.

**Fallback if the parent rejects 1 and 2.** Brand the span to its buffer, as in `Span[B]`, so `src.at(span)` cannot hit the wrong-buffer failure. That removes the unsoundness but not the threading cost.

---

## 2. Everyday ergonomics

### `try` and chaining

- **A:** "`try`: At most one per expression" (L338), and `Unary = "try" Postfix`. In `try a.read().parse()`, the `try` covers the whole postfix chain. But `.parse()` cannot be called on an unwrapped-nothing `T ! E`, so every fallible step needs its own `let`.
  - Rust: `a.read()?.parse()?.validate()?` is one line.
  - A: three `let … = try …` lines. `f(try g(), try h())` is a compile error.
  - This is the single worst daily-friction rule in the proposals.
- **B:** `unary = ... "try" unary` allows nesting, which is fine. But `try` propagates only the **same nominal error type** (§6). `Full` and `Empty` are separate enums in B's own ring example.
  - A function that calls `push` and `pop` must `match` each call and re-wrap.
  - `try` is nearly useless across layers.
  - There is no expression statement, so every unit call needs `do f();`.
- **C:** has `catch |e| {…}` and `guard` as well, plus structural error-set widening. Its error ergonomics are the best of the three.

### Bindings and statements

- **`let`/`var` (A):** good. `x := e` (C) saves one token but makes `x: T = e` ambiguous with `var`.
- **Tail expression:** A and C have it. B requires `return if … { copy b } else { copy a };`. B also needs `set x = …;` for every assignment and a mandatory `;` after everything.
- **B's `if` statement is `"if" e block ("else" block)?`** (L80). That is no `else if`. Chains nest.
- **Shadowing is banned in A** (L72): `let line = trim(line)` is illegal. Hmm, this is an SSA-trivial feature that A bans for no verification reason. Strong recommendation, not blocking.

### Method syntax

- **A:** `impl` blocks and `x.foo()`. Fine, and `RingBuf[u32, 2].new(0)` reads well.
- **B:** no method syntax. `post` has only `.id` field access and `(…)` calls, and paths use `Order::less(b, a)`.
- **C:** package-level UFCS with no `impl` for inherent methods (Law 4). This collides, because directory = package and overloading is banned. Two types in one package cannot both have `push`, `len` or `new`. C's own example is named `new_ring()`, not `Ring.new()`. Reject Law 4.

### Pattern matching

| | A | B | C |
|---|---|---|---|
| Guards, or-patterns, ranges, nesting | yes | **none** (no guards, no wildcard, flat only) | yes |
| `if let` / `let … else` | **banned** | no | **`guard .Some(x) = o else { … }`** |
| `_` in `.Err(...)` | **rejected (E0412)** | no wildcard at all | allowed |
| Option default / unwrap | no `orelse`, no `unwrap` | none | none |

- **A bans `let … else` as an "extra control-flow edge".** It is exactly an `if` plus a diverging block. The ban produces pyramids of `match`, where Rust, Swift and Zig get flat early-exit code.
- **A rejects `_` under `.Err(...)`.** Adding one error variant then breaks every call site. For a library that is a feature. For a 50k-line server with dozens of callers, it is a refactoring wall. Adding a variant is the dominant operation during development.
- **A has no trapping `unwrap`, and C neither.** Tests and prototypes need an audit-counted `expect(r, "why")`.

### The ASI trap

- **The problem.** A's and C's newline rule inserts `SEMI` after an `Ident` or `)`. Both also use leading-dot variant literals (`.Open`). A method chain written Swift or Kotlin style:
  ```
  let x = parse(src)
      .validate()
  ```
  gets `SEMI` after `parse(src)`. The next line then parses as a *standalone leading-dot variant expression*. The result is either a bogus "unused value" error or a silent different parse.
- **A's rule** forces breaks only after binary operators (§3.1).
- **Fix.** The scanner should suppress `SEMI` when the next line starts with `.` followed by an identifier (not `..`). A statement beginning with a variant literal is already illegal as an unused value. Require `},` after match arms to close the one remaining gap (A open decision 6).

### Strings and literals

- **A:** lexes `StrLit` and `CharLit` but defines no `str` type (grep: no `str` or `string` in A's type list).
- **B:** "No strings" at all (L110).
- **C:** has `str`, with no interpolation.
- A text protocol parser, a logger, or an HTTP server needs:
  - `str`, a valid-UTF-8 view that is second-class like `[u8]`.
  - Byte-string literals `b"GET "`, typed `[u8; N]` and usable in patterns.
  - `starts_with` / `split`-style operations built from `[u8]` views.
  - A structured-field `Log` capability instead of varargs formatting.

### Other expressiveness gaps

- **No tuples (A).** `divmod`, `min_max` and `split_at` need a named struct each. Allow an anonymous named-field return `-> { q: u32, r: u32 }` with destructuring `let { q, r } = divmod(a, b)`.
- **No reverse or stepped loop (A).** `for i in (lo..hi).rev()` and `.step(k)` are absent, so insertion sort and backward scans need `while … bound` plus invariants. Add them as built-in range adaptors, still bounded by construction.
- **Index width.** A and B use `u32` indices and lengths, so a view is capped at 4 GiB. This is tolerable if file offsets stay `u64`, as A's do. For a database, document it as a hard design limit.
- **Copy semantics diverge three ways.**
  - A: all data copies implicitly, so `let page = pages[i]` can silently memcpy 4 KB.
  - B: aggregates always need `copy`.
  - C: threshold at 64 bytes (L379), so adding one field flips code from compiling to a hard error. That is an API-fragility hazard.
  - Recommend A's rule plus a `bl check` lint above a configurable size (e.g. 256 B).

### Closures and higher-order functions

- **A** bans closures (L59). **B** bans function pointers outright. **C** has `fn(...)` types, a `|inout n| {…}` lambda in code (L396), and `s.spawn { … }` blocks that capture `acks`, `p` and `m` (L559). C's grammar has no lambda production, and "cannot capture" contradicts its own example.
- Without closures you lose `sort_by` with context, `retain`, `with_file(path, f)` and test fixtures.
- Projections (item 3) cover the most common closure use, entry updates.

---

## 3. Verification friction on ordinary code

### Where it is busywork

1. **`bound` on every `while`.**
   - Guessing a constant bound is nearly always noise: `while lo < hi bound 32` for binary search, or `bound 93` for u64 gcd.
   - In A, **exceeding `bound` traps `BoundExceeded` in production** when it is unproved. A wrong guess is a production crash, not a compile error.
   - Collatz-style or EOF-driven loops cannot be written at all outside `bound forever` under `with Proc`.
2. **B's `edit` ceremony.**
   - "Every direct write through `mut` must occur in `edit`" (L139), with a `before` and an `after` predicate that must read the root.
   - `fn incr(mut c: Counter) { c.n += 1 }` needs a hand-written assertion pair. A cursor advance needs three lines.
   - B also mandates `decreases` on every `while` (L81), and its `all(k,N,P)` quantifier caps at N ≤ 32. You cannot state an invariant over a 4 KB page.
3. **B's `fails .Tag if P;` tables.**
   - They are a good idea for validators.
   - They are a mandatory-looking ritual if applied to every fallible function.
4. **Contract bubbling.**
   - A's `requires i < self.count` on `at()` must be restated by every caller that cannot prove it.
   - Cross-function contracts are never inferred (C's rule 1, A's design). That is right for pub APIs and wasteful for private helpers.
5. **Refinement-type boundaries (A).**
   - `AccountId = u32 where self < 1024` means every `Rng.below()` or parsed value needs `AccountId.check(x)`.
   - That is correct, but it is noise unless Tier 0 discharges it from a dominating `if`.
6. **Invariant observation points.**
   - A re-proves invariants at every call boundary including `inout` entry.
   - A private helper that temporarily breaks an invariant cannot take `inout self`. You have to pass fields (`inout self.head`) or inline.

### Smart defaults that remove the busywork without losing safety

- **Optional `bound`.**
  - A `while` whose Tier-0 analysis finds a monotone induction variable against a constant or `len`-derived limit needs no `bound`. Hover and `bl check` print "bound inferred: src.len".
  - An explicit `bound` is required only when inference fails, and the diagnostic proposes one.
  - `for` is already bound-free. Proved loops compile identically.
- **Inferred preconditions for private functions.**
  - Tier 0 synthesizes the weakest `requires` from the function's unproved safety VCs (bounded size, linear atoms only).
  - `bl fix --accept-inferred` writes them into the source.
  - Pub functions must declare. The signature in source stays the contract, and `.blmeta` never contains a hidden one.
  - C's struct-invariant inheritance (Law 8), where invariants conjoin automatically into `requires` and `ensures`, should be adopted as A's default.
- **C's outcome sugar** `ok`, `err`, `result` is shorter than A's split `ensures` / `ensures fail`. A's split is cleaner to read. Offer `ok ==> P` as optional sugar over the same VC, not a second semantics.
- **Silence by default.**
  - An unproved safety VC already becomes a runtime check.
  - Report it as a counted note in `bl check` and an error only under `--verified`, so ordinary code never fills the terminal with "unproved".

---

## 4. Scorecard (1 = unusable, 5 = pleasant)

| Axis | A | B | C |
|---|:-:|:-:|:-:|
| Zero-copy parser / cursor | 2 | 2 | 1 (`Bytes` undefined, no slicing) |
| Container access (`get`, `entry`) | 2 | 1 | 2 (closure not in grammar) |
| Error propagation | 3 (one `try`, subset sets) | 1 (same nominal type only) | **5** |
| Statements, bindings, tail value | 4 | 1 | 4 |
| Methods and namespaces | 4 | 1 | 2 (flat UFCS collides) |
| Pattern matching | 3 | 1 | **4** |
| Strings, literals, bit ops | 2 | **1** | 3 |
| Verification friction on simple code | 3 | **1** | 3 |

**Best ergonomic wins to keep:**

- **A:** `impl` blocks, struct literals with field punning, tail expressions, scoped `src[lo..hi]` views, `Pool` place access `pool[h]`, subset-by-name `try`, the `with x = e { }` scoped binder, the `.swap(i,j)` exclusivity diagnostic with machine-applicable fix.
- **C:** `guard … else`, `catch |e|`, structural error widening, `ok`/`err` sugar, automatic struct-invariant inheritance, `continue`, `str`, `u64` lengths, `.Variant` target typing.
- **B:** `fails` as an *optional* ordered decision table. The fuel-exhaustion proof (a loop that can need `N+1` iterations is not verified) is a better semantic than A's runtime trap. B's honesty about what programs it excludes is the right instinct.

**Reject:** B's `edit` boundaries, `set`/`do`/mandatory-`;` statement forms, no-bit-ops, decimal-only literals, no-`else if`, same-nominal-only `try`. Also C's flat-package UFCS.

---

## 5. NON-NEGOTIABLE DX FIXES for BiggerLang v0.1

Base on Proposal A, with these changes.

1. **Second-class view aggregates.** `@view`-style structs holding views may live only as locals or parameters. They are inferred second-class and frozen against root writes.
2. **Single-source view returns.** `-> [u8]` is allowed when it derives from exactly one view or place parameter. Use `-> [u8] from p` when ambiguous. This revises A axiom 1 / §4.2 L418, and the reason is the parser, cursor and tokenizer use case.
3. **User-definable scoped projections.** `proj` / `yield` accessors, consumed with `with v = inout c.entry(k) { … }` and `with v = c.at(k) { … }`. They are modeled as lenses, with no closure required.
4. **Multiple `try` per expression**, evaluated left to right and allowed in argument lists. Delete "at most one per expression" (A §3.5, L338). Add `catch |e| …` (from C) for mapping and recovery.
5. **Early-exit pattern binding.** Adopt `let PATTERN = expr else { diverge }` or C's `guard`, plus an `orelse` for `?T`. Replace A's "extra control-flow edges" ban.
6. **Open-ended ranges** `a..`, `..b` and `..` in slices and patterns.
7. **ASI must not break leading-dot chains.** Suppress `SEMI` before a line starting `.Ident`. Require `},` between match arms. Add a conformance test of a 4-line method chain.
8. **Executable collections.** Ship `Vec[T]` and `HashMap[K,V,N]` with projection-based access in v0.1 std. Do not leave `Map` ghost-only.
9. **`str` and `b"…"` byte-string literals** in v0.1, built on `[u8]` views. Specify what a character literal's type is.
10. **`bound` is inferred when a monotone induction is provable.** Explicit only otherwise, with a suggested value in the diagnostic. Add `.rev()` and `.step(k)` range adaptors.
11. **Private-function precondition inference**, materialized into source by `bl fix`. Pub signatures stay explicit.
12. **Trapping `expect(r, "why")`**, counted by `bl audit`, and `_` allowed in `.Err(_)` when `verify` is not strict.
13. **Keep `impl` blocks.** Reject flat package-level UFCS.
14. **Non-capturing `fn` values** (A's open decision 1). Capturing closures are deferred, and the projection mechanism in item 3 covers the main use.

## 6. Needs decision

- **Items 1 and 2** reopen A's "returns are owned values" axiom. If you refuse, the minimum fallback is buffer-branded spans (§1 above).
- **Shadowing:** allow `let x = f(x)` for locals? It is SSA-trivial, and the ban buys no verification benefit that I can find.
- **Closures:** if you want `retain` and `sort_by(key)` in v0.1, decide on non-escaping closure parameters (a second-class `@noescape` style). It is the only closure form consistent with the no-reference-values rule.
- **Index width:** is the 4 GiB per-view limit acceptable for the database target, given file offsets stay `u64`?