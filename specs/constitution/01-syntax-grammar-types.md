# BiggerLang v0.1 Constitution — Part 1: Syntax, Grammar & Type System

*Mode: draft plan (normative spec), assumed. `Rnn` refers to a ledger row in `specs/CONSTITUTION.md`. `G1-#n` and `G2-#n` refer to blockers in Audit 09 and Audit 10. All checks below were done by hand, because no toolchain exists yet.*

## §1. Language Identity, CLI, Formatting & Hard Bans

**Identity.**
- **BiggerLang**. Source files are `.bl`, encoded as UTF-8. Identifiers and operators are ASCII.
- One directory is one package, and the import graph must be a DAG.
- Other files: `bl.toml`, `<pkg>.blmeta`, `*.simtrace`.

**CLI.** `bl check | build [--release [--verified]] | verify | test [--sim --seed N | --sim --seeds K | --sim --check | --replay F | --conformance] | fmt [--check] | audit | doc --llm | fix`.

**Conformance gate (R45, G1-#1).**
- The three showcases, unmodified, must lex, parse, type-check and verify.
- Each single-fault mutant must fail *its designated check*. Failing an unrelated earlier check does not count as passing.

**Termination (R05, G1-#2).**
1. Newlines are trivia. There is no automatic semicolon insertion (ASI).
2. Whether `;` is required is decided by the **outer production**, never by the operand's last token. These always end in `;`, even when the operand ends in `}`:
   - statements: `let`, `var`, `ghost let`, `ghost var`, assignments, expression statements, `return`, `fail`, `break`, `continue`, `assert`, `spawn`, and `defer`/`errdefer` in expression form;
   - items: `use`, `const`, `type`, `comptime assert`, bodiless signatures, struct `invariant`.

   Examples: `let .Some(v) = x else { return 0; };` and `return S { x: 1 };`.
3. These take **no** `;`: `if`, `match`, `while`, `for`, `with`, `scope…join`, bare blocks, and items that end in `}`.
4. A block's value is its final expression with no `;`, or its final `if`, `match`, block or `scope`. Otherwise the block's value is `void`.
5. A non-tail `if`, `match`, block or `scope` must have type `void` or diverge (T041). An expression statement ending in `;` must have type `void` (T040). This is what makes `T ! E` must-use.

**Modes (R16, G1-#3).** None of these is an operator.
- `take` appears only in `Param` and `Arg`.
- `inout` appears only in `Param`, `Arg`, `RetType` and `WithBind`.
- `cap` appears in those four positions plus `CapDecl` and `ScopeStmt`.

**`bl fmt`** produces exactly one layout:
- 4-space indent, 100 columns, K&R braces.
- One statement per line.
- Keep short single-expression conditionals (`if c { a } else { b }`) inline when the line fits within 100 columns.
- A trailing comma if and only if the construct spans multiple lines.
- Parentheses are kept as written.
- A final `return e;` is rewritten to `e`.
- Loop clauses are ordered `invariant`*, `decreases`, `bound`.
- Function bodies are at most 70 lines (F070).

**Hard bans.**
- Macros, `<>` generics, `::`, `/* */` comments.
- Lifetimes, references, pointers, `null`, exceptions.
- Implicit conversions, except §4.2 literals and §4.4 refinement reads.
- Overloading, default arguments, named arguments, variadics.
- Classes, `dyn`, closures, function values.
- Executable recursion, `loop`, unbounded `while`.
- Globals and ambient effects.
- `async`, threads, atomics, locks, blocking channels, `select`, cancellation.
- Garbage collection, `Drop`.
- `isize`, `u128`, `i128`.
- `unsafe`, FFI, `@repr(C)`, packed layouts, transmute.
- Associated types, specialization, and blanket, conditional, orphan or overlapping impls.
- Tuples, unions, shadowing.
- `assume`, triggers, unbounded quantifiers.
- Import cycles, glob imports, re-exports.
- `and`, `or`, `not`, `:=`, postfix `?`, `catch`, `if let`.
- `+% -% *%` (L010).
- Fast-math, FMA, libm.

## §2. Complete Reserved Keywords & Closed `@` Token Set

### 2.1 Exactly 50 keywords (R11), each used by the listed §3 productions

| # | Kw | Used by | # | Kw | Used by | # | Kw | Used by |
|---|---|---|---|---|---|---|---|---|
| 1 | use | Use | 18 | for | ForStmt ImplDecl | 35 | scope | ScopeStmt |
| 2 | pub | Item ImplItem Field | 19 | in | ForStmt Quant Reduce | 36 | spawn | Spawn |
| 3 | fn | FnHead | 20 | while | WhileStmt | 37 | join | ScopeStmt |
| 4 | struct | StructDecl | 21 | bound | LoopClause | 38 | requires | Clause |
| 5 | enum | EnumDecl | 22 | break | KwStmt Jump | 39 | ensures | Clause |
| 6 | trait | TraitDecl | 23 | continue | KwStmt Jump | 40 | err | Clause |
| 7 | impl | ImplDecl | 24 | return | KwStmt Jump | 41 | invariant | Invariant LoopClause |
| 8 | type | TypeDecl | 25 | try | Unary | 42 | decreases | Clause LoopClause |
| 9 | const | ConstDecl TParam | 26 | fail | KwStmt Jump | 43 | assert | Decl KwStmt |
| 10 | comptime | Decl | 27 | defer | KwStmt | 44 | where | TypeDecl Field Param RetType |
| 11 | linear | Decl | 28 | errdefer | KwStmt | 45 | forall | Quant |
| 12 | view | Decl | 29 | inout | Mode RetType WithBind | 46 | exists | Quant |
| 13 | let | LetStmt | 30 | take | Mode | 47 | ghost | Decl TraitItem ImplItem Field TParam NonExprStmt |
| 14 | var | VarStmt | 31 | copy | Unary | 48 | lemma | LemmaItem |
| 15 | if | IfExpr IfStmt Arms | 32 | from | RetType | 49 | true | Literal LitPat TypeArg |
| 16 | else | IfExpr IfStmt LetStmt | 33 | with | WithStmt | 50 | false | Literal LitPat TypeArg |
| 17 | match | MatchExpr | 34 | cap | CapDecl Mode RetType WithBind ScopeStmt | | | |

- `Mode` occurs only in `Param` and `Arg`.
- Trait laws are written as `lemma` signatures, so `law` is **not** a keyword.
- `err` is reserved only because `ensures err` must be LL(1). Inside that clause the failure value is named `error`. Writing `ensures err err == …` is P031, which comes with a fix hint.
- **Predeclared identifiers** lex as `Ident` and cannot be shadowed:
  - the primitive type names, `int`, `str`, `void`;
  - `Option` and `Result`, the expression spellings of `?T` and `T ! E`;
  - `Some`, `None`, `Ok`, `Err`;
  - `self`, `Self`, `meta`.
- **Contextual identifiers** exist only inside specific clauses:
  - `result` only in `ensures`;
  - `error` only in `ensures err`;
  - `old` only in `ensures`, `ensures err` and loop `invariant`.

### 2.2 Closed `@` set (R18)

Each `@name` is one token. Any name outside this set is L004. Attributes may appear only on items, and intrinsics only in expressions.

| Token | Rule |
|---|---|
| `@derive(Eq, Ord, Hash, Debug)` | Not allowed on types with float fields. |
| `@bits` | Whole-function bit-vector reasoning, widths ≤ 64. |
| `@test` | All parameters must be `cap`. |
| `@fuel(k)` | For a recursive `ghost fn`. |
| `@trusted`, `@affine` | std only (K001). |
| `@sum(i in lo..hi: e)`, `@count(i in lo..hi: p)` | Spec-only, type `int`. May project fields, e.g. `l.accounts[i].balance`. Comes with certified axioms for splitting, point updates (`a[k] = v`, `a[k].f = v`) and disjoint-field framing (G2-#3). |
| `@wrap_add`, `@wrap_sub`, `@wrap_mul`, `@wrap_shl` | Arithmetic mod 2^W. `@wrap_shl` still requires `k < W`. |
| `@sat_add`, `@sat_sub`, `@sat_mul` | Saturating arithmetic. |
| `@bitcast(T, x)` | Same-size scalars only. |
| `@size_of(T)`, `@align_of(T)` | Comptime `usize`. |

The type operand of `@bitcast`, `@size_of` and `@align_of` uses expression-form type syntax (§3.4): `T`, `Option[T]`, `[T; N]` or `[T]`, not prefix `?T`.

**There is one canonical wrapping spelling: `@wrap_*`.** Every form of `+%` is L010. This resolves Audit 10 §4.

## §3. Complete Strictly LL(1) Concrete EBNF Grammar

**Notation.**
- `<n>` is either `f` (struct literals allowed) or `t` (struct literals forbidden). `X<n>` passes `n` through unchanged, and every `()`, `[]` or `{}` resets it to `<f>`.
- `List<X> = X ["," [List<X>]]`.
- `Expr<f>⁻` is an `Expr<f>` that does not begin with `if` or `match`.

### 3.1 Lexical grammar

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

### 3.2 Top-level items and declarations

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

### 3.3 Types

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

### 3.4 Expressions (`<n>` threaded through every level; R01, R08)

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

### 3.5 Statements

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

### 3.6 Static rules W1–W5 and bracket rule R-INST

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
  - Contextual identifiers may appear only where §2.1 allows.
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

### 3.7 LL(1) proof sketch

Taken over all contexts, W(Expr) = {`)` `]` `}` `,` `;` `:` `=>` `..` `..=` `else` AssignOp `requires` `ensures` `decreases` `invariant` `bound`} ∪ {`{` in `<t>` only}.

**Fact K.** W(Expr) contains no binary or logical operator, none of `.`, `(` or `[`, and no `{` in `<f>`.

At every choice point, the alternatives are distinguished by one token:

| Choice point | Why the alternatives are disjoint |
|---|---|
| `Decl` | 14 distinct leading keywords. After `comptime`, the next token is `fn` or `assert`. |
| `List` after `,` | W ⊆ {`)` `]` `}` `{` `invariant` `fn`}, and no element starts with any of these. |
| Item tail | Clause keywords vs `;` vs `{`. Also `err` ∉ F(Expr). |
| Types | `!` ∉ W(Type). `[` ∉ W(NomType). {`?` `[` Ident} is disjoint from the tokens that start a const. After `impl`, `[` vs Ident. |
| Modes | Mode keywords ∉ F(Expr) ∪ F(Type). |
| `Stmts` | F(NonExprStmt) ∩ F(Expr⁻) = ∅. `;` and AssignOp ∉ W(ExprRest) = {`}`}. |
| `else` | `else` ∉ W(IfStmt). `IfExpr` has no optional `else`, so `let x = if c {a} else {b} else {…};` has exactly one parse. |
| Operator ladder | Continuation tokens ∉ W, by Fact K. The ε arm of `BinTail` sees CmpOp ∪ W(Cmp), which contains no operator, so a foreign operator is P012–P014. |
| `Postfix`, `Primary` | `.`, `(`, `[` and `{`⟨f⟩ ∉ W(Postfix). The leading tokens of `Primary` are distinct. |
| `ArrayLit`, `IndexArg` | `;` vs `,` vs `]`. `..` vs F(Expr). After `..`, F(Expr) vs {`,` `]`}. |
| `Arms` | F(Pattern) vs `}`. `{` vs F(Expr) vs Jump. After a block-bodied `ArmBody`, the next token may be `,`, `}`, or the start of the next `Pattern`; expression and jump bodies require `,` before another arm. |
| `Pattern` | W(Pattern) = {`=>` `if` `=` `:` `in` `)` `,` `}`}, which excludes `(`, `{`, `|` and `..=`. |

There is no FIRST/FIRST or FIRST/FOLLOW conflict, so a one-token recursive-descent parser handles the whole grammar without backtracking.

## §4. Type System, Arithmetic, Canonical Floats, Nominal Refinements, Traits & Comptime

### 4.1 Types

- **Scalars.** `bool`, `u8`–`u64`, `i8`–`i64`, `f32`, `f64`, `void`.
  - `usize` is a distinct 64-bit type that converts losslessly to and from `u64`.
  - `str` is a validated UTF-8 view with `.len: usize`.
  - Character literals are untyped integers.
  - `b"…"` has type `[u8; N]`.
- **`linear struct`** values are never implicitly copied or dropped. Each must be consumed exactly once on every path.
- **`view struct`** is second-class. It can be returned only with `from`.
- **`enum`** variants carry at most one payload. `..E` spreads in the variants of `E`. A tag's identity is its name plus its payload (R75); duplicate variant names are R032.
- **Caps** are sealed and passed only in `cap` mode.
  - Exclusivity is per path (G2-#13): `b.f1` and `b.f2` are disjoint, while `b` conflicts with `b.f`.
  - The host checks that leaf grants are pairwise disjoint.
- **Indexing.** Indices and lengths are `usize` (G2-#4).
  - An out-of-bounds index is a VC and traps.
  - Element invariants are assumed on reads through `in`/`inout`, and asserted on writes to `a[i]` and `a[i].f`.
- **`?T`** has variants `.Some` and `.None`.
- **`T ! E`** has variants `.Ok` and `.Err` and is must-use. `try` widens only when every tag of `E` also exists in the target with the same identity.
- **Ghost types** are `int`, `bool`, arrays and nominal data. There is no `Seq`, `Map` or `Bag` (R40).
- **Stack (G2-#10).**
  - A by-value object is at most 64 KiB (T070).
  - Values are constructed in the result slot, with single-binding NRVO. Larger values go through `alloc.make`.
  - At runtime, `old(e)` snapshots only scalar or projected values, and never on the execution stack.
- **`Spsc[T, const N]`** requires a non-linear `T` (K012, G2-#12).

### 4.2 Checked integer arithmetic and shifts (R25, R26)

| Op | Semantics | VC / trap |
|---|---|---|
| `+ - *` | exact | the result must fit |
| `/ %` | unsigned: floor. Signed: truncate; `%` takes the dividend's sign | `b != 0`; not `MIN / -1` |
| `<<` | checked | `k < W`; no set bit lost; sign kept |
| `>>` | logical if unsigned, arithmetic if signed | `k < W` |
| unary `-` | signed integers and floats | `a != MIN` |

- **Operand types.** Both operands must have the same type. A shift count may be any unsigned type.
- **Literals** take their type from context. A literal out of range is T011.
- **Conversions.**
  - `T(x)` must be lossless.
  - `T.exact(x)` is checked.
  - `T.wrap(x)` wraps.
  - `T.check(x)` returns `?T`.
- **Specs** compute over `int`, using widened exact arithmetic (R23).
- **Verifier encoding (G2-#7).** Arithmetic is encoded in LIA, except inside `@bits`.
  - Shift and mask rewriting applies only to unsigned operands.
  - `(a << k) | b` becomes `a*2^k + b` only after `0 <= b < 2^k` and `a*2^k < 2^W` are proved.
  - Signed `>>` is encoded as floor division.

### 4.3 Canonical float mode (R82, G2-#14)

- **Pinned mode.** IEEE-754 with round-to-nearest-even and `FTZ=0, DAZ=0`. The mode is set at startup and again at every host boundary.
- **Strict evaluation.** No FMA, no reassociation, no extended precision.
- **NaNs** are canonicalized.
- **Float to int.** `T(f)` traps if `f` is NaN or if the truncated value is outside `[T.MIN, T.MAX]`. Both cases are VCs.
- **Int to float.** `f64(x)` is allowed only when the conversion is always exact. Otherwise use `f64.round(x)`.
- **`min` / `max`** order `-0.0 < +0.0` and propagate NaN.
- **Where floats are banned:**
  - in specs: `requires`, `ensures`, `invariant`, `decreases`, `bound`, `where`, `assert`, laws and ghost code;
  - in `@derive(Eq, Ord, Hash)`;
  - in map keys;
  - in libm calls.

### 4.4 Aliases vs nominal refinements; modes; spec calls (R19, R29, R47, G1-#5, G1-#6)

- **Aliases.** `type A = T;` is transparent.
- **Refinements.** `type R = T where P;` is nominal.
  - `R(x)` checks `P` (a VC that traps at runtime). `R.check(x)` returns `?R`.
  - An `R` may be read as a `T` in operands and `in` arguments.
  - Every write re-checks `P`, and inferred facts do not survive mutation.
- **Definedness (G1-#6).** `P` must be pure, executable, deterministic and float-free, and it must be **defined on every base value**.
  - Every partial operation must be guarded in a way that solver-free checks can confirm, e.g. `self != 0 && 100 / self > 1`.
  - Otherwise it is rejected (T060). For example, `where 1 / self > 0` is rejected.
- **Mode invariance (G1-#6).** An `inout` argument must have exactly the parameter's type.
  - An `inout` sub-place of an aggregate that has an invariant is allowed only in the defining module, and it is followed by a restoration VC.
  - A `pub` function returning `-> inout … from self` is banned on types that have an `invariant` (G2-#8).
  - A private projection asserts the parent's invariant at the `}` that closes the `with`. The parent stays frozen until then.
- **Const parameters (G2-#5).** For `const N: R`, `P[N/self]` is assumed throughout the item and checked at instantiation (C010). Example: `type Cap = u32 where self > 0 && self <= 1_048_576;`.
- **Spec calls (G1-#5).** A spec call must first establish its argument ranges and the callee's `requires`.
  - If it cannot, the call obligation stays unproved and the call supplies **no** postcondition.
  - Once that is established, the certified contract may be used without unfolding.
  - Unfolding additionally requires the body's safety obligations.
- **Dependent Types (R83).** BiggerLang extends nominal refinements to decidable dependent types with zero new keywords, strictly LL(1) parsing, and zero runtime overhead:
  - **Value-indexed type families (`ghost` parameters).** `TParam` admits `ghost id: Type`, binding a QTT-0 (compile/proof-time only, zero-byte) value index on `type`, `struct`, `view struct`, `enum`, `impl`, `fn`, and `lemma` items (e.g., `type Fin[ghost n: usize] = usize where self < n;`, `view struct SliceOf[T, ghost n: usize] { data: [T], invariant self.data.len == n; }`). Index arguments may be pure expressions (`Fin[xs.len]`, `Fin[n + 1]`).
  - **Π-types (dependent function signatures).** Function parameters form a left-to-right telescope: a parameter's type or `where` clause may reference any preceding parameter or type/const/ghost parameter (`fn clamp(x: usize, lo: usize, hi: usize where lo <= hi)`). Return types may bind the return value and refine it (`-> (r: usize where lo <= r && r <= hi)` or `-> (r: T where P) ! E`) or attach `where P` directly.
  - **Σ-types (dependent struct fields).** Struct fields form a left-to-right telescope: a field's type or `where` clause may reference earlier fields (`struct Range { lo: usize, hi: usize where lo <= hi }`, `struct BoundedIdx { len: usize, idx: Fin[len] }`).
  - **Tier-0 static rules (solver-free).** Forward or out-of-scope references in a Π/Σ telescope are rejected (`T061`). Reading an erased `ghost` index parameter in executable code is rejected (`T063`). Floats are banned in `ghost` index parameters, arguments, and dependent `where` predicates (`T090`). Dependent `where` predicates obey the same solver-free definedness rule as nominal refinements (`T060`). Ghost index parameters contribute zero bytes to struct layout and ABI.
  - **Tier-1 verification (`V013`).** Dependent predicates and indexed refinements are assumed for incoming parameters/fields and discharged by SMT at call sites, `let` annotations, struct literals, and return paths (`V013`).

### 4.5 Loops and termination (R33, R65, G2-#6)

- **`for`** is bounded by its frozen iterable. The body may not mutate the iterable's root.
- **`while`** needs `decreases m`, `bound n`, or both.
  - **Fuel** is fixed at loop entry: `n` if a bound is given, otherwise `max(0, m)`.
  - If the guard holds while fuel is 0, the loop traps. That trap is a VC.
  - Without `bound`, `m` must be **executable and non-ghost** (T062).
  - The VCs are `m >= 0` and a strict decrease of `m` on each iteration.
- **Recursion.** See §4.6 for the executable call graph and the termination rule for recursive proof code.

### 4.6 Traits, coherence, witness-free ban (R34, R35, R74, G1-#4)

- **Trait contents.** A trait holds only `fn`, `ghost fn` and law (`lemma`) signatures. There are no generic traits, no associated types and no default bodies.
- **Coherence.** There is at most one impl per (trait, type) pair, and it lives in the package of the trait or of the type. Blanket, conditional, overlapping and orphan impls are banned, and so is specialization.
- **Laws.**
  - Impls inherit contracts verbatim and discharge every law.
  - Law proofs must be **non-circular**.
  - `Eq` must be an equivalence relation, and `Ord` a total order consistent with `Eq`.
  - Law sets are checked for vacuity.
- **Witness-free ban (G1-#4).**
  - The direct **executable** call graph (including generated helpers) must be acyclic; every recursive `ghost fn` or `lemma` cycle requires a proved well-founded `decreases` measure, while `@fuel(k)` bounds SMT unfolding depth only.
  - `may_call_witness(f)` holds if `f` calls through a generic bound, or if `f` has a direct edge to some `g` for which it holds. It is computed as a transitive closure.
  - A trait-impl method with `may_call_witness` is rejected (K020).
  - Witness targets are included in resource summaries.
  - **Result:** the cycle `dispatcher → witness → impl → helper → dispatcher` cannot form.

### 4.7 Typed hermetic `comptime`, `meta.*`, instantiation budgets (R51, R76, G1-#7)

- **What runs at comptime.** `comptime fn`, `const` initializers, `comptime assert`, const arguments, `@size_of` and `@align_of`. All of these are typed.
- **Hermetic.** Comptime code has no caps, I/O, time, randomness or runtime values. It cannot return types or create declarations.
- **Quotas.** `comptime_steps` (default 10^7) and `comptime_mem` (default 64 MiB). Exceeding either is a deterministic C001.
- **Memo key.** The typed body, the bodies of transitive dependencies, the argument values, the target layout and the compiler version.
- **`meta.*`** sees only what is visible at the call site.
- **Instantiation budget (G1-#7).**
  - Each distinct instantiation key counts against `instantiations_max` and `instantiation_bytes_max`, because `2*N` / `2*N+1` fan-out grows as 2^d.
  - Exceeding either budget is C020, raised before publication.
  - The 4 KiB `generic_local_max` covers the whole aligned frame extension.
  - The compiler never falls back to cloning or heap allocation.
