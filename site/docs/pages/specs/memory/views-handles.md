---
title: Views, Projections, Branded Handles & Collections
description: Normative specification of second-class view structs, provenance-checked borrowed returns, lexical projections, arena pools with branded handles, and deterministic collections.
---

# Views, Projections, Branded Handles & Collections

Because BiggerLang bans lifetime parameters and first-class references, it provides three complementary mechanisms for zero-copy data access and cyclic or dynamic topologies: **second-class views** (`view struct` and `from`), **scoped mutable projections** (`with inout`), and **arena pools with ghost-branded handles** (`Pool[T, const N]` and `Handle`).

## Second-Class Views (`view struct`)

Built-in slices (`[T]` and `str`) and user-defined `view struct` types are **second-class values** (§4.1, §5.4). A `view struct` may contain slice fields, other `view struct` types, and ordinary value fields, allowing parsers and cursors to bundle zero-copy slices with metadata.

```bl
pub view struct Line {
    pub bytes: [u8],
    pub no: u32,
}
```

### Second-Class Restrictions (`O010`)

To guarantee that a view never outlives the backing buffer it points into without requiring lifetime annotations, any violation of the following rules is rejected with diagnostic `O010`:

1. **No heap or aggregate storage:** A `view struct` (or slice `[T]`) must never be a field of a non-view `struct`, the payload of an `enum` variant, or the element type of an array, `Vec`, `Pool`, or `HashMap`.
2. **Mandatory `from` on return:** A function returning `[T]`, `str`, or a `view struct` must declare a `from p` provenance clause in its return type (`RetType = "->" ["inout" | "cap"] Type ["from" Ident]`).
3. **No `spawn` crossing:** A view or `from` result must never be passed as an argument to a `spawn` job in a `scope` block.
4. **No `take` mode:** Views do not own their underlying storage and cannot be passed or consumed in `take` mode.

## Borrowed Returns & Provenance Checking (`-> T from p`)

A function that extracts a sub-slice or constructs a `view struct` from an input parameter declares its storage provenance using `from p`, where `p` names a parameter of the function (§3.3, §5.4).

```bl
pub const PAYLOAD_MAX: usize = 1024;
pub const FRAMES_MAX: usize = 256;

struct Span {
    lo: usize,
    hi: usize,
    invariant self.lo <= self.hi && self.hi - self.lo <= PAYLOAD_MAX;
}

struct Frame {
    kind: u8,
    body: Span,
    next: usize,
}

pub struct Frames {
    items: [Frame; FRAMES_MAX],
    count: usize,
    invariant self.count <= FRAMES_MAX;
}

pub fn payload_bytes(frames: Frames, src: [u8], k: usize) -> [u8] from src
    requires k < frames.count
    requires frames.items[k].body.hi <= src.len
    ensures result.len <= PAYLOAD_MAX
{
    let b = frames.items[k].body;
    src[b.lo..b.hi]
}
```

### Static Provenance & Loan Rules

- **Return provenance check (§3.3):** On every return path of a function declared `-> V from p`, every view component of the returned value must derive its backing storage exclusively from parameter `p` or a projection of `p`. Returning a view into a local array or into a different parameter `q` is rejected during Tier 0 checking.
- **Caller loan extension (§5.1, §5.4):** When a caller binds `let slice = payload_bytes(frames, buf, 0);`, the root of the argument corresponding to `src` (`buf`) remains loaned in `in` mode until the last lexical use of `slice`. Any attempt to mutate or `take` `buf` while `slice` is still live fails with `O001`.

```bl invalid
fn bad_provenance(src: [u8], other: [u8]) -> [u8] from src {
    // Rejected: return value derives storage from `other`, not `src`
    other
}
```

## Lexical Mutable Projections (`-> inout T from self`)

To mutate an element inside a custom container or map without copying it out and back, a method may return an exclusive projection: `-> inout V from self`.

### Consumption via `with inout`

By grammar rule §3.3, an `-> inout` return value cannot be assigned to a `let` or `var` binding or used as an inline expression operand. It can be consumed **only** in the binding head of a `with` statement:

```bl fragment
with inout f = out.last() {
    f.kind = 7;
}
```

Inside the `with inout v = x.proj() { ... }` block:

1. **Parent freeze:** The root of `x` (`out`) is completely frozen for the entire lexical block. No `in`, `inout`, or `take` access to `out` (or any path rooted at `out`) is permitted until the closing `}`.
2. **Left-to-right multiple bindings:** A `with` statement with multiple bindings (`with inout a = ..., inout b = ... { ... }`) evaluates and freezes its right-hand sides strictly left to right.
3. **Invariant restoration at `}`:** If `x` is a struct with an `invariant` (accessed via a package-private projection), the parent's invariant is asserted (`V008`) at the closing `}` of the `with` block before `x` is unfrozen.

### Ban on `pub inout` Projections for Invariant Structs (`O003`)

If a struct declares an `invariant`, exposing a `pub` method that returns `-> inout ... from self` would allow external packages to mutate internal state and observe or leave broken invariants without knowing the private invariant formula. Therefore, **Rule `O003`** (§4.4, §5.4, Conformance Mutant M23) strictly forbids any `pub` function from returning `-> inout ... from self` when `Self` declares an `invariant`:

```bl invalid
struct Span {
    lo: usize,
    hi: usize,
    invariant self.lo <= self.hi;
}

impl Span {
    // ERROR O003: `pub` function returning `-> inout ... from self` is
    // forbidden on a struct that declares an `invariant`.
    pub fn hi_mut(inout self) -> inout usize from self {
        self.hi
    }
}
```

A private helper `fn hi_mut(inout self) -> inout usize from self` inside `Span`'s defining module is permitted, and the verifier checks `self.lo <= self.hi` at the closing `}` of every `with inout` block that calls it.

## Arena Pools & Instance-Branded Handles (`Pool[T, const N]`)

Graphs, doubly linked lists, and state machines with cross-references are expressed using fixed-capacity arena pools (`Pool[T, const N]`) indexed by lightweight `Handle` values (§5.5, R70).

- **Fresh ghost brand:** Each call to `Pool[T, N].new()` mints a fresh ghost instance identifier (`ghost brand: int`).
- **8-byte non-linear `Handle`:** A `Handle` is an 8-byte copyable (non-linear) value consisting of a 32-bit slot index, a 32-bit runtime generation counter, and `ghost brand: int` (which is erased at runtime per `G006`, leaving `@size_of(Handle) == 8`).
- **Static cross-pool safety (`V001`):** Pool operations `p.get(h)`, `p.set(h, v)`, and `p.remove(h)` carry the precondition `requires h.brand == p.brand`. Passing a handle allocated from `pool_a` into `pool_b` fails verification at the call site with `V001`.
- **Dynamic ABA safety & slot retirement:** When a slot is freed via `p.remove(h)`, its generation counter increments. Lookup with a stale handle whose runtime generation does not match the slot's current generation safely returns `.None`. If a slot's generation counter reaches `u32.MAX`, the slot is permanently retired on removal and never reallocated, making generation wraparound and ABA aliasing impossible.

```bl
pub fn pool_demo() -> void ! PoolErr {
    var nodes = Pool[Node, 128].new();
    let h = try nodes.insert(Node { val: 42 });
    let .Some(n) = nodes.get(h) else { return; };
    assert n.val == 42;
}
```

## Standard Collections: `Vec[T]` and `HashMap[K, V, const N]`

BiggerLang's standard collections enforce bounded memory allocation (TigerStyle) and bit-for-bit deterministic execution across native runs and `bl test --sim` (§5.5, §7.6).

### Fixed-Capacity `Vec[T]`

- **Linear ownership:** `Vec[T]` is a `linear struct` backed by a heap allocation acquired upfront via `Vec[T].with_capacity(cap alloc, n) -> Vec[T] ! AllocErr`.
- **Zero hidden reallocation:** `v.push(take item) -> void ! Full` appends within the pre-allocated capacity and fails with `.Full` if `v.len() == v.capacity()`. `Vec[T]` never implicitly reallocates or copies behind the caller's back.
- **Explicit reclamation:** A `Vec[T]` must be consumed before scope exit via `v.free(cap alloc)`.

### Deterministic `HashMap[K, V, const N]`

- **Inline open addressing:** `HashMap[K, V, const N]` stores up to `N` entries inline using open addressing with no heap indirection.
- **Key constraints:** `K` must implement `Eq + Hash`. Floating-point types (`f32`, `f64`) cannot implement `Eq` or `Hash` and are banned as map keys (§4.3).
- **Pinned SipHash-1-3:** Hashing uses SipHash-1-3 with a fixed all-zero key (Rule **D8** in §7.6). Randomized per-process hash seeds are banned so probe sequences are identical across platforms and simulation seeds.
- **Insertion-order iteration:** A dense side array tracks insertion order. Iterating over a `HashMap` always yields entries in deterministic insertion order, independent of table capacity or hash collisions.
- **Projection access:** In-place value mutation uses `with inout v = m.entry(k) { ... }`, freezing the map for the duration of the block.
