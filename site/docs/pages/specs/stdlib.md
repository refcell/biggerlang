---
title: Built-ins & Standard Library
description: The closed intrinsic set, prelude types, checked conversions, collections, allocation, pools, and channels.
---

# Built-ins & Standard Library

BiggerLang's built-in surface is deliberately closed. Primitive operations have checked semantics, allocation is explicit, collections have deterministic behavior, and standard-library-only escape hatches remain visible to `bl audit`.

## Prelude and built-in types

Primitive type names, `int`, `str`, `void`, `Option`, `Result`, `Some`, `None`, `Ok`, `Err`, `self`, `Self`, and `meta` are predeclared identifiers. They lex as identifiers but cannot be shadowed.

| Type or family | Meaning |
| --- | --- |
| `bool` | Boolean values `true` and `false`. |
| `u8`–`u64`, `i8`–`i64` | Fixed-width unsigned and signed integers. |
| `usize` | A distinct 64-bit type for indices and lengths, losslessly convertible to and from `u64`. |
| `f32`, `f64` | Canonical IEEE-754 floating-point values. |
| `void` | The absence of a value; omitted return types mean `void`. |
| `int` | Mathematical integers for ghost code and specifications, with widened exact arithmetic. |
| `str` | A validated UTF-8 view with `.len: usize`. |
| `[T; N]` | A fixed-size array. |
| `[T]` | A slice view. |
| `?T` / `Option[T]` | `.Some(T)` or `.None`. |
| `T ! E` / `Result[T, E]` | `.Ok(T)` or `.Err(E)`, where `E` is an enum. |

Character literals are untyped integers. `b"…"` produces `[u8; N]`. Float literals cannot be patterns, and float fields are excluded from `Eq`, `Ord`, and `Hash` derives.

Indices and lengths use `usize`. Out-of-bounds indexing is a verification condition and a runtime trap. Array and slice `a.swap(i, j)` is the standard operation for exchanging dynamically indexed elements without creating overlapping loans.

## Checked conversions and numeric helpers

For a numeric target type `T`, the conversion families are:

| Form | Behavior |
| --- | --- |
| `T(x)` | Lossless conversion only. |
| `T.exact(x)` | Checked conversion. |
| `T.wrap(x)` | Wrapping conversion. |
| `T.check(x)` | Returns `?T`, preserving failure as a value. |
| `f64.round(x)` | Explicit integer-to-`f64` conversion when exactness cannot be guaranteed. |

Integer `+`, `-`, and `*` require exact representable results. Division and shifts have explicit validity conditions; wrapping and saturation must use the intrinsics below rather than alternative operator spellings.

Float-to-integer conversion traps if the input is NaN or its truncated value is outside the target range; both cases are VCs. `f64(x)` is permitted only when always exact. Standard `min` and `max` order `-0.0 < +0.0` and propagate NaN. Fast-math, FMA contraction, and libm are not available.

## Closed `@` token set

Each `@name` is one token. Any name outside this table is L004. Attributes may appear only on items; intrinsics may appear only in expressions.

| Token | Rule |
| --- | --- |
| `@derive(Eq, Ord, Hash, Debug)` | Derives the listed implementations. It is forbidden on types with float fields. |
| `@bits` | Selects whole-function bit-vector reasoning for widths up to 64. |
| `@test` | Marks a test; every parameter must be in `cap` mode. |
| `@fuel(k)` | Bounds SMT unfolding of a recursive `ghost fn`; it does not replace the required termination proof. |
| `@trusted`, `@affine` | Reserved for the standard library under K001. |
| `@sum(i in lo..hi: e)` | Specification-only mathematical sum with type `int`. |
| `@count(i in lo..hi: p)` | Specification-only count of satisfying indices with type `int`. |
| `@wrap_add`, `@wrap_sub`, `@wrap_mul` | Arithmetic modulo `2^W`. |
| `@wrap_shl` | Wrapping shift left; the count must still satisfy `k < W`. |
| `@sat_add`, `@sat_sub`, `@sat_mul` | Saturating arithmetic. |
| `@bitcast(T, x)` | Reinterprets same-size scalar values only. |
| `@size_of(T)` | Compile-time size as `usize`. |
| `@align_of(T)` | Compile-time alignment as `usize`. |

The type operand of `@bitcast`, `@size_of`, and `@align_of` uses expression-form type syntax: `T`, `Option[T]`, `[T; N]`, or `[T]`, not prefix `?T`.

```bl fragment
let masked = @wrap_add(acc, src[i]);
let saturated = @sat_add(total, delta);
let width = @size_of(Option[u64]);
```

There is exactly one canonical wrapping spelling. The old operator forms are lexical errors:

```bl invalid
let next = current +% delta;
```

### Reducer guarantees

Reducers may project fields, as in `@sum(i in 0..n: rows[i].balance)`. Their certified standard-library axioms cover:

- **Empty ranges:** the result is zero.
- **Splitting:** a range may be split at any `m` in `lo..=hi`.
- **Point updates:** after `a[k] = v` or `a[k].f = v`, the reducer changes by `new(k) - old(k)` when `k` is in range, provided all other summands are proved unchanged.
- **Disjoint-field framing:** writing field `g` does not change a reducer that reads only a distinct field `f`.
- **Repeated literals:** a constant summand `c` contributes `max(0, hi - lo) * c` over a valid repeated projection.

## Allocation and linear ownership

`copy e` duplicates a non-linear value. Copying a linear value, or consuming a value the caller does not own, is K031. `take` moves ownership; using the moved value afterward is K030.

| API | Contract |
| --- | --- |
| `alloc.make(init) -> Box[T] ! AllocErr` | Evaluates `init` directly in the new heap block and returns a linear box. |
| `alloc.free(take b)` | Consumes and releases a `Box`. |

Values above the 64 KiB by-value stack limit must be constructed with `alloc.make`; no oversized stack temporary is created. `Box` has no implicit destructor or garbage-collected cleanup.

## Fixed-capacity collections

### `Vec[T]`

`Vec[T]` is linear and has fixed capacity. `Vec[T].with_capacity(cap alloc, n)` establishes that capacity explicitly.

- `push` returns `void ! Full`.
- There is no hidden reallocation.
- `v.free(cap alloc)` releases the vector and its storage.

Allocation and exhaustion therefore appear in signatures and control flow rather than occurring implicitly.

### `HashMap[K, V, const N]`

`HashMap` uses inline open addressing with capacity fixed by `N`.

- Keys implement `Eq + Hash`; float keys are banned.
- Hashing is SipHash-1-3 with a fixed all-zero key.
- Iteration follows insertion order, maintained in a dense side array.
- Entries are accessed through a lexical exclusive projection:

```bl fragment
with inout v = m.entry(k) {
    v.count += 1;
}
```

The fixed hash key and insertion-order iteration are required for deterministic simulation.

### `Pool[T, const N]` and `Handle`

Each `Pool.new()` mints a fresh ghost brand. A `Handle` is 8 bytes and non-linear; it carries its pool brand as a ghost field and a runtime generation.

- `get`, `set`, and `remove` require `h.brand == p.brand`. Mixing handles from different pools is a proof error.
- A stale generation returns `.None`.
- A slot whose generation counter would wrap is retired rather than reused unsafely.

Branding prevents cross-pool confusion statically, while generations detect stale handles dynamically.

## SPSC channels

`Spsc[T, const N]` is a bounded, non-blocking, single-producer/single-consumer queue. `T` must be non-linear under K012.

| API | Result |
| --- | --- |
| `Spsc[T, N].open(cap alloc)` | `Chan[T, N] ! AllocErr` |
| `tx.try_send(v)` | `bool` |
| `rx.try_recv()` | `?T` |
| `Spsc.close(take ch, cap alloc)` | Consumes the channel and releases its storage |

`Chan` is linear and exposes `tx` and `rx` fields. It declares no invariant, allowing sibling jobs to borrow the two ends exclusively. Buffered elements must be droppable at close, which is why linear elements are forbidden. There are no blocking operations or `select`.

## Standard capabilities and compile-time environment

`Alloc` grants allocation authority; `Tasks` grants structured spawning authority. Standard capability paths include `std.net.Net` and `std.time.Clock`. Applications may bundle capabilities into user-defined `cap` declarations, but cannot construct or forge the underlying sealed values.

`meta.*` exposes compile-time information visible at the call site. Comptime evaluation is typed and hermetic: it has no capabilities, I/O, time, randomness, or runtime inputs. It cannot return types or create declarations.

`@trusted` and `@affine` are not user extensibility hooks. They are restricted to the standard library by K001, and `bl audit` lists every `@trusted` use. General type parameters accept non-linear types under K010; standard containers polymorphic over linear types require the standard-only `@affine` mechanism. `Spsc` retains its more specific K012 element restriction.

The prelude and library intentionally provide no ambient global allocator, random source, clock, blocking channel, hidden reallocation, garbage collector, or user-defined intrinsic namespace. Every extension of authority remains explicit, bounded, and auditable.
