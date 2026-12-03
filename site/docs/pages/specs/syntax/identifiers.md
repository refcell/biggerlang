---
title: Identifiers
description: How BiggerLang distinguishes user-defined names, reserved words, contextual names, paths, and built-in @ tokens.
---

# Identifiers

A name may start with an ASCII letter or an underscore. Subsequent characters may also be decimal digits. Source files are UTF-8, but the alphabet for names is ASCII: `byte_count`, `_next`, and `Frame2` are identifiers. The spelling `_` on its own is a wildcard, not a name.

```ebnf
Letter = "A" … "Z" | "a" … "z" .
Digit  = "0" … "9" .
Ident  = (Letter | "_") {Letter | Digit | "_"} .  (* excluding keywords and lone "_" *)
Path   = Ident {"." Ident} .
AtName = "@" Letter {Letter | Digit | "_"} .     (* closed set *)
```

A dot separates path segments; it is not part of an identifier. `use std.time.Clock;` names a path with three segments. The same punctuation selects a field or method in an expression. There is no `::` path separator.

## Reserved words

The following 50 spellings are keywords. They cannot name a local, parameter, field, type, or path segment. The groups indicate common uses, not restrictions on where a keyword can occur.

| Use | Keywords |
| --- | --- |
| Items and visibility | `use`, `pub`, `fn`, `struct`, `enum`, `trait`, `impl`, `type`, `const`, `comptime`, `linear`, `view` |
| Bindings and branches | `let`, `var`, `if`, `else`, `match` |
| Iteration and jumps | `for`, `in`, `while`, `bound`, `break`, `continue`, `return` |
| Failure and cleanup | `try`, `fail`, `defer`, `errdefer` |
| Access and ownership | `inout`, `take`, `copy`, `from`, `with`, `cap` |
| Scoped work | `scope`, `spawn`, `join` |
| Specifications and proofs | `requires`, `ensures`, `err`, `invariant`, `decreases`, `assert`, `where`, `forall`, `exists`, `ghost`, `lemma` |
| Boolean literals | `true`, `false` |

Keywords are whole tokens. `return_code` is one identifier, not `return` followed by `_code`. Trait laws use `lemma`; `law` is not reserved.

## Names supplied by the language

A predeclared name lexes as an identifier. Unlike a fresh identifier, it already has a meaning and cannot be shadowed.

| Group | Names |
| --- | --- |
| Scalars and built-in types | `bool`, `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`, `i64`, `usize`, `f32`, `f64`, `int`, `str`, `void` |
| Options and error unions | `Option`, `Result`, `Some`, `None`, `Ok`, `Err` |
| Receiver, enclosing type, metadata | `self`, `Self`, `meta` |

`?T` is type syntax. Where a type must be written in expression form, use `Option[T]`. Likewise, `Result[T, E]` is the expression spelling of `T ! E`. In a pattern, `.None` tests the option tag; a bare, single-segment pattern name introduces a binding rather than looking up a value.

## Names supplied by a clause

| Name | Valid context | Meaning |
| --- | --- | --- |
| `result` | Success `ensures` | The value returned on success |
| `error` | `ensures err` | The enum value delivered on failure |
| `old(e)` | Either kind of postcondition, or a loop `invariant` | The value of `e` at function entry, after parameter binding |

```bl
enum ReadErr { End }

fn first(src: [u8]) -> u8 ! ReadErr
    ensures src.len > 0
    ensures result == src[0]
    ensures err error == .End
{
    if src.len == 0 {
        fail .End;
    }
    src[0]
}
```

The first success clause establishes that the index in the next clause exists. The failure clause needs no index: `err` selects the exit and `error` names its value. `err` itself is not an expression. Inside a loop invariant, `old(e)` still refers to function entry, **not** to the previous iteration. An `assert` cannot mention `old`.

## Names beginning with `@`

An `@name` is a single token drawn from a closed set, not a path into a namespace. `@bits` is an item attribute, `@wrap_add` is an expression intrinsic, and `@sum` introduces a bounded reducer. Declaring a function cannot introduce a new `@` token. An unknown spelling is a lexical error (L004).
