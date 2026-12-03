---
title: Control flow
description: Select paths with if and match, bound loops, propagate errors, and attach cleanup to ordinary exits.
---

# Control flow

`if` selects a block by a Boolean condition; `match` selects an arm by a pattern and an optional guard. Neither standalone form takes a trailing semicolon. If the entire construct is the operand of a `let`, assignment, or `return`, the **outer statement** still needs its terminator.

```ebnf
IfStmt    = "if" Expr<t> Block ["else" (IfStmt | Block)] .
IfExpr    = "if" Expr<t> Block "else" (IfExpr | Block) .
MatchExpr = "match" Expr<t> "{" Arms "}" .
Arms      = [Pattern ["if" Expr<t>] "=>" ArmBody] .
ArmBody   = Block [","] Arms | (Expr<f> | Jump) ["," Arms] .
Jump      = "return" [Expr<f>] | "fail" Expr<f> | "break" | "continue" .
```

## Matching and jumping

```bl
fn classify(byte: u8) -> u8 {
    match byte {
        0 => 0,
        1..=9 => 1,
        n if n == 255 => return 3,
        _ => 2,
    }
}
```

The range pattern includes both endpoints. The third arm binds `n` and tests it with a guard; a bare name is **not** a comparison with a previously defined constant. `_` matches without binding. Other pattern forms include tags such as `.Some(v)`, struct fields, and alternatives separated by `|`. Float literals are not patterns.

In an expression-bodied or jump-bodied arm, a comma separates the arm from its successor. A block-bodied arm may omit that comma. Thus `=> return 3,` is a jump arm, whereas `=> { return 3; }` contains a statement and needs the inner semicolon. A final `match` can provide the value of a function, as it does here.

## Bounded iteration

```ebnf
ForStmt    = "for" Pattern "in" Expr<t> [(".." | "..=") Expr<t>] {LoopClause} Block .
WhileStmt  = "while" Expr<t> {LoopClause} Block .
LoopClause = "invariant" Expr<t> | "decreases" Expr<t> | "bound" Expr<t> .
```

| Loop | Static restriction | Source of termination |
| --- | --- | --- |
| `for` | The pattern must be one identifier. Only `invariant` clauses are allowed | The iterable is frozen; the body cannot mutate its root |
| `while` | Zero or more `invariant` clauses, then optional `decreases`, then optional `bound` | At least one of `decreases` or `bound` must be present |

```bl
fn first_zero(src: [u8]) -> ?usize {
    for i in 0..src.len {
        if src[i] == 0 {
            return .Some(i);
        }
    }
    .None
}
```

The exclusive endpoint is the slice length, so every visited index is valid. An empty slice takes the tail path immediately. `break;` exits the loop; `continue;` proceeds to the next iteration. Both require an enclosing loop and are forbidden inside deferred cleanup.

```bl
fn countdown(start: u32) -> u32 {
    var left = start;
    while left != 0
        invariant left <= start
        decreases left
    {
        left -= 1;
    }
    left
}
```

A `decreases` measure must be nonnegative and strictly decrease on each iteration. Loop fuel is fixed at entry: use the stated bound if present, otherwise `max(0, measure)`. If the guard still holds when fuel reaches zero, the loop traps; it does not silently exit. In `countdown`, the entry value of `left` supplies the fuel, and the guard rules out underflow in the subtraction.

A runtime guard, a bound, and a measure used to derive fuel cannot depend on ghost state, a reducer, or a quantifier. An invariant can mention such terms because it describes the loop rather than driving it. There is no unbounded `loop` form.

## Success, failure, and cleanup

In a function returning `T ! E`, a tail value or `return` supplies the success value `T`; `fail` supplies an enum value of type `E`. `try` extracts a success or propagates the failure. If the caller uses a different error enum, every source tag must exist in the target with the same name and payload type.

```bl
enum ReadErr { End }

fn first(src: [u8]) -> u8 ! ReadErr {
    if src.len == 0 {
        fail .End;
    }
    src[0]
}

fn first_low_bit(src: [u8]) -> u8 ! ReadErr {
    let byte = try first(src);
    byte & 1
}
```

For an empty slice, `first_low_bit` propagates `.End` before it evaluates the mask. Multiple `try` operands run left to right; later operands do not run after an earlier failure. There is no postfix propagation operator or exception handler.

| Construct | Effect when control leaves |
| --- | --- |
| `defer` | Run registered cleanup on an ordinary exit, including propagated failure |
| `errdefer` | Run registered cleanup only on a failure exit |
| `with` | End the lexical binding: release the frozen root of an `inout` projection or the seized capability path |
| `scope cap … join` | Suspend the parent for its named jobs, then make their results available in `join`; consume every linear result there |

Deferred actions run in reverse registration order. The expression form takes `;`; the block form does not. Neither may jump out of its body. Postconditions observe the state **after** cleanup. A trap is not an ordinary exit: in particular, a simulated job trap lets sibling jobs finish but ends the run without entering `join`.
