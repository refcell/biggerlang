---
title: Lexical Structure
description: Source encoding, comments, identifiers, the 50 reserved keywords, the closed @ token set, literals and punctuation of BiggerLang.
---

# Lexical Structure

The lexer turns UTF-8 source into tokens by **maximal munch**: at each position it takes the longest matching token. Whitespace, newlines and comments are trivia.

## Source text and comments

- Source is UTF-8. Identifiers, keywords and operators are ASCII; other characters may appear only in comments and in character and string literals.
- Newlines are ordinary whitespace. Statements end at `;`.

```ebnf
Comment    = "//" {NotLF} .
DocComment = "///" {NotLF} .
```

Both comment forms run to the end of the line. Block comments (`/* … */`) do not exist.

```bl
/// Default receive window, in bytes.
pub const WINDOW: usize = 65_536; // 64 KiB
```

## Identifiers

```ebnf
Ident = (Letter | "_") {Letter | Digit | "_"} .   (* minus keywords; lone "_" = wildcard *)
```

A lone `_` is the wildcard pattern, not an identifier.

**Predeclared identifiers** lex as `Ident`, are visible everywhere, and cannot be shadowed:

| Group | Names |
|---|---|
| Primitive types | `bool`, `u8`–`u64`, `usize`, `i8`–`i64`, `f32`, `f64`, `int`, `str`, `void` |
| Expression spellings of `?T`, `T ! E` | `Option`, `Result` |
| Variants | `Some`, `None`, `Ok`, `Err` |
| Receivers, reflection | `self`, `Self`, `meta` |

**Contextual identifiers** have meaning only in specific clauses and may appear only there (W4):

| Name | Allowed in | Denotes |
|---|---|---|
| `result` | `ensures` | The success value. |
| `error` | `ensures err` | The failure value of type `E`. |
| `old` | `ensures`, `ensures err`, loop `invariant` | `old(e)` is `e` at function entry. |

## Keywords

There are exactly **50** reserved keywords. Each is used by at least one grammar production, and none can be an identifier.

| Group | Keywords |
|---|---|
| Items | `use` `pub` `fn` `struct` `enum` `trait` `impl` `type` `const` `comptime` `linear` `view` `cap` |
| Bindings | `let` `var` `ghost` |
| Control flow | `if` `else` `match` `for` `in` `while` `break` `continue` `return` |
| Errors and cleanup | `try` `fail` `defer` `errdefer` |
| Modes and ownership | `inout` `take` `copy` `from` `with` |
| Concurrency | `scope` `spawn` `join` |
| Contracts | `requires` `ensures` `err` `invariant` `decreases` `bound` `assert` `where` `lemma` |
| Quantifiers, literals | `forall` `exists` `true` `false` |

`err` is reserved only so that `ensures err` parses with one token of lookahead. Inside that clause the failure value is `error`; writing `err` there is P031. `law`, `result`, `ok` and `old` are not keywords.

## The closed `@` set

An `@name` is one token, and the set is closed: any other name is L004. Attributes appear only before items; intrinsics only in expressions.

| Kind | Tokens |
|---|---|
| Attributes | `@derive(…)` `@bits` `@test` `@fuel(k)` `@trusted` `@affine` |
| Reducers (spec-only, type `int`) | `@sum(i in lo..hi: e)` `@count(i in lo..hi: p)` |
| Wrapping, saturating arithmetic | `@wrap_add` `@wrap_sub` `@wrap_mul` `@wrap_shl` `@sat_add` `@sat_sub` `@sat_mul` |
| Layout and casts | `@bitcast(T, x)` `@size_of(T)` `@align_of(T)` |

`@trusted` and `@affine` are reserved for the standard library (K001).

```bl
@derive(Eq, Hash)
pub struct Key { id: u64 }

fn checksum(src: [u8]) -> u8 {
    var acc: u8 = 0;
    for i in 0..src.len {
        acc = @wrap_add(acc, src[i]);
    }
    acc
}
```

## Literals

```ebnf
IntLit     = DecLit | "0x" HexDig {HexDig | "_"} | "0b" BinDig {BinDig | "_"} .
DecLit     = Digit {Digit | "_"} .
FloatLit   = DecLit "." Digit {Digit | "_"} [Exp] | DecLit Exp .
Exp        = ("e" | "E") ["+" | "-"] DecLit .
CharLit    = "'" (CharChar | Escape) "'" .
StrLit     = '"' {StrChar | Escape} '"' .
ByteStrLit = 'b"' {AsciiChar | ByteEsc} '"' .
Escape     = ByteEsc | "\u{" HexDig {HexDig} "}" .
ByteEsc    = "\" ("n" | "r" | "t" | "0" | "\" | "'" | '"') | "\x" HexDig HexDig .
```

| Literal | Rules | Type |
|---|---|---|
| Integer | Decimal, `0x` or `0b`. `_` only between two digits (L003). No suffixes. | From context; out of range is T011. |
| Float | A digit must follow `.`; an exponent alone also makes a float. No suffixes. | `f32` or `f64` from context. |
| Character | One Unicode scalar value or escape; not `'`, `\`, CR or LF. | Untyped integer. |
| String | Unicode scalar values and escapes; not `"`, `\`, CR or LF. | `str`, a validated UTF-8 view. |
| Byte string | Printable ASCII (`0x20`–`0x7E`) and byte escapes only. | `[u8; N]`. |
| Boolean | `true`, `false`. | `bool`. |

```bl fragment
let a: u32 = 1_000_000;
let mask: u8 = 0xF0;
let bits: u8 = 0b1010_0101;
let avogadro: f64 = 6.02e23;
let lambda = 'λ';
let greeting: str = "tab\there \u{1F600}\n";
let request = b"GET /\r\n";
```

Because a float needs a digit after `.`, ranges and field access never lex as floats: `0..n` is `0` `..` `n`, and `1..=9` is `1` `..=` `9`.

```bl fragment
for i in 0..n {
    total += xs[i];
}
let digit = c >= '0' && c <= '9';
```

## Punctuation

| Category | Tokens |
|---|---|
| Arithmetic | `+` `-` `*` `/` `%` |
| Bitwise and shift | `&` `\|` `^` `~` `<<` `>>` |
| Comparison | `==` `!=` `<` `<=` `>` `>=` |
| Logical | `&&` `\|\|` `!` `==>` |
| Assignment | `=` `+=` `-=` `*=` `/=` `%=` `&=` `\|=` `^=` `<<=` `>>=` |
| Access, ranges, separators | `.` `..` `..=` `,` `:` `;` `=>` `->` `?` |
| Delimiters | `(` `)` `[` `]` `{` `}` |

`!` is logical NOT in expressions and the error-union operator in types (`T ! E`). `?` appears only in types (`?T`). Expression and type positions never meet, so each token has one meaning where it occurs.

## Lexical diagnostics

| Code | Rejects |
|---|---|
| L001 | An unexpected character, a bad escape, an unterminated literal, or a forbidden token such as `::`, `:=` or `/*`. |
| L003 | A misplaced `_`, a missing digit, or a suffix on a numeric literal. |
| L004 | An `@` name outside the closed set. |
| L010 | `+%`, `-%` or `*%`. Use `@wrap_add`, `@wrap_sub` or `@wrap_mul`. |

```bl invalid
let a = 1_;
let b = 5u32;
let sum = a +% b;
let path = std::time;
@inline fn fast() {}
```
