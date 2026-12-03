---
title: Modules and Packages
description: Packages, the acyclic import graph, `use` declarations, visibility, attributes and the files that make up a BiggerLang project.
---

# Modules and Packages

BiggerLang has one unit of code organization: the **package**. A package is a directory of `.bl` files. There are no nested module declarations, no glob imports and no re-exports, so the import graph is the whole story.

## Source files and packages

- Source files use the `.bl` extension and are encoded as UTF-8. Identifiers and operators are ASCII.
- One directory is one package.
- The import graph between packages must be a directed acyclic graph.
- Other project files are `bl.toml` (the manifest), `<pkg>.blmeta` (compiler metadata) and `*.simtrace` (deterministic simulation traces).

A file is a sequence of items followed by end of file:

```ebnf
File = {Item} EOF .
Item = {AtName ["(" List<AttrArg> ")"]} ["pub"] Decl .   AttrArg = Ident | IntLit .
Use = "use" Path ";" .   Path = Ident {"." Ident} .
```

## Imports

A `use` item names one path and ends in `;`. Segments are separated by `.`, never `::`.

```bl
use std.net.Net;
use std.time.Clock;

pub const RETRY_MAX: u32 = 3;
```

The rules are deliberately small:

| Rule | Consequence |
|---|---|
| One path per `use` | There is no brace list and no glob (`use a.*;` does not parse). |
| No re-exports | `pub use` is rejected (W3). A package can only expose items it defines. |
| No cycles | A package that imports itself, directly or transitively, is rejected. |

```bl invalid
pub use std.net.Net;
```

The parser applies these rules without symbol lookup (R46). Whether a path names a real package or item is decided later, by the resolver.

## Visibility

Items without `pub` are private to their defining package. `pub` is written after any attributes and before the declaration.

```bl
pub struct Point {
    pub x: i32,
    pub y: i32,
    secret: i32,
}

fn helper(p: Point) -> i32 {
    p.secret
}
```

Visibility also applies to fields and to the items of an inherent `impl`. Three places never accept `pub` (W3):

- `use` items;
- trait items;
- the items of a trait `impl`.

## Attributes

An attribute is an `@name` token, optionally followed by an argument list, attached to an item. The `@` set is closed (R18): a name outside it is a lexical error (L004). Each attribute must suit the kind of item it decorates (W3).

```bl
@derive(Eq, Ord, Hash)
pub struct Id {
    raw: u64,
}

@test
fn smoke(cap clock: Clock) {
    let t = clock.now();
}
```

`@trusted` and `@affine` are reserved for the standard library (K001). `@derive` is not allowed on types with float fields.

## Item contexts

W3 fixes where each kind of body can appear:

- A `;` body (a signature without a block) is allowed only in a `trait` or a `cap`.
- `comptime assert`, `const`, `type` and `use` always end in `;`.
- Items that end in `}` take no `;`.

```bl
pub trait Hash {
    fn hash(self) -> u64;
}

pub cap Clock {
    fn now(cap self) -> u64;
}
```

```bl invalid
fn orphan(x: u32) -> u32;
```

## Related pages

- [Grammar](/specs/syntax/grammar) gives the complete `Decl` production.
- [Data types](/specs/types/data-types) covers `struct`, `enum` and `cap` declarations.
