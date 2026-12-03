---
title: Syntax Overview
description: The shape of BiggerLang's strictly LL(1) grammar — items, termination, struct-literal contexts, operator precedence and the static rules W1–W5.
---

# Syntax Overview

BiggerLang has one concrete grammar, and it is **strictly LL(1)**: one token of lookahead selects the production at every choice point. The parser never backtracks, never looks up a symbol and never evaluates comptime code. It applies five static rules, W1–W5, in the same pass. Every file therefore has a unique parse, and parse errors stay local.

Three mechanisms provide that determinism without removing features:

1. **Mandatory semicolons.** Newlines are trivia, and there is no automatic semicolon insertion.
2. **A struct-literal parameter.** Every expression production carries `<f>` or `<t>`, and struct literals exist only in `<f>`. So `if x {` always opens a block.
3. **Grammar-enforced operator families.** Bitwise, shift and arithmetic operators never mix without parentheses, and neither do `&&` and `||`.

## Items

```ebnf
File = {Item} EOF .
Item = {AtName ["(" List<AttrArg> ")"]} ["pub"] Decl .
Decl = Use | ConstDecl | TypeDecl | StructDecl | "linear" StructDecl | "view" StructDecl
     | EnumDecl | TraitDecl | ImplDecl | CapDecl | FnItem | LemmaItem
     | "comptime" (FnItem | "assert" Expr<f> ";") | "ghost" FnItem .
```

| Item | Leading token | Ends with |
|---|---|---|
| Import | `use` | `;` |
| Constant, alias, refinement | `const`, `type` | `;` |
| Struct, enum, trait, impl, capability | `struct`, `linear`, `view`, `enum`, `trait`, `impl`, `cap` | `}` |
| Function, ghost function, lemma | `fn`, `ghost`, `lemma` | A block, or `;` inside `trait` and `cap` |
| Comptime function or assertion | `comptime` | A block, or `;` |

```bl
use std.time;

/// Largest accepted payload, in bytes.
pub const PAYLOAD_MAX: usize = 4096;

comptime assert PAYLOAD_MAX <= 65_536;

pub type Port = u16 where self != 0;

pub enum Op { Add(u32), Neg, Halt }

pub cap App { clock: std.time.Clock }

fn apply(op: Op, acc: i64) -> i64
    requires acc > -1_000_000 && acc < 1_000_000
{
    match op {
        .Add(n) => acc + i64(n),
        .Neg => -acc,
        .Halt => acc,
    }
}
```

Contract clauses follow the signature and precede the body in a fixed order: `requires`, `ensures`, `ensures err`, then `decreases`. Each starts with a keyword, so a clause is never confused with the body's `{`.

## Termination

Whether a construct takes `;` is decided by the **outer production**, never by the last token of its operand.

| Always end in `;` | Never take `;` |
|---|---|
| `let`, `var`, `ghost let`, `ghost var` | `if`, `match`, `while`, `for` |
| Assignments, compound assignments, expression statements | `with`, `scope … join`, bare blocks |
| `return`, `fail`, `break`, `continue`, `assert`, `spawn` | `defer { … }`, `errdefer { … }` |
| `defer e;`, `errdefer e;` | Items that end in `}` |

A statement that ends in `}` still needs `;` when its production requires one:

```bl fragment
let .Some(v) = lookup(key) else { return 0; };
var p = Point { x: 1, y: 2 };
if p.x > 0 {
    p.y += 1;
}
return Point { x: v, y: p.y };
```

A block's value is its final expression written without `;`, or its final `if`, `match`, block or `scope`; otherwise the block is `void`. An expression statement ending in `;` must be `void` (T040), which is why a discarded `T ! E` is a compile error.

```bl
fn count_down(n: u32) -> u32
    ensures result == n
{
    var i = n;
    var steps: u32 = 0;
    while i > 0
        invariant steps + i == n
        decreases i
    {
        i -= 1;
        steps += 1;
    }
    steps
}
```

## Struct literals and `<t>` positions

A struct literal `Path { … }` is allowed only in `<f>` positions. Conditions, scrutinees, iterables, contract and loop clauses, and `with` right-hand sides are parsed in `<t>`, where `{` always opens a block. Any delimiter — `(`, `[` or `{` — resets the context to `<f>`, so parenthesize a literal in a condition:

```bl
fn is_origin(p: Point) -> bool {
    if p == (Point { x: 0, y: 0 }) { true } else { false }
}
```

## Operator precedence

From loosest to tightest:

| Level | Operators | Rule |
|---|---|---|
| 1 | `==>` | Right-associative implication. |
| 2 | `&&` or `\|\|` | Left-associative. Mixing them without parentheses is P012. |
| 3 | `==` `!=` `<` `<=` `>` `>=` | Non-associative; `a < b < c` is P013. |
| 4 | one bit chain (`&`, `\|` or `^`), one shift (`<<`, `>>`), or arithmetic (`* / %` over `+ -`) | Families never mix without parentheses, and shifts never chain (P014). |
| 5 | `-` `!` `~` `try` `copy` | Prefix unary. |
| 6 | `.f`, `(args)`, `[index]`, struct literal | Postfix. |

A bit chain may be a comparison operand, so masks need no parentheses there:

```bl fragment
let low = x & 0x0F == 1;
let mixed = (a + b) & mask;
let ok = n > 0 && n <= 9 && n != 5;
```

```bl invalid
let bad = a + b & mask;
let worse = p && q || r;
let chained = a << 1 << 2;
```

`!` takes `bool`, `~` takes unsigned integers, and unary `-` takes signed integers and floats. `take`, `inout` and `cap` are **modes**, not operators; they appear only on parameters, arguments, return types and `with` bindings.

```bl fragment
r.push(take 10).expect("ring has room");
swap(inout a, inout b);
```

## Quantifiers, ranges and brackets

Quantifiers and reducers are always delimited, so a body never absorbs a following operator:

```bl fragment
assert forall(k in 0..n: xs[k] <= 9);
assert exists(k in 0..=last: xs[k] == 0) || n == 0;
```

`a..b` is half-open and `a..=b` is closed. The open forms `a..`, `..b` and `..` are allowed only as the sole argument of an index bracket (W5).

Every bracket suffix parses to one node. After name resolution, rule **R-INST** gives it one meaning: a bracket directly on a path naming a generic item is an instantiation, and any other bracket is an index. A type parameter that appears only in the return type must be given explicitly.

```bl fragment
let tail = buf[4..];
let v = empty[u32]();
var r = RingBuf[u32, 4].new(0);
```

## Static rules W1–W5

| Rule | Requires |
|---|---|
| W1 Shape | A struct-literal head is a path with at most one bracket suffix. An assignment target is a place. Only a leading `self` omits its type. A `for` pattern is one identifier. A `cap` argument is a path. |
| W2 Order | Function clauses: `requires`, `ensures`, `ensures err`, `decreases` (the last only on `ghost fn` and `lemma`). Loop clauses: `invariant`, `decreases`, `bound`; `for` takes only `invariant`. |
| W3 Context | A `;` body only in `trait` and `cap`. No `pub` on `use`, trait items or trait-impl items. Attributes must suit their item. |
| W4 Position | `break`/`continue` inside a loop and outside `defer`. `try` and `ensures err` only under a `T ! E` return type. `result`, `error`, `old` only in their clauses. |
| W5 Ranges, nesting | Open ranges only as a sole index argument. Nesting depth at most 128 (P090). |

`if let`, postfix `?`, `catch`, `loop`, tuples and `/* */` comments do not exist. Use `match` or `let … else`, `try`, bounded loops, named structs and `//`.
