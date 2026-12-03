---
title: Operators
description: Read the precedence ladder, group restricted operator families, and choose checked, wrapping, or saturating arithmetic.
---

# Operators

Arithmetic has the usual product-before-sum grouping, but there is no general precedence ordering among arithmetic, shifts, and bitwise operators. At one binary level, choose **one** family. Use parentheses to make a result from one family an operand of another.

```ebnf
Expr<n>   = Imply<n> .
Imply<n>  = Logic<n> ["==>" Imply<n>] .
Logic<n>  = Cmp<n> ["&&" Cmp<n> {"&&" Cmp<n>} | "||" Cmp<n> {"||" Cmp<n>}] .
Cmp<n>    = Binary<n> [CmpOp Binary<n>] .
Binary<n> = Unary<n> BinTail<n> .
BinTail<n> = "&" Unary<n> {"&" Unary<n>} | "|" Unary<n> {"|" Unary<n>}
           | "^" Unary<n> {"^" Unary<n>} | ShiftOp Unary<n>
           | {MulOp Unary<n>} {AddOp Unary<n> {MulOp Unary<n>}} .
Unary<n>  = ("-" | "!" | "~" | "try" | "copy") Unary<n> | Postfix<n> .
```

## Precedence, loosest first

| Level | Forms | Grouping rule |
| --- | --- | --- |
| 1 | `==>` | Right-associative: `p ==> q ==> r` means `p ==> (q ==> r)` |
| 2 | `&&` or `\|\|` | Chain one kind only. Parenthesize a change of kind (P012) |
| 3 | `==`, `!=`, `<`, `<=`, `>`, `>=` | At most one comparison at this level (P013) |
| 4 | Arithmetic, one shift, or a chain of identical bitwise operators | `*`, `/`, `%` bind tighter than `+`, `-`. Do not mix families (P014) |
| 5 | Prefix `-`, `!`, `~`, `try`, `copy` | Each takes a unary operand |
| 6 | Selection, call, brackets, struct construction | Postfix forms bind tightest |

Write `lo <= x && x < hi` for a half-open interval; a comparison cannot serve as the middle of a chain. A mask **can** appear directly on one side of a comparison: `byte & 0x0F == 1` means `(byte & 0x0F) == 1`. Parentheses are needed when combining a shift with a bitwise operator:

```bl
fn widen_word(hi: u8, lo: u8) -> u16 {
    (u16(hi) << 8) | u16(lo)
}
```

Widening `hi` before shifting makes room for its eight settable bits. The parentheses separate the shift from the bitwise OR; neither family takes precedence over the other. Grouping is also required for a second shift, even one in the same direction.

## Checked machine arithmetic

Integer operands must have the same type, except that a shift count may have any unsigned type. Literals adapt to the expected type if they fit; a literal outside its range is T011. An executable integer operation below adds a safety obligation. If its condition fails at runtime, the operation traps rather than returning a wrapped value.

| Operation | Result and safety condition |
| --- | --- |
| `a + b`, `a - b`, `a * b` | The exact result must fit the operand type |
| `a / b`, `a % b` | Nonzero divisor; exclude the signed minimum divided by `-1` case. Signed division truncates toward zero; the remainder has the dividend's sign or is zero |
| `a << k` | `k` must be less than the width. No set bit may be lost and the sign must be preserved |
| `a >> k` | `k` must be less than the width. Unsigned shift is logical; signed shift is arithmetic |
| `-a` | For signed integers, `a` must not be the minimum. Unary minus also accepts floats |

Signed division and signed right shift differ on negative odd operands: `-3 / 2` is `-1`, while `-3 >> 1` is `-2` for a signed machine value. `!` negates a `bool`; `~` complements an unsigned integer. Neither is a numeric conversion. Integer arithmetic in specifications is widened and exact; an arithmetic identity in a postcondition does not excuse overflow in the executable body.

## Choosing overflow behavior

```bl fragment
let checksum: u8 = @wrap_add(255, 1);
let clipped: u8 = @sat_add(255, 1);
```

`checksum` is `0`, while `clipped` is `255`. Ordinary addition at the same width would trap. Choose the operation according to what that boundary means in the algorithm.

| Intent | Spelling | Boundary behavior |
| --- | --- | --- |
| Modular arithmetic | `@wrap_add`, `@wrap_sub`, `@wrap_mul` | Compute modulo two to the power of the operand width |
| Wrapping left shift | `@wrap_shl` | Discard bits above the width; the count must **still** be less than the width |
| Saturating arithmetic | `@sat_add`, `@sat_sub`, `@sat_mul` | Clamp the result to the representable range |
| Integer conversion | `T(x)`, `T.exact(x)`, `T.wrap(x)`, `T.check(x)` | Respectively require lossless conversion, check with a trap, wrap, or return `?T` |

There is no wrapping infix spelling. Assignment operators, including `+=`, `%=`, and `<<=`, are statements on places, not expressions that return the updated value. `take`, `inout`, and `cap` are modes in designated grammar positions, not unary operators. In `take copy x`, `take` marks the argument and `copy x` is the expression.
