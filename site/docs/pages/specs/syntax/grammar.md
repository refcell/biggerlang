---
title: Grammar
description: The complete strictly LL(1) EBNF grammar of BiggerLang, its static well-formedness rules W1–W5, bracket rule R-INST and the FIRST/FOLLOW proof.
---

# Grammar

BiggerLang is **strictly LL(1)**. One token of lookahead decides every production, so a parser is a plain recursive-descent function per rule with no backtracking, no symbol lookup and no comptime evaluation (R46). This page is the normative grammar for lexing, parsing and the static rules the parser enforces.

## Keywords and reserved names

There are exactly 50 reserved keywords (R11):

```text
use pub fn struct enum trait impl type const comptime linear view let var if else match
for in while bound break continue return try fail defer errdefer inout take copy from with
cap scope spawn join requires ensures err invariant decreases assert where forall exists
ghost lemma true false
```

- `err` is reserved only so that `ensures err` is LL(1). Inside that clause the failure value is named `error`, and writing `ensures err err == …` is P031.
- **Predeclared identifiers** lex as `Ident` and cannot be shadowed: the primitive type names, `int`, `str`, `void`, `Option`, `Result`, `Some`, `None`, `Ok`, `Err`, `self`, `Self` and `meta`.
- **Contextual identifiers** exist only in specific clauses: `result` only in `ensures`; `error` only in `ensures err`; `old` only in `ensures`, `ensures err` and loop `invariant`.

The `@` token set is closed (R18). Each `@name` is one token, and any name outside the set is L004. Attributes (`@derive`, `@bits`, `@test`, `@fuel`, `@trusted`, `@affine`) appear only on items. Reducers (`@sum`, `@count`) and intrinsics (`@wrap_add`, `@wrap_sub`, `@wrap_mul`, `@wrap_shl`, `@sat_add`, `@sat_sub`, `@sat_mul`, `@bitcast`, `@size_of`, `@align_of`) appear only in expressions. The operand of `@bitcast`, `@size_of` and `@align_of` is a type in expression form: `T`, `Option[T]`, `[T; N]` or `[T]`, not prefix `?T`. (The "closed set" comment in the lexical grammar refers to this list.)

## Termination

Newlines are trivia and there is no automatic semicolon insertion. The **outer production** decides whether `;` is required, never the operand's last token: statements (`let`, `var`, assignments, expression statements, `return`, `fail`, `assert`, `spawn`) and items (`use`, `const`, `type`, `comptime assert`, bodiless signatures, struct `invariant`) always end in `;`, even when the operand ends in `}`. `if`, `match`, `while`, `for`, `with`, `scope…join`, bare blocks and items ending in `}` take no `;`. A block's value is its final expression without `;` (or its final `if`, `match`, block or `scope`); otherwise it is `void`. A non-tail `if`, `match`, block or `scope` must be `void` or diverge (T041), and an expression statement ending in `;` must be `void` (T040).

## Notation

- `<n>` is either `f` (struct literals allowed) or `t` (struct literals forbidden). `X<n>` passes `n` through unchanged, and every `()`, `[]` or `{}` resets it to `<f>`.
- `List<X> = X ["," [List<X>]]`.
- `Expr<f>⁻` is an `Expr<f>` that does not begin with `if` or `match`.

## Lexical grammar

```ebnf
Ident = (Letter | "_") {Letter | Digit | "_"} .   (* minus keywords; lone "_" = wildcard *)
AtName = "@" Letter {Letter | Digit | "_"} .      (* closed set §2.2 *)
IntLit = DecLit | "0x" HexDig {HexDig | "_"} | "0b" BinDig {BinDig | "_"} .
DecLit = Digit {Digit | "_"} .
FloatLit = DecLit "." Digit {Digit | "_"} [Exp] | DecLit Exp .
Exp = ("e" | "E") ["+" | "-"] DecLit .
CharLit = "'" (CharChar | Escape) "'" .
StrLit = '"' {StrChar | Escape} '"' .
ByteStrLit = 'b"' {AsciiChar | ByteEsc} '"' .
Escape = ByteEsc | "\u{" HexDig {HexDig} "}" .
ByteEsc = "\" ("n" | "r" | "t" | "0" | "\" | "'" | '"') | "\x" HexDig HexDig .
Comment = "//" {NotLF} .  DocComment = "///" {NotLF} .
(* Punct, maximal munch: + - * / % & | ^ ~ << >> == != < <= > >= && || ! ==> = += -= *= /=
   %= &= |= ^= <<= >>= . .. ..= , : ; => -> ? ( ) [ ] { } *)
```

- A float needs a digit after its `.`. So `0..n`, `1..=9` and `xs.len` never lex as floats.
- In a numeric literal, `_` may appear only between two digits (L003).
- Literals have no type suffixes.
- `CharChar` is one unescaped Unicode scalar value other than `'`, `\`, CR or LF.
- `StrChar` is one unescaped Unicode scalar value other than `"`, `\`, CR or LF.
- `AsciiChar` is one unescaped printable ASCII character (`0x20`–`0x7E`) other than `"` or `\`.

## Items and declarations

```ebnf
File = {Item} EOF .
Item = {AtName ["(" List<AttrArg> ")"]} ["pub"] Decl .   AttrArg = Ident | IntLit .
Decl = Use | ConstDecl | TypeDecl | StructDecl | "linear" StructDecl | "view" StructDecl
     | EnumDecl | TraitDecl | ImplDecl | CapDecl | FnItem | LemmaItem
     | "comptime" (FnItem | "assert" Expr<f> ";") | "ghost" FnItem .
Use = "use" Path ";" .   Path = Ident {"." Ident} .
ConstDecl = "const" Ident ":" Type "=" Expr<f> ";" .
TypeDecl = "type" Ident [TParams] "=" Type ["where" Expr<f>] ";" .
StructDecl = "struct" Ident [TParams] "{" [List<Field>] {Invariant} "}" .
Field = ["pub"] ["ghost"] Ident ":" Type ["where" Expr<f>] .   Invariant = "invariant" Expr<f> ";" .
EnumDecl = "enum" Ident [TParams] "{" [List<Variant>] "}" .
Variant = ".." Path | Ident ["(" Type ")"] .
TraitDecl = "trait" Ident "{" {TraitItem} "}" .
TraitItem = FnItem | "ghost" FnItem | LemmaItem .            (* bodiless; lemma sigs = laws *)
ImplDecl = "impl" [TParams] NomType ["for" NomType] "{" {ImplItem} "}" .
ImplItem = ["pub"] (FnItem | "ghost" FnItem | LemmaItem) .
CapDecl = "cap" Ident "{" [List<CapField>] {FnItem} "}" .   CapField = Ident ":" Path .
FnItem = FnHead {Clause} (";" | Block) .
FnHead = "fn" Ident [TParams] "(" [List<Param>] ")" [RetType] .
LemmaItem = "lemma" Ident [TParams] "(" [List<Param>] ")" {Clause} (";" | Block) .
TParams = "[" List<TParam> "]" .
TParam = Ident [":" Path {"+" Path}] | "const" Ident ":" Type | "ghost" Ident ":" Type .
Param = [Mode] Ident [":" Type] ["where" Expr<f>] .   Mode = "inout" | "take" | "cap" .
Clause = "requires" Expr<t> | "ensures" ["err"] Expr<t> | "decreases" Expr<t> .
```

## Types

```ebnf
Type = TypeTerm ["!" TypeTerm] .
TypeTerm = "?" TypeTerm | "[" Type [";" Expr<f>] "]" | NomType .
NomType = Path ["[" List<TypeArg> "]"] .
TypeArg = Type | IntLit | CharLit | "true" | "false" | "-" IntLit | "(" Expr<f> ")" | ValueIndexExpr .
RetType = "->" ["inout" | "cap"] ( "(" Ident ":" Type ["where" Expr<f>] ")" ["!" TypeTerm] | Type ["where" Expr<t>] ) ["from" Ident] .
```

- `?T ! E` parses as `(?T) ! E`. Error unions do not nest, and `E` must be an enum.
- A bare-path type argument may name a type or a const; the resolver decides which. Any other const argument needs parentheses: `Buf[T, (2 * N)]`.
- An omitted return type means `void`.
- `from p` must name a parameter. On every return path, a `from p` result must derive its storage exclusively from `p` or a projection of `p`; reject a local or differently rooted result.
- An `-> inout` result can be consumed only by `with inout`, and an `-> cap` result only by `with cap`.

## Expressions (`<n>` threaded through every level; R01, R08)

```ebnf
Expr<n> = Imply<n> .
Imply<n> = Logic<n> ["==>" Imply<n>] .
Logic<n> = Cmp<n> ["&&" Cmp<n> {"&&" Cmp<n>} | "||" Cmp<n> {"||" Cmp<n>}] .
Cmp<n> = Binary<n> [CmpOp Binary<n>] .
Binary<n> = Unary<n> BinTail<n> .
BinTail<n> = "&" Unary<n> {"&" Unary<n>} | "|" Unary<n> {"|" Unary<n>}
           | "^" Unary<n> {"^" Unary<n>} | ShiftOp Unary<n>
           | {MulOp Unary<n>} {AddOp Unary<n> {MulOp Unary<n>}} .
Unary<n> = ("-" | "!" | "~" | "try" | "copy") Unary<n> | Postfix<n> .
Postfix<f> = Primary {Suffix} ["{" [List<FieldInit>] "}"] .     (* StructLit only here *)
Postfix<t> = Primary {Suffix} .
Suffix = "." Ident | "(" [List<Arg>] ")" | "[" List<IndexArg> "]" .
Arg = [Mode] Expr<f> .   FieldInit = Ident [":" Expr<f>] .
IndexArg = ".." [Expr<f>] | Expr<f> [".." [Expr<f>] | "..=" Expr<f>] .
Primary = Literal | Ident | "." Ident | "(" Expr<f> ")" | ArrayLit | IfExpr | MatchExpr
        | Quant | Reduce | AtFn "(" [List<Arg>] ")" .
Literal = IntLit | FloatLit | CharLit | StrLit | ByteStrLit | "true" | "false" .
ArrayLit = "[" [Expr<f> (";" Expr<f> | ["," [List<Expr<f>>]])] "]" .
IfExpr = "if" Expr<t> Block "else" (IfExpr | Block) .          (* else mandatory *)
MatchExpr = "match" Expr<t> "{" Arms "}" .
Arms = [Pattern ["if" Expr<t>] "=>" ArmBody] .
ArmBody = Block [","] Arms | (Expr<f> | Jump) ["," Arms] .
Jump = "return" [Expr<f>] | "fail" Expr<f> | "break" | "continue" .
Quant = ("forall" | "exists") "(" Ident "in" Range ":" Expr<f> ")" .
Reduce = ("@sum" | "@count") "(" Ident "in" Range ":" Expr<f> ")" .
Range = Expr<f> (".." | "..=") Expr<f> .
AtFn = "@wrap_add" | "@wrap_sub" | "@wrap_mul" | "@wrap_shl" | "@sat_add" | "@sat_sub"
     | "@sat_mul" | "@bitcast" | "@size_of" | "@align_of" .
Pattern = PatAtom {"|" PatAtom} .
PatAtom = "_" | LitPat ["..=" LitPat] | "." Ident ["(" Pattern ")"]
        | Path ["(" Pattern ")" | "{" [List<FieldPat>] "}"] .
LitPat = IntLit | "-" IntLit | CharLit | StrLit | ByteStrLit | "true" | "false" .
FieldPat = Ident [":" Pattern] .
CmpOp = "=="|"!="|"<"|"<="|">"|">=" . ShiftOp = "<<"|">>" . MulOp = "*"|"/"|"%" . AddOp = "+"|"-" .
```

- **Why `Primary` takes no `<n>`.** Each operand inside a `Primary` is either delimited, which resets it to `<f>`, or explicitly `<t>`.
- **Precedence, loosest first:**
  1. `==>`;
  2. `&&` or `||` — they cannot be mixed without parentheses (P012);
  3. comparison, which is non-associative (P013);
  4. one of: a bit chain using a single operator, one shift, or arithmetic;
  5. unary;
  6. postfix.
- **Bitwise mixing.** Mixing bitwise and arithmetic operators, or mixing `&`, `|` and `^`, is P014. `x & 0x0F == 1` parses as `(x & 0x0F) == 1`.
- **Unary operand types.** `!` takes `bool`. `~` takes unsigned integers. `-` takes signed integers and floats.
- **Quantifiers are delimited:** `forall(k in 0..n: p)`. The undelimited form `forall k in r: p` is not LL(1), because the body's FOLLOW set would contain `&&`, `||` and `==>`.
- **Patterns.** A single-segment path in a pattern always binds a new name; to compare against a constant, use a guard. Float literals cannot be patterns.

## Statements

```ebnf
Block = "{" Stmts "}" .
Stmts = [NonExprStmt Stmts | Expr<f>⁻ ExprRest] .
ExprRest = ";" Stmts | AssignOp Expr<f> ";" Stmts | ε .             (* ε = tail value *)
NonExprStmt = LetStmt | VarStmt | "ghost" (LetStmt | VarStmt) | IfStmt | MatchExpr | Block
            | WhileStmt | ForStmt | WithStmt | ScopeStmt | KwStmt .
LetStmt = "let" Pattern [":" Type] "=" Expr<f> ["else" Block] ";" .
VarStmt = "var" Ident [":" Type] "=" Expr<f> ";" .
IfStmt = "if" Expr<t> Block ["else" (IfStmt | Block)] .
WhileStmt = "while" Expr<t> {LoopClause} Block .
ForStmt = "for" Pattern "in" Expr<t> [(".." | "..=") Expr<t>] {LoopClause} Block .
LoopClause = "invariant" Expr<t> | "decreases" Expr<t> | "bound" Expr<t> .
WithStmt = "with" List<WithBind> Block .   WithBind = ["inout" | "cap"] Ident "=" Expr<t> .
ScopeStmt = "scope" "cap" Ident "{" Spawn {Spawn} "}" "join" Block .
Spawn = "spawn" Ident "=" Path "(" [List<Arg>] ")" ";" .
KwStmt = "return" [Expr<f>] ";" | "fail" Expr<f> ";" | "break" ";" | "continue" ";"
       | "assert" Expr<f> ";" | ("defer" | "errdefer") (Block | Expr<f> ";") .
AssignOp = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" .
```

- **`let` and `var`.** A refutable `let` needs `else` (R030), and that `else` block must diverge (T042). A `var` must be initialized. Shadowing is R031.
- **`with`** binds left to right. `inout` freezes the root, `cap` seizes the parent, and a plain binding is read-only.
- **`scope`** holds 1–64 spawns of named functions. Spawn names are visible only in `join`, and `join` must consume every linear result. There is no cancellation.
- **Spawn loans (G2-#9).** All of a scope's spawn arguments are checked as one call. An `inout` on any path of root `r` conflicts with every overlapping `in`, `inout` or `from r` loan. Sibling spawns may take disjoint `inout r.f1` and `inout r.f2` only if `r` has no `invariant`.
- **Traps under `--sim` (G2-#11).** If a job traps, its siblings finish and the host reclaims the scope's resources. The run then ends with `simulation_trap(job_ordinal, span)` without entering `join`.
- **`defer` / `errdefer`** run in LIFO order; `errdefer` runs only on failure. Neither may jump out of its body (T043).
- **`assert`** must not mention `old` (R23).
- **`T ! E` functions.** In a function returning `T ! E`, tail and `return` values have type `T`, and `fail e` takes `e: E`.

## Static rules W1–W5 and bracket rule R-INST

The parser applies W1–W5 without symbol lookup, backtracking or comptime evaluation (R46).

- **W1 Shape.**
  - A struct-literal head is a `Path` with at most one bracket suffix.
  - The left side of an assignment is a place.
  - Only a leading `self` may omit its type.
  - A `for` pattern is a single `Ident`.
  - A `cap` argument is a path.
- **W2 Order.**
  - Function clauses come in the order `requires`*, `ensures`*, `ensures err`*, then optional `decreases`. `decreases` is allowed only on `ghost fn` and `lemma`.
  - Loop clauses come in the order `invariant`*, optional `decreases`, optional `bound`. A `for` loop takes only `invariant`.
  - Check each `requires` from earlier `requires` only; check each postcondition from established `requires` and earlier postconditions on the same exit path.
  - **Default failure frame (G2-#2).** Each `inout x` gets an implicit `ensures err x == old(x)`, unless `x` or a projection of `x` appears *outside* `old(…)` in some `ensures err`.
- **W3 Context.**
  - A `;` body is allowed only in `trait` and `cap`.
  - `pub` is not allowed on `use`, on trait items, or on the items of a trait impl.
  - Each attribute must suit the kind of item it is attached to.
- **W4 Position.**
  - `break` and `continue` must be inside a loop and outside any `defer`.
  - `try` and `ensures err` require a `T ! E` return type.
  - Contextual identifiers (`result`, `error`, `old`) may appear only in the clauses listed under [Keywords](#keywords-and-reserved-names).
- **W5 Ranges and nesting.**
  - Open ranges (`a..`, `..b`, `..`) are allowed only as the sole argument of an index bracket.
  - Nesting depth is at most 128 (P090).

**R-INST (R03, R20).** Every bracket suffix parses to a single node, `Bracket(base, args)`. After resolution, each node gets exactly one meaning, or an error.

- **Instantiation.** This applies when `base` is a `Path` naming a generic item and no other suffix comes between them.
  - The argument count must match the item's arity (R040).
  - Each argument is reinterpreted: a path becomes a type or a const; `P[…]` becomes a type; `[E]` becomes a slice type; `[E; N]` becomes an array type; anything else becomes a comptime const.
  - Write `Option[T]` for `?T` and `Result[T, E]` for `T ! E`.
- **Indexing.** This applies in every other case. There must be exactly one argument, and the base must be an array, slice or `str` (T050).

When brackets are absent, generic arguments are inferred first-order. A type parameter that appears only in the return type must be given explicitly: `empty[u32]()`.

## LL(1) proof

Taken over all contexts, W(Expr) = \{`)` `]` `}` `,` `;` `:` `=>` `..` `..=` `else` AssignOp `requires` `ensures` `decreases` `invariant` `bound`\} ∪ \{`{` in `<t>` only\}.

F(Expr) is the set of tokens that can start an expression: the literal tokens, `Ident`, `.`, `(`, `[`, `if`, `match`, `forall`, `exists`, `@sum`, `@count`, every `AtFn` token and the unary operators `-` `!` `~` `try` `copy`.

**Fact K.** W(Expr) contains no binary or logical operator, none of `.`, `(` or `[`, and no `{` in `<f>`.

At every choice point, the alternatives are distinguished by one token:

| Choice point | Why the alternatives are disjoint |
|---|---|
| `Decl` | 14 distinct leading keywords. After `comptime`, the next token is `fn` or `assert`. |
| `List` after `,` | W ⊆ \{`)` `]` `}` `{` `invariant` `fn`\}, and no element starts with any of these. |
| Item tail | Clause keywords vs `;` vs `{`. Also `err` ∉ F(Expr). |
| Types | `!` ∉ W(Type). `[` ∉ W(NomType). \{`?` `[` Ident\} is disjoint from the tokens that start a const. After `impl`, `[` vs Ident. |
| Modes | Mode keywords ∉ F(Expr) ∪ F(Type). |
| `Stmts` | F(NonExprStmt) ∩ F(Expr⁻) = ∅. `;` and AssignOp ∉ W(ExprRest) = \{`}`\}. |
| `else` | `else` ∉ W(IfStmt). `IfExpr` has no optional `else`, so `let x = if c {a} else {b} else {…};` has exactly one parse. |
| Operator ladder | Continuation tokens ∉ W, by Fact K. The ε arm of `BinTail` sees CmpOp ∪ W(Cmp), which contains no operator, so a foreign operator is P012–P014. |
| `Postfix`, `Primary` | `.`, `(`, `[` and `{`⟨f⟩ ∉ W(Postfix). The leading tokens of `Primary` are distinct. |
| `ArrayLit`, `IndexArg` | `;` vs `,` vs `]`. `..` vs F(Expr). After `..`, F(Expr) vs \{`,` `]`\}. |
| `Arms` | F(Pattern) vs `}`. `{` vs F(Expr) vs Jump. After a block-bodied `ArmBody`, the next token may be `,`, `}`, or the start of the next `Pattern`; expression and jump bodies require `,` before another arm. |
| `Pattern` | W(Pattern) = \{`=>` `if` `=` `:` `in` `)` `,` `}`\}, which excludes `(`, `{`, `|` and `..=`. |

There is no FIRST/FIRST or FIRST/FOLLOW conflict, so a one-token recursive-descent parser handles the whole grammar without backtracking.

## Worked examples

A complete program using items, clauses, `let … else`, `match` and a tail expression:

```bl
pub enum ParseErr { Empty, TooLong }

fn first_digit(xs: [u8]) -> u8 ! ParseErr
    requires xs.len <= 64
{
    if xs.len == 0 { fail .Empty; }
    let .Some(d) = digit(xs[0]) else { return 0; };
    d
}

fn digit(c: u8) -> ?u8 {
    match c {
        48..=57 => .Some(c - 48),
        _ => .None,
    }
}
```

A fragment, and an invalid expression:

```bl fragment
let ok = x & 0x0F == 1;
```

```bl invalid
let bad = a && b || c;
```

The invalid form is P012: `&&` and `||` cannot be mixed without parentheses. Likewise `a < b < c` is P013, and `a & b | c` is P014.
