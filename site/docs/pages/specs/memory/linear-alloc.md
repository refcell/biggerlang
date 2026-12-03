---
title: Linear Resources, Defer State Machine & Allocation
description: Normative specification of linear structs, the Owned/Reserved/ErrReserved cleanup state machine, the 64 KiB stack budget, single-binding NRVO, and in-place heap construction.
---

# Linear Resources, Defer State Machine & Allocation

BiggerLang has no garbage collector and bans implicit destructors (`Drop`). Instead, heap allocations, file descriptors, network sockets, capability-minted tokens, and channels are represented as **`linear struct`** types checked by a deterministic Tier 0 ownership state machine (§5.2, §5.6).

## `linear struct` Semantics

A struct declared with the `linear` modifier must be consumed **exactly once** on every ordinary execution path (§4.1, §5.6).

```bl
pub linear struct Grant {
    pub src: usize,
    pub dst: usize,
    pub amount: u64,
}
```

### Consumption & Linearity Rules (`K001`, `K010`, `K012`, `K030`, `K031`)

1. **Exact single consumption (`K030`):** Every `linear struct` binding must be consumed exactly once before any ordinary exit. Leaving a linear variable unconsumed on any path, or using it after it has already been consumed, is rejected with `K030`.
2. **No implicit copy or `copy` operator (`K031`):** Applying unary `copy` to a linear value, or attempting to consume a linear value through an `in` or `inout` borrow, is rejected with `K031`.
3. **Four valid ways to consume a linear value:**
   - Passing it to a `take` parameter: `close(take handle);`
   - Returning it from the enclosing function: `return handle;` (or as the block tail expression)
   - Consuming a spawned job's linear result inside a `scope`'s `join` block (§7.3)
   - Destructuring all fields via `let S { f1, f2 } = x;` **inside `S`'s defining module** (if any field of `S` is itself linear, that field binding becomes a new `Owned` linear variable that must also be consumed).
4. **Generic type parameters (`K010`, `K012`, `K001`):**
   - Standard user-defined generic type parameters `[T]` can be instantiated **only** with non-linear types; instantiating a generic with a `linear struct` is rejected with `K010`.
   - Instantiating a non-blocking channel `Spsc[T, const N]` with a linear element type `T` reports the more specific diagnostic `K012` (§7.4), because unread buffered items must be droppable when the channel closes.
   - Containers that are polymorphic over potentially linear types (such as `Option[T]`, `Result[T, E]`, and `Box[T]`) use the `@affine` attribute, which is restricted to `std` (`K001` in user packages).

## Ownership State Machine & `defer` / `errdefer`

To make cleanup of linear resources ergonomic in the presence of early `return`, `fail`, and `try` propagation without hidden control flow, Tier 0 tracks every linear binding across three active states (`Owned`, `Reserved`, `ErrReserved`) plus the terminal `Consumed` state (§5.6, R69).

### Ordinary Exits & Defer Execution Order

- **Ordinary exits:** The block tail expression, `return`, `fail`, `try` error propagation, and `break` or `continue` statements that exit the lexical scope of a `defer`/`errdefer`. (A runtime trap aborts the job/process and is not an ordinary exit.)
- **LIFO order and no jumps (`T043`):** Registered `defer` and `errdefer` statements execute in last-in, first-out (LIFO) order as their enclosing block exits. `errdefer` runs **only** on failure exits (`fail` or `try` propagation). Jumping out of a `defer` or `errdefer` body via `return`, `fail`, `break`, or `continue` is rejected with `T043`.
- **Post-defer verification (§6.1):** Function postconditions (`ensures` and `ensures err`) and `inout` parameter invariants are verified **after** all `defer` and `errdefer` blocks have completed.

### State Transitions (`K030`–`K032`)

| Current State | Permitted Operations in Remaining Scope | Transition / Exit Requirement |
| :--- | :--- | :--- |
| **`Owned`** | `in`, `inout`, `take x`, `defer ... take x`, `errdefer ... take x` | Explicit `take x` (or return/destructure) transitions to `Consumed`. Reaching any ordinary exit while still `Owned` is **`K030`**. |
| **`Reserved`** | `in` and `inout` only (explicit `take x` is **`K030`**) | Entered via `defer ... take x ...`. The `defer` consumes `x` on every ordinary exit (both success and failure). |
| **`ErrReserved`** | `in`, `inout`, and **exactly one** explicit `take x` on the success path | Entered via `errdefer ... take x ...`. Failure exits prior to the explicit `take x` run the `errdefer` to consume `x`. The explicit `take x` transitions `x` to `Consumed` and disarms the `errdefer`. |

### Post-Take Failure Hazard (`K032`)

When a variable `w` is in `ErrReserved` (because `errdefer ... take w ...` is active), the function must eventually consume `w` via an explicit `take w` on the success path. However, if any failure exit (`fail` or `try`) remains reachable **after** that explicit `take w` within the lexical scope of the `errdefer`, taking that failure branch would execute the `errdefer` on an already-consumed resource. Tier 0 rejects any reachable failure exit after the explicit `take` of an `ErrReserved` binding with diagnostic **`K032`**.

```bl
pub enum IoErr { NotFound, Perm, DiskFull, BrokenPipe }

pub linear struct Reader { fd: u32 }
pub linear struct Writer { fd: u32 }

pub cap Fs {
    fn open(cap self, path: str) -> Reader ! IoErr;
    fn close(cap self, take r: Reader);
    fn create(cap self, path: str) -> Writer ! IoErr;
    fn remove(cap self, take w: Writer);
    fn pipe(cap self, r: Reader, inout w: Writer) -> void ! IoErr;
    fn commit(cap self, take w: Writer);
}

pub fn copy_file(cap fs: Fs, src: str, dst: str) -> void ! IoErr {
    let r = try fs.open(src);          // r: Owned
    defer fs.close(take r);            // r: Owned -> Reserved
    let w = try fs.create(dst);        // w: Owned
    errdefer fs.remove(take w);        // w: Owned -> ErrReserved
    try fs.pipe(r, inout w);           // r borrowed `in`, w borrowed `inout`; failure runs both defers
    fs.commit(take w);                 // w: ErrReserved -> Consumed (no `try` or `fail` follows)
}
```

If a fallible call were placed after `fs.commit(take w);`:

```bl invalid
pub fn broken_commit(cap fs: Fs, src: str, dst: str) -> void ! IoErr {
    let r = try fs.open(src);
    defer fs.close(take r);
    let w = try fs.create(dst);
    errdefer fs.remove(take w);
    fs.commit(take w);
    // ERROR K032: failure exit `try` is reachable after explicit `take w`
    // while `errdefer fs.remove(take w)` is still in scope.
    let extra = try fs.open(src);
    fs.close(take extra);
}
```

## Layout, Stack Budget & Single-Binding NRVO

### Deterministic Native Layout

- **Declaration order (§5.2, R71):** Struct fields are laid out in exact source declaration order with natural alignment and are never reordered by the compiler.
- **No FFI or packed layouts:** `@repr(C)`, packed struct attributes, `transmute`, and user FFI are banned. External wire and disk formats use explicit, verified byte codecs (such as `FrameParser` in §9c).
- **Ghost erasure (`G006`):** `ghost` fields are completely erased before codegen and never affect layout, `@size_of(T)`, or `@align_of(T)`.

### Stack Budget (`value_stack_max = 64 KiB`)

To guarantee bounded stack usage and prevent stack-overflow traps:

- **Per-value limit (`T070`):** Every by-value object, local variable, temporary, and parameter copy is limited to **`value_stack_max = 64 KiB`**. Any instantiation that creates a by-value type larger than 64 KiB is rejected with `T070`.
- **Debug generic frame extension (`C021`):** Under the layout-descriptor debug ABI (§8.3), generic-sized locals live in an aligned frame extension whose total size per function is capped at **`generic_local_max = 4 KiB`** (`C021`).
- **Reverse-edge resource summaries (§8.2):** Every function's exact stack frame size is recorded in package metadata and propagated along reverse call-graph edges during warm rebuilds.

### Result Slots & Guaranteed Single-Binding NRVO

BiggerLang guarantees copy-free construction of large stack aggregates (up to 64 KiB) through two mandatory lowering rules (§5.2, R67):

1. **Direct result-slot construction:** Any struct literal, array literal, or function call appearing in a block tail expression, a `return` statement, or the right-hand side of a `let`/`var` binding is constructed directly in the destination slot without an intermediate stack temporary.
2. **Guaranteed single-binding NRVO (Named Return Value Optimization):** If every return path of a function yields the same local variable `v` (or a struct/array literal constructed directly from such locals), `v` is allocated directly in the caller's result slot at function entry. Zero stack temporary is allocated in the callee and zero bytes are copied on return.

In the `Ledger` showcase (§9b), `genesis` initializes `var accounts = [Account { id: 0, balance: 0 }; 1024];` (16 KiB) and returns `Ledger { accounts }`. Guaranteed single-binding NRVO places `accounts` directly inside the caller's `Ledger` destination slot.

## In-Place Heap Construction (`alloc.make`)

Values larger than `value_stack_max` (64 KiB), or values whose lifetime must be dynamically managed via linear pointers, are constructed on the heap using `alloc.make(init)` (§4.1, §5.2, R67):

```bl
pub fn scratch_run(cap alloc: Alloc) -> void ! AllocErr {
    let b = try alloc.make([u8(0); 262_144]);
    defer alloc.free(take b);
}
```

- **Zero stack materialization:** `alloc.make(init) -> Box[T] ! AllocErr` first allocates a heap block of `@size_of(T)` bytes with alignment `@align_of(T)` from the `Alloc` capability, and then evaluates the initializer expression `init` **directly into the heap block's memory slot**. The value `T` is never materialized on the execution stack, making `alloc.make` mandatory for types exceeding 64 KiB.
- **Linear `Box[T]`:** `Box[T]` is an `@affine` `linear struct` owned by the caller. It is accessed by projection and must be explicitly released via `alloc.free(take b)` (or bound to a `Reserved`/`ErrReserved` cleanup path via `defer`/`errdefer`).
- **Deterministic simulation (`D9`, `D11`):** Under `bl test --sim`, the simulator's `Alloc` model assigns deterministic slot identifiers (always selecting the lowest free slot) and injects `.OutOfMemory` faults from the traced `fault` stream without exposing raw memory addresses.
