# Research 04: Ownership, Value Semantics & Memory

**Recommendation:** Give BiggerLang values that can move and places that can be borrowed, but no safe reference *values*. Pass a place to read or update it now; store an owner or a checked handle to find it later.
This removes lifetime parameters from public APIs by giving up a specific capability: a callee cannot return a loan for its caller to keep. Fixed-capacity pools, scoped projections, and explicit allocation recover much of the systems-programming utility without recovering the lifetime problem.

## 1. Rust: the cost is escaping loans, not the `&` character

- Rust can store `&'a mut T` in a struct, return it, reborrow through it, or give it to a callback. The compiler must establish both *how long the referent is valid* and *what competing access is forbidden*.
- `struct Cursor<'a> { bytes: &'a [u8] }` exports a dependency on someone else's storage. A `Parser` that stores that cursor may need its own lifetime parameter even if it never directly borrows a byte.
- `'a: 'b` means `'a` outlives `'b`; it permits shortening a borrow where variance allows. It does not extend the owner's life. `&mut T` is invariant in `T`: replacing an elided annotation with “the longest lifetime” is not a general repair.
- `F: for<'a> Fn(&'a T)` requires a callback usable at **every** such lifetime, including one chosen inside the callee. `F: Fn(&'a T)` with an outer `'a` makes a different promise. The spelling difference is small; the API difference is not.
- Rust's [elision rules](https://doc.rust-lang.org/reference/lifetime-elision.html) already make `fn bump(x: &mut u32)` annotation-free. Ordinary borrowed inputs are not the strongest case for changing languages; *borrow-carrying results, aggregates, and generic adapters* are.
- Agent failure mode: giving two independent inputs and a result the same `'a` can make an implementation compile while unnecessarily restricting callers. Cloning to avoid the restriction can change allocation, latency, or even resource semantics.
- Compiler cost is not proportional to apostrophes. The [MIR checker](https://rustc-dev-guide.rust-lang.org/borrow_check.html) checks moves and borrows; [region inference](https://rustc-dev-guide.rust-lang.org/borrow-check/region-inference.html) propagates liveness and outlives constraints over control-flow locations. Elision does not remove that work.
- Verification benefits from Rust's existing exclusivity. The additional problem is *when an escaped mutable borrow's final value becomes the owner's value*. [RustHorn](https://doi.org/10.1007/978-3-030-44914-8_18) models mutable references using current and eventual values rather than abandoning ownership and modeling an arbitrary heap.
- **Evidence verdict:** escaping loans are the **first ownership feature to cut** for BiggerLang's goals. There is no established “#1” ranking across token count, agent failures, compiler time, and verification cost. Traits, macros, or solver obligations may dominate a given workload.
- Test that claim on equivalent finished APIs, including callers: count tokenizer-specific tokens and agent repairs, separate borrow-check time from total compile time, and compare proof obligations. Count the handles and scope blocks that replace lifetimes, too.

## 2. Access modes: distinguish a value from permission to access a place

A **place** is an owner or a projection such as `p.header.len`. A parameter mode grants permission over that place. It is not a type constructor: there is no `List<inout T>`, and no function returns `in T`.

| BiggerLang mode | Entry → exit | Caller-visible rule |
|---|---|---|
| `x: T` (default `in`) | initialized → initialized | Share read access; no overlapping writer. No copy or allocation implied. |
| `inout x: T` | initialized → initialized | Exclusive access; may read and replace. Caller regains an initialized place on success **and** ordinary error. |
| `take x: T` | initialized → moved from caller | Transfer ownership. Callee can return, store, or consume it; caller cannot reuse the old binding without reinitializing it. |
| `set x: T` | uninitialized → initialized | Exclusive initialization, no read of old bits. In v0.1 allow only infallible initializers; use an owned `Result<T,E>` for fallible construction. |

- Adopt one spelling per mode: `take`, not both `take` and `sink`. Keep `set` distinct from replacement so overwriting a live resource cannot masquerade as initialization.
- [Hylo (formerly Val)](https://hylo-lang.org/docs/reference/specification/) supplies the `let`/`inout`/`sink`/`set` vocabulary and [yielding subscripts](https://hylo-lang.org/docs/user/language-tour/subscripts/). Its specification discusses **stored projections**; the blanket ban proposed here is BiggerLang's simplification, not a claim about Hylo.
- [Swift exclusivity](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0176-enforce-exclusive-access-to-memory.md) applies to the *duration* of an access, not just individual loads and stores. Swift also uses dynamic enforcement in some cases; do not cite it as proof that every expressive design admits a static linear check.
- [SPARK ownership](https://docs.adacore.com/spark2014-docs/html/ug/en/source/access.html) separates moves, observers, and borrowers; its [anti-aliasing rules](https://docs.adacore.com/spark2014-docs/html/lrm/subprograms.html#anti-aliasing) cover interference with actual parameters and globals. SPARK also supports deep owning access types and traversal functions; BiggerLang need not copy all of them.
- **No escape** applies to struct/enum fields, containers, returned values, escaping closure environments, task queues, and suspended continuations. A synchronous `noescape` callback may access a projection; it may not stash or suspend it. This must hold through generic calls and effect handlers as well as direct calls.
- ABI choice is independent: a large `in` argument may travel as a machine address, and an `inout` update may happen in place. Neither exposes an address as a safe program value.

## 3. An exclusivity checker with a defensible linear bound

**Law:** for overlapping storage, permit any number of concurrent reads **or** one write-capable access. An access to a parent overlaps every descendant; two different nonoverlapping record fields do not conflict merely because they share a parent.

1. Open permissions at call arguments and explicit projection blocks; close at call/block exit. Keep earlier argument permissions active while evaluating later arguments in defined order. No loan remains live across a control-flow join unless its enclosing scope spans that join.
2. Resolve each access to a root plus field path. Treat dynamic indexing as a wildcard at that array, not as evidence that two runtime indices differ. Overlapping representations such as unions must share a conflict root.
3. Check ancestors for active conflicting accesses and the target's subtree counters for conflicting descendants. Increment/decrement counters along the path on open/close. No scan over all live borrows is necessary.
4. A reborrow delegates the parent's permission: suspend competing uses of the parent until the child closes. Resolve relative paths through a scoped permission token; do not mistake the reborrow for a competing independent root.
5. For a precise linear *implementation target*, bound projection depth in the compiler profile; use preindexed root/field IDs, constant-time child transitions, and constant work per traversed edge. Then checking costs `O(events × max_depth)`, linear in events at fixed depth. Otherwise quote the bound in **total path segments traversed**, not statements.
6. Require structured exits and lexical cleanup; do not silently add last-use inference, arbitrary path predicates, or unrestricted projected iterators. Those features invalidate this argument. The bound covers **exclusivity**, not move analysis, type checking, or SMT solving.
7. Diagnostic example: reject `swap(inout a[i], inout a[j])` and identify both conflicting places. Offer `swap_at(inout a, i, j)`: it takes one loan, checks bounds, and defines the equal-index case. No general theorem prover or Polonius-style loan propagation in the front end.

## 4. Why proofs get smaller

- For a deterministic, terminating, effect-free `f(inout s: S, x: X) -> R`, use the logical signature `F: (S, X) -> (S, R)`. At a call, bind `(s₁, r) = F(s₀, x)`; the symbol for every disjoint caller root stays unchanged.
- Example: `increment(inout p.count)` with precondition `old(count) < U32.max` gives `p₁ = update(p₀, count = p₀.count + 1)`. `p₁.tag = p₀.tag` follows from record update, not a quantified no-alias claim about all heap addresses.
- For two `inout` parameters the call-site checker establishes disjointness *before* importing the callee contract. For read-only aliases no writeback is needed. A call-scoped loan has no unknown future writeback point.
- Framing is automatic **outside the passed roots**. Pass a whole pool and its postcondition must still say which slots changed. Two handles can denote the same logical node; access exclusivity does not establish `h1 != h2`.
- Errors need an explicit post-state; `inout` does not imply rollback. Clock, IO, allocator state, atomics, and concurrent interference need explicit capability/state models. Without those qualifications a call is a transition relation, not a pure mathematical function.
- Value semantics must be transitive: an “immutable” argument cannot secretly confer authority to mutate a shared object. Expose such authority as a capability; isolate FFI behind audited wrappers that prove or assume a stated access contract.

## 5. Data structures and allocation without stored references

| Need | Representation | Consequence |
|---|---|---|
| Graph, including cycles | `Pool<Node,N>` owns nodes; edges are `Handle<Node>` values. | Cycles are data, not ownership cycles. Removing a node can leave stale edges; traversal must handle them or deletion must maintain a stronger invariant. |
| Tree | Bounded arena of nodes with child indices/handles; root is an ID. | Moving the tree does not move a borrowed address. Prove acyclicity separately if traversal termination depends on it. |
| LRU cache | Bounded slots, key → handle index, predecessor/successor handles. | Eviction invalidates the old generation; specify that the index and list agree. No self-referential struct or pinning. |
| Parser/buffer | Store offsets and lengths; bind a scoped slice of the current buffer when reading. | Check `start <= len` and `count <= len - start` before projection. Bind spans to a buffer/version if edits would change their meaning. |
| IO scatter/gather | Own buffers plus range descriptors; materialize address vectors inside a synchronous adapter. | Async submission must transfer buffers to a linear pending-operation owner until completion; “scope ended” does not mean DMA stopped. |

- `Handle<T>` is inert, copyable identity, not a dereferenceable pointer or authority. `Pool<T,N>` owns storage, occupancy, generation metadata, and a bounded free list. `T` prevents confusing a node with a packet, **not** confusing two pools of nodes.
- Resolve only with the pool present. Check pool identity, `index < N`, occupied bit, and generation equality **before** touching payload. A bounded index alone handles bounds, not stale reuse. Return `Stale`/`WrongPool` rather than manufacturing a view.
- Allocate a fresh pool identity or use a statically distinct pool brand; never recycle an identity while an old handle can survive. On generation exhaustion retire the slot, or reject reuse. “64-bit wrap is unlikely” is not a temporal-safety proof.
- Moving a pool preserves its identity; copying a live pool must not duplicate it. Reset invalidates **all** previous handles, including those for empty slots. Remaining capacity after retirement can be less than `N`; report `Full`.
- A read projection freezes relevant storage; a mutable projection suspends competing pool access. Obtain two mutable slots only through a primitive that validates both handles and checks distinctness *once* while holding the pool exclusively.
- [Vale's generational references](https://vale.dev/vision/safety-generational-references) motivate identity checks on access. Its [regions guide](https://vale.dev/guide/regions) labels region features planned. Borrow the stale-access insight, not a promise of free dereferences; BiggerLang resolves through a live owner, never through a potentially freed address.
- [Zig](https://ziglang.org/documentation/master/#Memory) makes the allocator a conventional API parameter rather than a universal implicit heap. Its slices carry address and length; neither slice bounds nor allocator selection proves the backing memory remains live.
- [TigerStyle](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/TIGER_STYLE.md) goes further: allocate backing memory at startup, size it from explicit limits, then reuse it. A fixed pool can still perform logical insert/remove operations after startup without invoking a heap allocator.
- BiggerLang default: caller storage, `Pool<T,N>`, and scratch arenas. A scoped scratch reset ends every projection; reject reset with outstanding linear payloads. Budget metadata, alignment, stack depth, and temporary buffers as well as `N × sizeof(T)`.
- Optional heap: require `inout Alloc` and a fallible allocation API. Return an owning block, not an allocator borrow; record allocator identity and require the matching capability at release. Allocator teardown requires zero outstanding blocks. Ordinary code with no such capability cannot grow a hidden heap.
- [Perceus in Koka](https://www.microsoft.com/en-us/research/wp-content/uploads/2021/06/perceus-pldi21.pdf) inserts precise reference-count operations and specializes reuse: when storage is uniquely owned it can back a new logical value. This is not static exclusivity; reference counting alone does not collect strong cycles.
- [Roc lists](https://roc-lang.org/docs/main/langref/lists/) illustrate the trade: an update can reuse a unique list's buffer but copy a shared list in `O(n)`; growing past capacity can still allocate. This is related implementation evidence, not a claim that Roc implements Koka's exact algorithm.
- Keep implicit RC/copy-on-write out of the bounded core. A shared immutable library type could be explicit about allocation, release work, and cross-thread count synchronization; it must not change the cost contract of ordinary value assignment.

## 6. Resource safety is stronger than memory safety

- Separate **Copy** (may duplicate) from **Drop** (may discard). An ordinary scalar has both; an affine owner cannot be copied but may be dropped; a linear transaction has neither. “Non-copyable” alone does not prevent leaks.
- [Austral](https://austral-lang.org/spec/spec.html) requires exact consumption of linear values and supports scoped borrowing. [Move abilities](https://move-language.github.io/move/abilities.html) independently control `copy` and `drop`; `store`/`key` address persistent storage and need not be imported. [Move references](https://move-language.github.io/move/references.html) cannot be stored in structs.
- Derive aggregate abilities structurally; only the defining module may discharge a primitive resource obligation. Disallow overwriting live linear fields, wildcard-discarding linear results, and dropping a pool containing live linear payloads. Moving an obligation into a container transfers it; it does not fulfill it.
- Track initialized/moved state on every ordinary exit, including early error returns. Require matching linear obligations at control-flow joins and loop back edges. Model cancellation as a checked cleanup exit, or forbid suspension while an unhandled linear obligation is live.
- `commit(take tx)` may return `Committed` or `Retry(tx, error)` if failure leaves the transaction open. The caller must match both arms; `abort(take tx)` consumes a still-open transaction. A linear lock guard similarly requires release; exact consumption alone does not prove absence of deadlock.
- The guarantee is **no silent discard on checked exits**, not guaranteed external cleanup after process death, nontermination, unsafe foreign code, or power loss. Recovery protocols, bounded retention, and OS cleanup solve different problems.

## 7. Same task in three APIs: retain one input's writable window

Choose one of two buffers and clear it. Rust and Zig can return the window; BiggerLang deliberately moves the operation *inside* the access. None of the three needs a heap allocation for this task.

```rust
fn choose<'a>(left: bool, a: &'a mut [u8], b: &'a mut [u8]) -> &'a mut [u8] {
    if left { a } else { b }
}
fn clear(left: bool, a: &mut [u8], b: &mut [u8]) {
    choose(left, a, b).fill(0);
}
```

```zig
fn choose(left: bool, a: []u8, b: []u8) []u8 {
    return if (left) a else b;
}
fn clear(left: bool, a: []u8, b: []u8) void {
    @memset(choose(left, a, b), 0);
}
```

```text
// BiggerLang proposal: Bytes is a scoped byte-window parameter, not a storable type.
fn clear(left: Bool, inout a: Bytes, inout b: Bytes) {
    if left { fill(inout a, 0) } else { fill(inout b, 0) }
}
struct Cursor { next: U32, end: U32 }       // durable position, no loan
fn clear_window(inout buf: Bytes, c: Cursor)
    requires c.next <= c.end && c.end <= buf.len
{
    fill(inout buf[c.next .. c.end], 0)    // permission ends at return from fill
}
```

- Rust's one `'a` exposes a common usable lifetime for the result; the caller may retain it. Zig returns the same shape without a static outlives or exclusivity contract. BiggerLang has no `choose -> Bytes`; persist a selector/range or pass a synchronous `noescape` operation when the choice must be abstracted.
- **Cost of the choice:** view-returning parsers, borrowed iterators, intrusive structures, and shared graph updates need redesigned APIs. Measure caller code, bounds checks, handle footprint, and projection ergonomics before declaring victory on signature tokens.
- **Adoption gate:** first check rejection of escaped views, overlapping reborrows, cross-pool/stale handles, and forgotten error-path resources: each can corrupt caller-visible state despite locally plausible code. Then benchmark whole parser, cache, and IO paths against equivalent Rust/Zig versions; fast checking is valuable only if safe programs remain practical.