---
title: Data Types
description: Structs, linear and view structs, enums, option and error unions, arrays, strings, capabilities and refinement types in BiggerLang.
---

# Data Types

This page covers the types you declare and the built-in sum and sequence types. Parameter modes and arithmetic are in the [overview](/specs/types/overview).

## Structs

A struct is a nominal record. Fields are private unless marked `pub`, and a `ghost` field (`ghost audited: bool`) exists only for verification. A struct may carry `invariant` clauses, which end in `;`.

```ebnf
StructDecl = "struct" Ident [TParams] "{" [List<Field>] {Invariant} "}" .
Field = ["pub"] ["ghost"] Ident ":" Type .   Invariant = "invariant" Expr<f> ";" .
```

```bl
pub struct Account {
    pub id: u32,
    balance: u64,
    invariant self.balance <= 1_000_000;
}

fn open(id: u32) -> Account {
    Account { id: id, balance: 0 }
}
```

Struct literals are written `Path { field: value }`; the grammar lets a field initializer omit `: value`. Reads of array elements through `in` or `inout` assume the element invariant, and writes to `a[i]` and `a[i].f` assert it.

## Linear and view structs

Two modifiers change how values may be used.

| Declaration | Rule |
|---|---|
| `linear struct` | Never implicitly copied or dropped. Each value must be consumed exactly once on every path. |
| `view struct` | Second-class. It can be returned only with `from`. |

```bl
linear struct Ticket {
    id: u32,
}

view struct Window {
    start: usize,
    len: usize,
}

fn first(buf: [u8], n: usize) -> Window from buf {
    Window { start: 0, len: n }
}
```

`from p` must name a parameter, and every return path must derive its result only from `p` or a projection of `p`. A result rooted in a local is rejected.

## Enums

An enum has variants that carry at most one payload. `..E` spreads every variant of another enum into this one. A tag's identity is its name together with its payload type, so a duplicate name is an error (R032).

```bl
pub enum FrameErr { Short, BadMagic(u32) }
pub enum StreamErr { ..FrameErr, TooMany }

fn classify(e: StreamErr) -> u32 {
    match e {
        .Short => 1,
        .BadMagic(m) => m,
        .TooMany => 3,
    }
}
```

Variants are written with a leading dot when the enum is known from context. Patterns that name a single segment always bind a new name; compare against a constant with a guard instead.

## Option and error unions

`?T` has the variants `.Some` and `.None`. `T ! E` has `.Ok` and `.Err`, is must-use, and requires `E` to be an enum. In expression position, write `Option[T]` and `Result[T, E]`. Error unions do not nest, and `?T ! E` parses as `(?T) ! E`.

```bl
fn find(xs: [u32], key: u32) -> ?usize {
    for i in 0..xs.len
        invariant i <= xs.len
    {
        if xs[i] == key { return .Some(i); }
    }
    .None
}

fn pop(inout stack: Stack) -> u32 ! StackErr {
    if stack.top == 0 { fail .Empty; }
    stack.top -= 1;
    stack.items[stack.top]
}
```

Inside a function returning `T ! E`, the tail and `return` values have type `T`, and `fail e` takes `e: E`. `try` unwraps a failure-capable call and propagates the error, widening only if every tag of the source exists in the target with the same identity (T080). A non-void expression statement is an error (T040), which is what makes the result must-use.

## Arrays, slices and strings

`[T; N]` is an array of known length, `[T]` is a slice, and `str` is a validated UTF-8 view. Indices and lengths are `usize`. An out-of-bounds index is a verification condition and traps at runtime.

```bl
fn last(xs: [u8]) -> u8
    requires xs.len > 0
{
    xs[xs.len - 1]
}

fn middle(xs: [u8]) -> u8
    requires xs.len > 2
{
    xs[1]
}
```

Open ranges (`a..`, `..b`, `..`) are allowed only as the sole argument of an index bracket. A byte-string literal `b"ab"` has type `[u8; 2]`.

## Capabilities

A `cap` declaration is a sealed interface to an effect. Capabilities are passed only in `cap` mode, and exclusivity is tracked per path: `b.f1` and `b.f2` are disjoint, while `b` conflicts with `b.f`.

```bl
pub cap Clock {
    fn now(cap self) -> u64;
}

pub cap App {
    net: std.net.Net,
    clock: std.time.Clock,
}
```

## Aliases and refinements

`type A = T;` is a transparent alias. `type R = T where P;` is nominal: `R(x)` checks `P`, `R.check(x)` returns `?R`, `R` may be read as `T`, and every write re-checks `P`.

```bl
pub type Cap = u32 where self > 0 && self <= 1_048_576;

pub struct Buf[T, const N: Cap] {
    items: [T; usize(N)],
    len: u32,
    invariant self.len <= N;
}
```

For `const N: R`, the predicate `P[N/self]` is assumed throughout the item and checked at each instantiation (C010). A type argument that is a bare path may name a type or a const. Any other const argument needs parentheses, as in `Buf[T, (2 * N)]`.

## Size limits

A by-value object is at most 64 KiB (T070); larger values go through `alloc.make`. `Spsc[T, const N]` requires a non-linear `T` (K012).

## Authoring result
- Correct: All 18 ` ```bl ` blocks parse (`python3 scripts/check_specs.py` on the four files reported "Parsed 18/18 BiggerLang blocks"). The five EBNF blocks in `grammar.md` match §3 of the constitution exactly (compared programmatically). W1–W5, R-INST, Fact K and the 12-row choice-point table are included, and the table text is unchanged.
- Note: The grammar page has no separate FIRST set table because the constitution has none. I added one derived line, F(Expr), from the `Primary` and `Unary` productions. Check that it matches your intent.
- Note: The constitution calls a visibility scope a "module" in one place and a "package" elsewhere. `modules.md` says "private to their defining package". Confirm this wording.
- Note: Two behaviours rest on my reading of the constitution, not on explicit text. `modules.md` says "a package that imports itself … is rejected", and `data-types.md` says "variants are written with a leading dot when the enum is known from context". Neither names a diagnostic code. Soften or remove them if you want strict traceability.
- Note: The `AtName` comment in the lexical EBNF still says "closed set §2.2" so the block stays verbatim. The keywords section carries a one-line pointer to the `@` list on the same page.
- Note: In `modules.md` I changed one line after my last parse check: the trait-impl bullet now reads "the items of a trait `impl`." That block is prose, so it can't affect the parse.
