---
title: Variables and bindings
description: Declare initialized locals, destructure values, handle refutable patterns, and distinguish mutation from ownership transfer.
---

# Variables and bindings

Use `let` to name a value and `var` when a local must change. Both require an initializer. Only `let` accepts a pattern: `var` introduces exactly one identifier. A type annotation follows the name or pattern and precedes `=`.

```ebnf
LetStmt   = "let" Pattern [":" Type] "=" Expr<f> ["else" Block] ";" .
VarStmt   = "var" Ident [":" Type] "=" Expr<f> ";" .
ConstDecl = "const" Ident ":" Type "=" Expr<f> ";" .
```

| Form | What it introduces | When to use it |
| --- | --- | --- |
| `let` | Immutable local bindings | Name an intermediate result or unpack a value |
| `var` | One mutable local | Update a counter, field, or array element |
| `ghost let`, `ghost var` | Proof-only locals | Record a fact or maintain proof state without changing execution |
| `const` | An item with an explicit type and a comptime initializer | Give a value a name usable across items |

```bl fragment
let baseline: u32 = 12;
var remaining = baseline;
remaining -= 1;
```

The annotation gives `12` the type `u32`; `remaining` gets its type from `baseline`. Assignment does not introduce another binding. Shadowing an existing name, even in an inner block, is an error (R031). Use a distinct name for a transformed value.

## Binding by shape

A bare name in a pattern binds. A struct pattern can bind a field under its own name or under a different local name. For a `Cell` with a field named `byte`, this binds `value`, not `byte`:

```bl fragment
let Cell { byte: value } = cell;
```

`let Cell { byte } = cell;` is the shorthand when the local should be called `byte`. `_` matches without binding a name. It does not waive ownership rules: a linear resource still has to be consumed exactly once on each ordinary exit. Destructuring a linear struct to consume it is restricted to its defining module.

A **refutable** pattern needs an `else` block (R030). That block must leave the current path (T042); it cannot supply an alternative initializer and fall through. On the continuing path, every binding introduced by the match is available.

```bl
fn or_zero(sample: ?u8) -> u8 {
    let .Some(value) = sample else {
        return 0;
    };
    value
}
```

Two terminators matter here. The `;` after `0` ends `return`; the `;` after `}` ends `let`. The function's tail value has neither. Use `match` instead when both alternatives should produce a value and continue.

## Writing a place

An assignment needs a **place** on its left: for example, a mutable local, a writable field, or a writable array element. A call result or arithmetic expression is not an assignment target. A compound assignment ends in `;` just like `=` and retains the checks of its underlying operator.

| Write | Condition beyond a mutable destination |
| --- | --- |
| `a[i] = v;` | `i` is a `usize` within bounds; the stored value must satisfy its element invariant |
| `a[i].f = v;` | Writing a field must also establish the element invariant |
| `n += step;` | The addition must fit the destination's integer type |
| Write to a refined type | The new value must satisfy the refinement predicate; facts about the previous value do not justify the write |

`var` is not an ownership mode. At a call, an unmarked parameter is read-only, `inout` grants exclusive access, and `take` transfers ownership. An `inout` argument must match the parameter type exactly. Mutability alone does not make overlapping arguments legal. `copy e` explicitly duplicates a non-linear value; a linear value cannot be copied.

## Proof-only bindings

```bl fragment
ghost let initial: int = 0;
ghost var seen: int = initial;
```

Ghost state is erased. A ghost local can record a count used in an invariant, but it cannot determine an executable index, argument, return value, or failure value. Ghost code cannot write an executable place. If a loop needs a runtime iteration limit, keep that limit in executable state rather than in a ghost counter.
