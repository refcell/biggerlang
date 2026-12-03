---
title: Expressions
description: Construct and select values, resolve bracket suffixes, and distinguish expression contexts from block statements.
---

# Expressions

A literal, a name, or a delimited form starts a primary expression. Suffixes extend it with selection, calls, or brackets. A final struct initializer is allowed only in contexts where `{` cannot instead start the next block.

```ebnf
Postfix<f> = Primary {Suffix} ["{" [List<FieldInit>] "}"] .
Postfix<t> = Primary {Suffix} .
Suffix     = "." Ident | "(" [List<Arg>] ")" | "[" List<IndexArg> "]" .
Arg        = [Mode] Expr<f> .
FieldInit  = Ident [":" Expr<f>] .
ArrayLit   = "[" [Expr<f> (";" Expr<f> | ["," [List<Expr<f>>]])] "]" .
```

`<f>` permits a struct literal at this level; `<t>` forbids it. Conditions, match scrutinees, and contract clauses use `<t>` so the parser can identify a following block without looking up a type. Operands inside parentheses, brackets, or braces reset to `<f>`. For example, `if fits(Cell { byte: 0 })` admits the literal because it is inside the call's parentheses.

## Constructing values

| Form | Example | Interpretation |
| --- | --- | --- |
| Scalar literal | `17`, `'A'`, `true` | Integer literals take their type from context; a character literal is an untyped integer |
| String or byte string | `"data"`, `b"data"` | A UTF-8 string view, or an array of four bytes |
| Array by enumeration | `[3, 5, 8]` | One element per expression |
| Array by repetition | `[0; 16]` | Sixteen elements initialized to zero |
| Struct literal | `Cell { byte }` | Shorthand for `Cell { byte: byte }`; the literal must establish the struct invariant |
| Variant | `.Some(7)`, `.None` | A tag with one payload, or a tag without a payload |

The head of a struct literal must be a path, optionally followed by one bracket suffix. A function call cannot be a struct-literal head. The initializer ends the postfix form: to select a field directly from a literal, group it first, as in `(Cell { byte: 0 }).byte`.

## Reading brackets

The parser builds the same bracket node for `repeated[u8]` and `pair[1]`. Resolution, not punctuation or whitespace, distinguishes instantiation from indexing.

```bl
fn repeated[T](value: T) -> [T; 2] {
    [value; 2]
}

fn second() -> u8 {
    let pair = repeated[u8](7);
    pair[1]
}
```

1. **Instantiation.** If the base is a path naming a generic item and the brackets immediately follow that path, match the arguments to the item's parameters. Arity must match (R040). A path can denote a type or a const. Array and slice types may be written `[T; N]` and `[T]`. A return-only type parameter must be supplied explicitly.
2. **Indexing.** Otherwise the base must be an array, slice, or `str` and there must be exactly one argument (T050). Indices and lengths use `usize`. Bounds are proof obligations and are checked at runtime unless certified for erasure.

`src[lo..hi]` excludes `hi`; `src[lo..=hi]` includes it. An open range such as `src[lo..]`, `src[..hi]`, or `src[..]` is legal only as the sole index argument. The availability of a range in a bracket does not make `lo..hi` a general-purpose binary expression.

## Values at the end of a block

A block takes the value of its final expression without `;`. A final `if`, `match`, bare block, or `scope` can also supply its value. Otherwise the block has type `void`. A non-tail `if`, `match`, block, or `scope` must be `void` or diverge (T041). An expression statement ending in `;` must be `void` (T040): the semicolon is not a discard operator.

```bl fragment
let chosen: u8 = if found { 1 } else { 0 };
```

Both branches here have tail values. The outer `let` requires a terminator despite the closing brace. In operand position `if` requires `else`; at the start of a statement it may omit it. A bare block is permitted among statements, but it is not itself a `Primary` that can follow `=`.

## Bounded specification expressions

```ebnf
Quant  = ("forall" | "exists") "(" Ident "in" Range ":" Expr<f> ")" .
Reduce = ("@sum" | "@count") "(" Ident "in" Range ":" Expr<f> ")" .
Range  = Expr<f> (".." | "..=") Expr<f> .
```

```bl fragment
assert forall(i in 0..src.len: src[i] <= 255);
```

For a byte slice `src`, this assertion holds for every element, including vacuously for an empty slice. The closing `)` ends the predicate: a following `&&` combines with the quantified expression, not with its body. `exists` asks whether there is a witness in the range. `@sum` totals a term and `@count` counts true predicates; both produce a mathematical `int` and give zero on an empty range. None of these forms supplies an executable loop guard or fuel bound.
