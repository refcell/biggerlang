# Proposal A: BiggerLang Architecture (Verification-First)

**Bottom line:** BiggerLang has no reference values. That one decision is what makes verification cheap. Mutation happens only through call-scoped `inout` places. Nondeterminism goes only through capabilities declared with `with`. Every loop has an explicit bound. Given those three rules, the frame of every function is its signature, and termination comes from the syntax. Every contract that stays out of the explicitly marked Tier-2 zone lowers to a decidable SMT query. The rest of the design keeps that property while making the language fast to parse, cheap to compile, and cheap in tokens.

> **Notes for the adjudicator**
> - Sources: `research/CHARTER.md` and `research/01`–`08`, all read in full.
> - Where the research tracks disagree, this proposal picks one option. Those picks are listed in §0.
> - File extension: **`.bl`**. Package summary files: **`.blmeta`**.

---

## 0. Research conflicts resolved by this proposal

| Topic | Options in research | Proposal A choice | Why |
|---|---|---|---|
| Generic syntax | `List(u32)` comptime params (01) · `::[T]` (02) · `[T]` brackets (06, 08) | **`Name[T, N]`**, with bounds in the brackets | No turbofish, LL(1), and familiar from Go and Mojo. §3.4 proves it unambiguous. |
| Error propagation | prefix `try` (01, 06) · postfix `?` (05, 07) | **prefix `try` only** | Greppable. "Can fail here" reads left to right. Only one spelling (06 §7). |
| Effect clause | `uses [..]` (05) · `with ..` (07) | **`with Cap, Cap`** in signatures, and **`with Cap = expr { }`** for handlers | One keyword covers both uses. The two positions are syntactically disjoint. |
| References | second-class borrows (01, 03, 04) · lifetimes (02) | **No reference values.** Parameter modes `in` (default), `inout`, `take`. Scoped slice views. | No lifetimes. Framing is automatic (03 §3.1, 04 §2). |
| Locals | `let`/`var` (01) · `x :=` (06) | **`let` / `var`** | Familiar, and keeps statement dispatch keyword-led. |
| Statement end | `;` (01) · newline (06) | **Go-style automatic semicolon insertion (ASI) in the scanner** | A purely lexical rule with no parser feedback. |
| Contract position | first statements of the body (01) · after the signature (03, 06) | **After the signature, before `{`** | Extractable into `.blmeta` without reading bodies. |
| Error sets | inferred (01, 07) · declared (06) | **Always declared**, as a named enum or an anonymous `{A, B}` set | Signatures stay self-contained (charter pillar 6). No inference across modules. |
| Arrays | `[N]T` (Zig) · `[T; N]` (Rust) | **`[T; N]`** for arrays and **`[T]`** for slices | Familiar, and the type start is LL(1). |
| `assert` in release | always on (01) · erased (07) | **On, unless proved.** A proof is the only thing that removes a check. | TigerStyle-compatible, and costs nothing once proved. |

---

## 1. Core Design Philosophy & Hard Bans

### 1.1 Six axioms

1. **A place is never a value.** You can pass a place to read it (`in`), update it (`inout`), or give it away (`take`). You can never store a place, return it, or capture it. This removes lifetimes, aliasing and heap framing in one step.
2. **The signature is the whole contract.** A signature states:
   - its types;
   - which arguments it mutates (`inout`) or consumes (`take`);
   - what can fail (`! E`);
   - which world access it needs (`with Caps`);
   - what holds before and after (`requires` / `ensures`).

   A function with no `with` clause is pure, total and deterministic, so its body can be used directly as a specification.
3. **Everything is bounded.** A loop is either `for x in finite` or `while c bound n`. Executable code cannot recurse. Channels, pools and arenas have comptime capacities. Comptime evaluation has a step budget.
4. **Every operation is defined.** Each potential undefined behaviour is either a proof obligation or a deterministic trap (§4.7). A proof is the only thing that removes a runtime check.
5. **Each concept has one spelling.** One loop form per iteration kind, one way to propagate errors, one way to fail, one formatter output, and no keyword synonyms.
6. **No decision is hidden in the solver.** Anything outside the decidable core must be written as a `lemma`, `@nonlinear` or `@bits` (§5.6), so undecidability is always visible in the source.

### 1.2 Hard bans (v0.1)

| Banned | Why | Replacement |
|---|---|---|
| Token-tree macros, procedural macros, preprocessor | They escape the grammar, put an opaque host program in the trusted base, and break LSP and proofs (08) | Typed `comptime` and a closed `@derive` set |
| `<...>` generics, turbofish, `::` paths | `<` is ambiguous (08); `::` is overloaded (01) | `Name[T]`; `.` is the only path separator |
| Lifetimes; stored, returned or captured references | The main source of agent repair loops and borrow-checker cost (04) | Parameter modes, scoped views, `Pool` plus `Handle` |
| `null` / `nil` | Adds a hidden failure branch to every access | `?T` (sugar for `Option[T]`) |
| Exceptions, unwinding, panics with recovery | Hidden control-flow edges | `T ! E`; defects abort deterministically |
| Implicit numeric conversions or truthiness | Cause silent overflow and SMT sort mismatches | `u64(x)` for lossless widening; `.wrap`, `.check` and `.exact` for narrowing |
| User operator overloading, function overloading, default or named arguments | Make type checking search, hide calls, and create many spellings | Named methods |
| Classes, inheritance, `dyn` dispatch | Opaque call targets block modular verification | `enum`, static traits |
| Closures | Would need captured references or environments, which are hidden allocation and aliasing | Traits, function items passed to `spawn`, comptime |
| Recursion in executable code | Stack depth becomes unbounded and termination needs proofs | Bounded loops; recursion is allowed only in `ghost fn` and `lemma` with `decreases` |
| Unbounded loops | TigerStyle rule: put a limit on everything | `while c bound n`. Event loops use `bound forever`, which is only legal under `with Proc`. |
| Global mutable state, `init()` hooks | Break determinism, DST and framing | State passed `inout`; constants via item-level `let` |
| Ambient I/O, time, randomness, environment, allocation | Break purity and DST (07) | Capabilities: `with Clock, Rng, Net, Disk, Env, Proc, Task, Alloc, Log` |
| `async` / `await` | Function colouring | Scheduling is the `Task` capability |
| GC, implicit RC, implicit `Drop` | Hidden pauses and hidden control flow | Value semantics, `defer`/`errdefer`, `@linear` |
| `usize` / `isize` | Architecture-dependent behaviour | `u32` lengths and indices |
| User `unsafe` | Blows up the trusted base | Audited `std.sys`, with `@trusted` contracts counted by `bl audit` |
| Runtime reflection | Breaks closed-world proofs | `meta.*` at comptime only |
| Associated types, specialization, blanket or orphan impls, higher-kinded types | Cause trait-solver search and coherence holes (02, 08) | Trait type parameters; one impl per (trait, type) |
| Tuples | A second product-type spelling | Named `struct` |
| `continue`, `let … else`, `if let` | Extra control-flow edges or extra spellings | `if`/`else` and `match` |
| Shadowing, including shadowing predeclared names | Ambiguous names in specs and diagnostics | Rename |
| Import cycles, glob imports | Hurt Go-speed scheduling and locality | DAG of packages, explicit `use` |
| Type-returning comptime (`@Type`-style reification) | Breaks definition-site checking | Generics and `@derive` |
| Multi-shot continuations | Break linearity and the CFG used for proofs | One-shot lexical handlers |

---

## 2. Keywords & File Extension

### 2.1 Reserved keywords (exactly 38)

| # | Keyword | Category | Purpose |
|---|---|---|---|
| 1 | `fn` | item | function |
| 2 | `struct` | item | product type |
| 3 | `enum` | item | sum type, including error sets |
| 4 | `trait` | item | static interface, including laws |
| 5 | `impl` | item | inherent or trait implementation |
| 6 | `type` | item | alias or refinement type |
| 7 | `pub` | item | export (the only visibility modifier) |
| 8 | `use` | item | import |
| 9 | `let` | binding | immutable local, or item-level comptime constant |
| 10 | `var` | binding | mutable local |
| 11 | `if` | control | conditional expression |
| 12 | `else` | control | alternative branch |
| 13 | `match` | control | exhaustive pattern match |
| 14 | `for` | control | iteration over a range, array or slice (bounded by its length) |
| 15 | `in` | control | `for x in …`, `forall i in …` |
| 16 | `while` | control | conditional loop (must have `bound`) |
| 17 | `bound` | control | iteration cap for `while` |
| 18 | `break` | control | leave the innermost loop |
| 19 | `return` | control | early successful exit |
| 20 | `try` | error | propagate failure |
| 21 | `fail` | error | raise failure |
| 22 | `defer` | cleanup | run at every scope exit |
| 23 | `errdefer` | cleanup | run at scope exit on the failure path only |
| 24 | `inout` | ownership | exclusive read and write access to a place |
| 25 | `take` | ownership | ownership transfer (move) |
| 26 | `comptime` | meta | compile-time function or assertion |
| 27 | `with` | effects | capability clause, or scoped handler/resource block |
| 28 | `requires` | spec | precondition |
| 29 | `ensures` | spec | postcondition (`ensures fail` for the failure path) |
| 30 | `invariant` | spec | loop invariant or type invariant |
| 31 | `decreases` | spec | termination measure |
| 32 | `assert` | spec | checked fact: a proof goal, then a free hypothesis |
| 33 | `assume` | spec | trusted fact, counted by `bl audit` |
| 34 | `ghost` | spec | erased state or functions |
| 35 | `lemma` | spec | erased proof procedure, also used for trait laws |
| 36 | `where` | spec | refinement predicate on a `type` |
| 37 | `forall` | spec | universal quantifier |
| 38 | `exists` | spec | existential quantifier |

**Other reserved tokens (not keywords):**
- Reserved literals: `true`, `false`.
- The wildcard token `_`.

**Predeclared identifiers.** These are not keywords and the parser treats them as ordinary identifiers. They cannot be shadowed. The resolver binds them by context.
- Primitive types: `bool u8 u16 u32 u64 i8 i16 i32 i64 f32 f64`.
- Ghost-only types: `int Seq Map Bag`.
- Standard types and bounds: `Option Result Order Move`.
- `self`, `Self`.
- `result`, bound only in `ensures`.
- `error`, bound only in `ensures fail`.
- `old`, a ghost function available in `ensures` and `invariant`.
- `forever`, legal only as a `bound` argument.
- Standard capabilities: `Alloc Clock Rng Net Disk Env Proc Task Log`.
- The comptime namespace `meta`.

**Deliberately not keywords:**
- `const`: item `let` and bracket value parameters cover it.
- `mut`, `move`: replaced by `inout` and `take`.
- `as`: conversions are calls.
- `self`: an ordinary parameter name.
- `loop`, `continue`, `async`, `await`, `unsafe`, `dyn`, `macro`, `class`, `uses`, `scope`.

### 2.2 Operators & punctuation (fixed; no user-defined operators)

```
+ - * / %   +% -% *%   & | ^ ~ << >>   == != < <= > >=   && || !   ==>
= += -= *= /= %= +%= -%= *%= &= |= ^= <<= >>=
. .. ..= , : ; => -> ! ? @ ( ) [ ] { } _
```

### 2.3 File extension: **`.bl`**

Recommended over `.big` for four reasons:
1. It is two characters and matches the `bl` CLI (`bl check`, `bl verify`, `bl test --sim`).
2. Every research track that names an extension uses `.bl` (03 §5, 05 §4); `.blmeta` follows naturally.
3. `.big` reads as a size adjective in prose and in agent prompts ("the big file"), which is a real source of retrieval ambiguity.
4. A directory is a package. All `*.bl` files in a directory share one scope, and there are no headers.

Artifacts:
- `bl.toml`: manifest, with fields such as `verify = 1`, the `comptime_steps` budget and pinned solver versions.
- `<pkg>.blmeta`: binary summary.
- `*.simtrace`: replayable DST trace.

---

## 3. Core LL(1) Grammar

### 3.1 Lexical rules

```ebnf
Ident    = Letter { Letter | Digit | "_" } .      (* minus keywords and reserved literals *)
IntLit   = Digit { Digit | "_" } | "0x" Hex { Hex | "_" } | "0b" Bin { Bin | "_" } .
FloatLit = Digit { Digit } "." Digit { Digit } [ ("e"|"E") ["-"] Digit { Digit } ] .
CharLit  = "'" ( Char | Escape ) "'" .
StrLit   = '"' { Char | Escape } '"' .
Attr     = "@" Ident [ "(" BalancedTokens ")" ] .  (* lexed as ONE token *)
Literal  = IntLit | FloatLit | CharLit | StrLit | "true" | "false" .
SEMI     = ";" .                                     (* explicit, or inserted by ASI *)
```

Lexer rules:
- **Maximal munch:** `..=` before `..` before `.`. Likewise `==>` before `==`, and `+%=` before `+%` before `+`.
- **Ranges vs floats:** `1..n` lexes as `1` `..` `n`, because a float needs a digit after the `.`.
- **Comments:** `//` line comments and `///` doc comments are trivia.

**Automatic semicolon insertion (ASI).** This is the only statement-terminator rule, and it is purely lexical:
- At a newline or EOF, the scanner emits `SEMI` if the previous token is one of: an `Ident`, any `Literal`, `_`, `)`, `]`, `}`, `return` or `break`.
- `Attr` is **not** a trigger, so an attribute on its own line attaches to the next item.
- No other state is consulted: no bracket depth and no parser feedback. This is Go's rule.
- Consequences, all enforced by the formatter:
  - A multi-line expression breaks *after* a binary operator.
  - A multi-line list needs a trailing `,`.
  - `} else {` stays on one line.

**Meta-rule.** `List⟨X⟩ = X [ "," [ List⟨X⟩ ] ]` is a comma list with an optional trailing comma. It is LL(1) because FIRST(X) is disjoint from the closing bracket.

### 3.2 Files, items, signatures

```ebnf
File        = { Use } { Decl } EOF .
Use         = "use" Ident UseTail SEMI .
UseTail     = [ "." ( Ident UseTail | "{" List⟨Ident⟩ "}" ) ] .

Decl        = { Attr } [ "pub" ] DeclBody .
DeclBody    = FnDecl | "ghost" FnDecl | LemmaDecl | StructDecl | EnumDecl
            | TraitDecl | ImplDecl | TypeDecl SEMI | ConstDecl SEMI
            | "comptime" ( FnDecl | "assert" Expr SEMI ) .
ConstDecl   = "let" Ident ":" Type "=" Expr .              (* initializer evaluated at comptime *)
TypeDecl    = "type" Ident [ TParams ] "=" Type [ "where" Expr ] .

FnDecl      = "fn" Ident [ TParams ] Params [ "->" TypeTerm ] [ "!" ErrType ]
              [ "with" CapList ] SigTail .
LemmaDecl   = "lemma" Ident [ TParams ] Params SigTail .
SigTail     = { SEMI | Clause } [ Block [ SEMI ] ] .        (* body omitted only in traits *)
Clause      = "requires" ExprNS
            | "ensures" [ "fail" ] ExprNS
            | "decreases" ExprNS .

TParams     = "[" List⟨TParam⟩ "]" .
TParam      = Ident [ ":" Bounds ] .                       (* type vs value param: resolver *)
Bounds      = TypePath { "+" TypePath } .
Params      = "(" [ List⟨Param⟩ ] ")" .
Param       = [ "inout" | "take" ] Ident [ ":" Type ] .    (* type omitted only for `self` *)
CapList     = TypePath { "," TypePath } .

StructDecl  = "struct" Ident [ TParams ] "{" Fields Invs "}" [ SEMI ] .
Fields      = [ Field [ "," Fields ] ] .
Field       = [ "pub" ] [ "ghost" ] Ident ":" Type .
Invs        = [ "invariant" Expr [ SEMI Invs ] ] .
EnumDecl    = "enum" Ident [ TParams ] "{" [ List⟨Variant⟩ ] "}" [ SEMI ] .
Variant     = Ident [ "(" List⟨Type⟩ ")" | "{" Fields "}" ] .
TraitDecl   = "trait" Ident [ TParams ] [ ":" Bounds ] "{" { TraitItem } "}" [ SEMI ] .
TraitItem   = FnDecl | LemmaDecl .
ImplDecl    = "impl" [ TParams ] TypePath [ "for" TypeTerm ] "{" { ImplItem } "}" [ SEMI ] .
ImplItem    = { Attr } [ "pub" ] ( FnDecl | "ghost" FnDecl | LemmaDecl ) .
```

Static rules that are not part of the grammar:
- A `FnDecl` outside a trait must have a body.
- Impl methods do not restate trait contracts; they inherit them.
- `self` may omit its type, which is then `Self`.

### 3.3 Types

```ebnf
Type        = TypeTerm [ "!" ErrType ] .
TypeTerm    = TypePath | "[" Type [ ";" Expr ] "]" | "?" TypeTerm .
TypePath    = Ident { "." Ident } [ TArgs ] .
TArgs       = "[" List⟨TArg⟩ "]" .
TArg        = TypeTerm | IntLit | "(" Expr ")" .
ErrType     = TypePath | "{" List⟨Ident⟩ "}" .
```

The forms:
- `[T]`: slice view.
- `[T; N]`: array.
- `?T`: `Option[T]`.
- `T ! E`: `Result[T, E]`.
- `! {Full, Empty}`: anonymous error set.

### 3.4 Statements, loops, handlers

```ebnf
Block       = "{" StmtList "}" .
StmtList    = [ Stmt [ SEMI StmtList ] ] .
Stmt        = LetStmt | "var" VarRest | "ghost" ( LetStmt | "var" VarRest )
            | WhileStmt | ForStmt
            | "return" [ Expr ] | "fail" Expr | "break"
            | "defer" Expr | "errdefer" Expr
            | "assert" Expr [ "," StrLit ] | "assume" Expr
            | WithStmt | ExprStmt .
LetStmt     = "let" Pattern [ ":" Type ] "=" Expr .
VarRest     = Ident [ ":" Type ] "=" Expr .
ExprStmt    = Expr [ AssignOp Expr ] .
AssignOp    = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "+%=" | "-%=" | "*%="
            | "&=" | "|=" | "^=" | "<<=" | ">>=" .

WhileStmt   = "while" ExprNS "bound" ExprNS LoopTail .
ForStmt     = "for" ( Ident | "_" ) "in" ExprNS LoopTail .
LoopTail    = { SEMI | "invariant" ExprNS | "decreases" ExprNS } Block .

WithStmt    = "with" WithBind { "," WithBind } Block .
WithBind    = Ident "=" ExprNS .
```

Block value rule: a block's value is the value of its **final expression statement**, whether or not it ends in `;`. ASI makes the trailing-semicolon distinction meaningless, and this rule makes the value independent of it. Any other non-unit expression statement is an error ("unused value"), which also enforces must-use on `T ! E`.

### 3.5 Expressions

The grammar is parameterized: `Expr⟨ns⟩`, where `ns` means "no struct literal". `ExprNS` stands for `Expr⟨true⟩`, and `Expr` stands for `Expr⟨false⟩`. Inside `( )`, `[ ]` and `{ }` the parameter resets to `false`.

```ebnf
Expr⟨ns⟩    = Implies⟨ns⟩ .
Implies     = Logic [ "==>" Implies ] .                               (* right-assoc, spec only *)
Logic       = Cmp [ "&&" Cmp { "&&" Cmp } | "||" Cmp { "||" Cmp } ] . (* no &&/|| mixing *)
Cmp         = Range [ CmpOp Range ] .                                 (* non-associative *)
CmpOp       = "==" | "!=" | "<" | "<=" | ">" | ">=" .
Range       = Bits [ ( ".." | "..=" ) Bits ] .
Bits        = Sum { ( "&" | "|" | "^" | "<<" | ">>" ) Sum } .
Sum         = Product { ( "+" | "-" | "+%" | "-%" ) Product } .
Product     = Unary { ( "*" | "/" | "%" | "*%" ) Unary } .
Unary       = ( "-" | "!" | "~" ) Unary | "try" Postfix | Postfix .
Postfix⟨ns⟩ = Primary { "." Ident | "[" List⟨Arg⟩ "]" | "(" [ List⟨Arg⟩ ] ")" }
              [ StructLit ]                                           (* only if ns = false *)
Arg         = [ "inout" | "take" ] Expr .
StructLit   = "{" [ List⟨FieldInit⟩ ] "}" .
FieldInit   = Ident [ ":" Expr ] .
Primary⟨ns⟩ = Ident | Literal | "(" Expr ")"
            | "." Ident [ "(" [ List⟨Expr⟩ ] ")" | StructLit ]          (* StructLit only if ns = false *)
            | "[" [ Expr ( ";" Expr | [ "," [ List⟨Expr⟩ ] ] ) ] "]"    (* array literal / repeat *)
            | IfExpr | MatchExpr | Block | "comptime" Block
            | ( "forall" | "exists" ) ( Ident | "_" ) "in" Expr ":" Expr⟨ns⟩ .
IfExpr      = "if" ExprNS Block [ "else" ( IfExpr | Block ) ] .
MatchExpr   = "match" ExprNS "{" Arms "}" .
Arms        = [ Arm [ "," Arms ] ] .
Arm         = Pattern [ "if" Expr ] "=>" ArmBody .
ArmBody     = Expr | "return" [ Expr ] | "fail" Expr | "break" .

Pattern     = PatAtom { "|" PatAtom } .
PatAtom     = "_" | Literal [ ( ".." | "..=" ) Literal ] | "-" IntLit
            | "." Ident [ PatArgs ] | Ident [ "." Ident { "." Ident } [ PatArgs ] | PatArgs ] .
PatArgs     = "(" List⟨Pattern⟩ ")" | "{" List⟨FieldPat⟩ "}" .
FieldPat    = Ident [ ":" Pattern ] .
```

Static rules applied to the AST (syntactic only, no type information):

- **Operator-class mixing.** An unparenthesized expression may nest one class inside another only in these cases:
  - arithmetic inside a comparison;
  - a comparison inside a logical operator;
  - a logical operator inside `==>`.

  So bitwise operators never mix with arithmetic or comparison without parentheses: `(c & 1) == 1` is required.
- **`try`.** At most one per expression.
- **Lone identifiers in patterns.** A lone identifier is always a binding. Named constants in patterns must be qualified (`pkg.MAGIC`).
- **Struct literals.** Only legal after a path. `f(x) { … }` is rejected.
- **`assert` and contracts.** The expression must be pure: no `inout`, no `with`, no `try`.

### 3.6 LL(1) argument

**Parse dispatch: FIRST sets are pairwise disjoint.**

| Nonterminal | Alternatives (FIRST) |
|---|---|
| `DeclBody` | `fn` · `ghost` · `lemma` · `struct` · `enum` · `trait` · `impl` · `type` · `let` · `comptime` |
| `Stmt` | `let` `var` `ghost` `while` `for` `return` `fail` `break` `defer` `errdefer` `assert` `assume` `with`, versus FIRST(Expr) = {Ident, Literal, `(` `.` `[` `{` `-` `!` `~` `try` `if` `match` `comptime` `forall` `exists`} |
| `Primary` | Ident · Literal · `(` · `.` · `[` · `if` · `match` · `{` · `comptime` · `forall`/`exists` |
| `TypeTerm` | Ident · `[` · `?` |
| `TArg` | {Ident `[` `?`} · IntLit · `(` |
| `PatAtom` | `_` · Literal · `-` · `.` · Ident |
| `SigTail` loop / exit | {SEMI `requires` `ensures` `decreases`}, then `{`. FOLLOW = {`fn` `lemma` `ghost` `pub` Attr `}` EOF …}, which contains neither SEMI nor `{`. |
| `LoopTail` loop / exit | {SEMI `invariant` `decreases`}, then `{` |
| `ensures` tail | `fail` (not in FIRST(Expr), because `fail` is a statement form only) versus FIRST(Expr) |
| `Param` mode | `inout` · `take` · Ident |
| `return` operand | FIRST(Expr) versus FOLLOW = {SEMI `}` `,`} |

**Theorem (no `<` / generics ambiguity).**
1. `<` and `>` appear in exactly one production, `CmpOp`. `>>` appears only in `Bits`. No production uses them as delimiters.
2. `[` appears in five contexts, and the nonterminal being expanded selects exactly one:
   - (a) `TypeTerm` start: array or slice type.
   - (b) After a `TypePath` in type context: `TArgs`.
   - (c) After a declaration name or `impl`: `TParams`.
   - (d) In the `Postfix` loop, after a complete `Primary`: a bracket argument list.
   - (e) At `Primary` start: an array literal.

   Contexts (d) and (e) cannot both apply, because (d) requires a primary already parsed (postfix position) and (e) requires none (prefix position).
3. `]` only closes. `Map[K, Vec[T]]` ends with two `]` tokens, so there is no `>>` splitting.
4. In context (d), whether `xs[i]` is an index or `max[u32]` is an instantiation is decided by **name resolution after parsing**. The AST shape is the same either way, so the parser never consults the symbol table.

Worked example: `f(a < b, c > (d))` has exactly one parse, two comparisons. The generic call is spelled `f(a[b, c](d))`. Chained comparisons such as `a < b > c` are syntax errors because `Cmp` is non-associative: a second `CmpOp` is not in FOLLOW(Cmp). ∎

**Struct literal versus block.** Every expression that is immediately followed by a block is parsed as `ExprNS`. This covers `if`, `while`, the `bound` operand, `for`, the `match` scrutinee, contract clauses, loop clauses and `with` bindings. In `ns` mode, `StructLit` is not an alternative, so `{` is in FOLLOW and begins the block. Writing `if p == (Point { x: 0, y: 0 }) { … }` restores the literal. The `⟨ns⟩` parameter takes two values, so the grammar is a finite family of LL(1) nonterminals.

**Other classic ambiguities, and how each is removed:**
- **Dangling `else`:** removed by mandatory braces.
- **`|` in patterns versus bitwise or:** these live in disjoint nonterminals.
- **`!` as "not" versus as error union:** `Unary` in expressions; after `TypeTerm` or the signature in types.
- **Leading-dot variant versus field access:** `.` at `Primary` start versus in the `Postfix` loop.
- **Unary versus binary `-`:** prefix position versus the loop continuation.
- **Statement boundaries:** ASI depends only on the previous token.

The parser is predictive recursive descent: linear time, no backtracking, no lookahead beyond one token, and nesting capped at 256.

---

## 4. Memory & Ownership Model

### 4.1 Value kinds (abilities)

| Kind | Declared by | Copy | Implicit drop | Examples |
|---|---|---|---|---|
| **data** | default (every field is data) | yes (a flat `memcpy` that never allocates) | yes | `u32`, `Account`, `[u8; 64]`, `RingBuf[u32, 8]` |
| **unique** | `@unique` | no (move only) | yes | `Pool[T, N, B]`, `Chan` ends |
| **linear** | `@linear` | no | **no**: must be consumed on every path | `Block[T]`, `Grant`, `Join[R]`, file handles |

Kinds are derived structurally: a struct containing a linear field is linear.

Type parameters:
- `[T]` means `T` is data.
- `[T: Move]` accepts any kind. The body may only move `T` values.

Every value that owns heap memory is linear, so **copying never allocates and never deep-copies**.

### 4.2 Parameter modes

| Mode | Syntax (declaration · call site) | Entry → exit | Caller-visible effect |
|---|---|---|---|
| in (default) | `x: T` · `x` | init → init, read-only | Shared read. No overlapping writer for the duration of the call. |
| inout | `inout x: T` · `inout x` | init → init | Exclusive access. The caller's place receives the new value on **both** success and failure. There is no rollback, so `ensures fail` states the failure post-state. |
| take | `take x: T` · `take x` | init → moved | Ownership transfers. The caller's binding is dead until reassigned. |

Call-site markers are mandatory and must match the declared mode. The only exception is the **method receiver**: `buf.push(x)` with `inout self` requires `buf` to be a `var` place, and `take self` moves it.

**Returns are always owned values.** No function can return a place or a view.

### 4.3 Law of Exclusivity

For any two simultaneously active accesses to overlapping storage, either both are reads or there is exactly one access.

- An access is opened by a call argument or by a scoped view binding, and closed at call return or block end.
- Overlap is computed on a *root + field path*:
  - `p.a` and `p.b` are disjoint.
  - `a[i]` and `a[j]` are treated as overlapping, because a dynamic index is a wildcard.
- The check costs `O(events × max_path_depth)` (04 §3).

```bl
swap(inout a[i], inout a[j])   // E0301: overlapping inout of `a` (dynamic indices)
a.swap(i, j)                   // ok: one exclusive access; i == j is defined behaviour
```

### 4.4 Scoped views (zero-copy slices)

`[T]` is a **second-class view type**:
- Allowed: parameter types; `let` locals bound to a projection `src[lo..hi]`; `for` iterables.
- Forbidden: struct and enum fields, return types, array elements, generic arguments, `take` arguments, and anything passed to `spawn`.
- While a view is live, its root is frozen against writes.

The obligations of `src[lo..hi]` are `lo <= hi && hi <= src.len`. When a view must outlive a call, you persist a `Span { lo, hi }` and re-project in the consumer (§8c).

### 4.5 Pools & handles

```bl
pub struct Handle[T, B] { index: u32, gen: u32 }        // inert, copyable identity; B = brand
@unique
pub struct Pool[T, N: Cap, B] { … }                      // owns slots, generations, free list
impl[T, N: Cap, B] Pool[T, N, B] {
    pub fn new(fill: T) -> Pool[T, N, B]
    pub fn insert(inout self, x: T) -> Handle[T, B] ! {Full}
    pub fn remove(inout self, h: Handle[T, B]) -> T ! {Stale}
    pub fn live(self, h: Handle[T, B]) -> bool         // index < N, occupied, gen matches
}
```

- **Place access** `pool[h]` (read or write) carries the obligation `pool.live(h)`. If that is unproved, a runtime check traps. This follows the same policy as array bounds.
- **Brand `B`.** `B` is a zero-sized marker struct, so using a handle on a different pool *type* is a type error. Pools are `@unique`, so one pool's generations cannot be duplicated by copying.
- **Generation exhaustion.** A slot whose generation counter is exhausted is retired, never reused, and `insert` reports `Full`.
- **Two mutable slots** are obtained only through `pool.pair(h1, h2)`. It validates both handles and checks that they are distinct, once, under one exclusive access.

### 4.6 Allocation capability & arenas

```bl
// std: Alloc is a capability; Block is linear and must return to the same allocator.
fn make[T](n: u32) -> Block[T] ! {OutOfMemory}     // Alloc.make[T](n)
fn free[T](take b: Block[T])                       // Alloc.free(take b)
```

- A **function with no `with Alloc` cannot allocate.**
- **TigerStyle "static allocation after init"** is just effect typing: `main` holds `Alloc` and passes it to `init`, and the steady-state `serve` signature omits `Alloc`. The compiler therefore proves that no allocation happens after initialization.
- **Arenas** are scoped handlers:
  ```bl
  with Alloc = Arena.over(take backing) { … }
  ```
  Blocks from the arena are linear, so the arena's exit (reset) cannot run while any of its blocks is outstanding.
- **Linear cleanup** uses `defer Alloc.free(take b)`. After a `defer` registration the value may still be used non-consumingly, but it cannot be moved elsewhere.

### 4.7 Zero undefined behaviour

| Hazard | Resolution (VC = proof obligation; if unproved, a deterministic trap in every build) |
|---|---|
| Out-of-bounds index or slice | VC: `i < len`, `lo <= hi <= len` |
| Integer overflow (`+ - *`), `MIN / -1` | VC. Wrapping only via `+% -% *%`. |
| Division or remainder by zero; shift amount ≥ width | VC |
| Uninitialized memory | Impossible: definite-initialization check; arrays need an initializer (`[x; N]`) |
| Use-after-free or dangling pointer | Impossible: there are no reference values |
| Stale or foreign handle | VC `live(h)` plus brand typing |
| Data race | Impossible: no shared mutable state; cross-task transfer is a move |
| Invalid enum or bool bits | Impossible: no transmute in user code |
| Stack overflow | Executable code has an acyclic call graph, so the compiler computes the maximum stack depth and records it in `.blmeta`. The link fails if it exceeds `stack_max`. |
| Loop runaway | `bound` exceeded: VC, otherwise trap `BoundExceeded` |
| Refinement or invariant violation | VC, otherwise trap at the observation point |

A trap aborts the process deterministically with a structured report. It never unwinds.

---

## 5. Verification Model

### 5.1 Specification syntax summary

| Construct | Exact syntax | Meaning | Runtime cost |
|---|---|---|---|
| Precondition | `requires P` (after the signature) | Caller obligation; assumed in the body | 0 if proved |
| Success postcondition | `ensures P` | On a normal return. `result: T`; `old(e)` evaluates `e` at entry. | 0 if proved |
| Failure postcondition | `ensures fail P` | On any `fail` or `try` exit. `error: E`; `old(e)` is available. | 0 if proved |
| Loop invariant | `invariant P` (`while`/`for` header) | Holds at every iteration head. In a `for i in a..b`, `i` ranges over `a..=b`, so `i == b` after exit. | 0 if proved |
| Type invariant | `invariant P` (struct body, refers to fields via `self`) | Holds for every value of the type at observation points (§5.3) | 0 if proved |
| Termination | `decreases m` (loops, `ghost fn`, `lemma`) | `m >= 0` and strictly decreases each step | 0 |
| Assertion | `assert P` or `assert P, "why"` | A proof goal, then a free hypothesis. A constant `P` is checked at compile time. | Trap check unless proved |
| Trusted fact | `assume P` | Hypothesis without proof. Executed as a check in debug and sim builds. Counted by `bl audit`; forbidden under `verify = "strict"`. | Debug/sim only |
| Ghost state | `ghost let x = e`, `ghost var x = e`, `ghost f: T` (field) | Erased. Data may not flow from ghost to executable code. | 0 |
| Spec function | `ghost fn f(..) -> T { … }` | Pure. May use `int`/`Seq`/`Map`. May recurse with `decreases`. Erased. | 0 |
| Lemma | `lemma l(..) requires … ensures … { proof }` | Erased procedure. Calling `l(args)` imports its `ensures` at the call site. | 0 |
| Refinement type | `type Port = u16 where self >= 1024` | Subtype of `u16`. Base-to-refined assignment produces a VC. `Port.check(x) -> Port ! {OutOfRange}` is the runtime gate. | 0 |
| Quantifiers | `forall i in a..b: P`, `exists i in a..b: P`, and Tier 2 only `forall x in T: P` | Bounded quantifiers are executable in debug and sim builds | 0 |
| Theory switch | `@bits` / `@nonlinear` on a `fn` or `lemma` | That function's VCs use QF_BV (Tier 1) or NIA (Tier 2) | 0 |

Specification semantics:
- **Arithmetic is mathematical.** All arithmetic in specs and ghost code is over `int`; machine integers embed implicitly. Storing into a machine-typed ghost variable produces a range VC.
- **`==` is logical equality.** In specs, `==` is structural equality for every type. In executable code, `==` requires `Eq`.
- **Pure executable functions can appear in specs.** A function with no `with`, `inout` or `take` can be called inside specs. There is no separate `spec fn` / `exec fn` pair. Spec calls must satisfy their callees' `requires`, which is checked as well-formedness in clause order.

### 5.2 Encoding: why framing is automatic

1. **`inout` is a value pair.** A function `f(inout s: S, x: X) -> R` is encoded as a relation over `(s₀, x) → (s₁, r)`. At a call `f(inout p.count, x)`, the caller's state becomes `p₁ = p₀{count := s₁}`. Every other root keeps its SMT symbol. There is no heap, no `modifies` clause and no separation logic (03 §3.1, 04 §4).
2. **Disjointness is checked first.** Two `inout` arguments are proved disjoint by the exclusivity checker (§4.3) *before* the callee's contract is imported.
3. **Capabilities are explicit abstract state.** A capability carries abstract state such as `Journal.log`. `with Journal` threads `Journal₀ → Journal₁` through the call. Functions without `with` cannot touch it.
4. **Callers see contracts, not bodies.** Across modules, callers see only contracts. Within a module, non-loop pure bodies are also unfolded once (fuel 1). Functions containing loops are always opaque.

### 5.3 Type invariants & observation points

A value of type `S` must satisfy `S`'s invariants at these points:
- construction (struct literal);
- every call boundary where it is passed, at entry and exit, including `inout`;
- return;
- assignment into a field or array of another type.

Between observation points, a local `var` or an `inout` place may break the invariant temporarily. This is sound because values are alias-free, so no other code can observe the intermediate state and there are no re-entrancy hazards.

### 5.4 The decidable core ("green zone", Tier 1)

| Allowed in Tier 1 | Encoding |
|---|---|
| Linear arithmetic over machine ints and `int`. `*`, `/`, `%` with **one literal operand**. | QF_LIA |
| `x >> k`, `x << k` for literal `k`; `x & (2ᵏ-1)` | Normalized to `div`/`mul`/`mod` by a constant, so it stays in QF_LIA |
| Structs, enums, `?T`, `T ! E`, structural `==` | Algebraic datatypes |
| Arrays and slices (with `len`), `Seq[T]`, `Map[K, V]` | Array theory with extensionality |
| Bounded `forall`/`exists` with no quantifier alternation | Goals: skolemized, so no instantiation is needed. Hypotheses: instantiated once at every ground index term in the VC (the array-property-fragment strategy). No user triggers. |
| Trait laws (§7.3) | Instantiated once, with no chaining, at every ground application of the law's method |
| Pure calls | Contract axioms, plus a fuel-1 unfolding within the module |
| `@bits` functions | Whole function in QF_BV (Bitwuzla, falling back to Z3). Mixing int and BV in one VC is a compile error. |

**Rejected from Tier 1** (the compiler names the construct and points to Tier 2):
- non-literal `*`, `/`, `%`;
- unbounded `forall x in T`;
- quantifier alternation in hypotheses;
- induction;
- `Bag[T]` (multiset);
- non-constant bitwise operations outside `@bits`.

An `unknown` solver result inside the green zone is filed as a compiler bug.

### 5.5 Tier pipeline

```
source ─parse─▶ AST ─resolve/type─▶ typed IR ─▶ checked MIR (exclusivity, linearity, effects, init)
                                                    │
 Tier 0 (bl check; always on; no SMT; <5 ms/fn) ◀───┤ interval/octagon abstract interpretation
   • types, exhaustiveness, linearity, effects,      │ + refinement propagation + callee ensures
     no-recursion, bound presence                    │ discharges ~70–90% of safety VCs
   • unproved safety VC ⇒ runtime check + "unproved" diagnostic
                                                    ▼
 Tier 1 (bl verify; background daemon) ─ VC gen (weakest precondition over passive SSA,
   split per assertion) ─▶ fragment classifier ─▶ content-hash cache ─▶ portfolio
   (Z3 ∥ CVC5 for LIA/ADT; Bitwuzla for @bits); deterministic rlimit, canonical hypothesis order
   targets: median <50 ms, p99 <500 ms per function
                                                    ▼
 Tier 2 (opt-in per package: verify = 2) ─ lemmas with decreases (induction), @nonlinear,
   unbounded quantifiers, Bag; optional Alethe/LRAT certificate export
```

Rules that cut across the tiers:
- **VC cache key:** `H(normalized VIR of the body ‖ the function's own contract ‖ callee contract hashes (not bodies) ‖ lemma, law and layout dependencies ‖ fragment ‖ solver triple)`. Editing a body re-verifies only that function. Editing a contract re-verifies only its direct callers. A timeout or `unknown` is stored as *unproved*, never as proved.
- **Proofs remove checks.** Proved obligations erase their runtime checks in release builds. Unproved ones stay as checks in every build.
- **Fail-closed builds.** `bl build --verified` fails on any obligation that is pending, unknown, timed out or stale.

### 5.6 Counterexamples (JSONL, one object per failure)

```json
{"v":1,"code":"V104","kind":"verify.counterexample","fn":"ring.RingBuf.push",
 "clause":"ensures[0]","span":{"file":"ring.bl","bytes":[812,851]},
 "text":"self.count == old(self.count) + 1","status":"sat","tier":1,
 "witness":{"old(self)":{"head":1,"count":2,"items":[0,7,9,0]},"x":5},
 "trace":[{"line":41,"stmt":"self.items[tail] = x","vals":{"tail":3}},
          {"line":43,"stmt":"<exit>","vals":{"self.count":2}}],
 "hint":{"category":"missing_update","fix":{"insert":"self.count += 1\n","at":[880,880],
         "applicability":"verified"}},"cache_key":"vc:9f2c…"}
```

- **Witnesses are minimized** toward small integers and short slices before they are reported.
- **Replayable tests.** `bl verify --emit-test` writes the witness out as a deterministic `@test`.
- **Vacuity checks.** An unsat core over contradictory `requires` clauses is reported as `V201 vacuous`.

---

## 6. Errors, Effects, Structured Concurrency, DST

### 6.1 Errors

- **Type form.** `T ! E` (sugar for `Result[T, E]`, with variants `.Ok(v)` / `.Err(e)`). `E` is an `enum` or an anonymous set `{A, B}`.
- **Unit success.** Omit `->`: `fn push(inout self, x: T) ! {Full}`.
- **Raising.** `fail .Variant` or `fail .Variant(payload)`. The enum is inferred from the function's `! E`.
- **Propagating.** `try call(...)` re-raises when every variant of the callee's error set exists in the caller's set **by name and payload type** (a bitset subset check, O(1)). There are no user `From` hooks, so there are no silent conversions.
- **Handling.** `match r { .Ok(v) => …, .Err(.Full) => …, }` must be exhaustive. A `_` wildcard is rejected in `.Err(...)` position (E0412), so adding a variant breaks every call site that does not handle it.
- **Must-use.** A `T ! E` cannot be dropped. Statement position is an error, and there is no `let _ =`.
- **Cleanup.** `defer` runs LIFO on every exit. `errdefer` runs only on `fail` or `try` exits.
- **Defects are not errors.** Assertion, overflow, bounds and liveness traps abort deterministically. There is no recovery, no `unwrap` and no `panic`.

### 6.2 Capabilities & effects

```bl
@capability
pub trait Clock {
    fn now_ns(inout self) -> u64
    fn sleep_ns(inout self, d: u64) ! {Cancelled}
}

fn checksum(b: [u8]) -> u64                                  // no `with`: pure, total, deterministic
fn backoff(attempt: u8) -> u64 with Clock, Rng               // nondeterministic surface declared
fn persist(r: Row) ! DiskErr with Disk, Alloc
```

- **Purity is the absence of `with`.** A function without `with` cannot do I/O, read time or randomness, allocate, spawn, or touch authority, and the compiler checks this.
- **Using a capability.** Inside `fn f() with Clock`, the name `Clock` denotes the in-scope instance: `Clock.now_ns()`. Capability values are **second-class**: they cannot be stored, returned, or passed to `spawn` except through the spawned function's own `with` clause.
- **Handlers are lexical.** `with Clock = SimClock.at(0), Net = SimNet.chaos(seed) { … }` installs the bindings for the block only, and they are one-shot.
- **Attenuation is construction.** `with Alloc = Arena.over(take buf) { … }` and `with Net = Net.only(DB_HOST) { … }` narrow a capability for a block.
- **Signatures declare their sets.** Every signature declares its capability set, so there is no row inference across modules. Capability sets are named and first-order, with no row variables, which keeps checking decidable (07 §2).
- **v0.1 limit:** one instance per capability trait per scope.
- **Standard capabilities:** `Alloc Clock Rng Net Disk Env Proc Task Log`. User capabilities are `@capability trait`s.
- **Compilation:** a single register-sized capability bundle is passed by default; statically known handlers are specialized in release builds.

### 6.3 Structured concurrency (`Task`)

```bl
pub fn replicate_pair(a: Shard, b: Shard) -> u32 ! ReplErr with Net, Task {
    var acks: u32 = 0
    with s = Task.scope() {
        let h0 = s.spawn(replicate, a)          // function item + args; data args are copied
        let h1 = s.spawn(replicate, b)          // Join[u32 ! ReplErr] is linear, bound to `s`
        acks += try s.join(take h0)
        acks += try s.join(take h1)
    }                                           // scope exit: all children finished
    acks
}
```

- **Scoped resources.** `with x = e { }` binds a scoped resource whose type implements `Scoped`. Its `exit(take self)` runs at block end. For `Task.scope()`, exit joins every child.
- **`spawn` is an intrinsic.** `s.spawn(f, args…)` requires `f` to be a function item, its capability set to be a subset of the caller's, and its arguments to be data or `take`n values. Views and capabilities cannot be passed.
- **No orphans.** A child cannot outlive its scope.
  - On a normal path, every `Join` is linear and must be consumed by `s.join`.
  - On an early exit (`try`/`fail`/`return`), the scope cancels the remaining children in **reverse spawn order**, drains them, and so discharges the outstanding `Join` obligations.
- **Cancellation is a typed error.** Every suspension point (`join`, `send`, `recv`, `Clock.sleep_ns`, I/O) can fail with `Cancelled` under `with Task`. Error sets used there must contain `Cancelled`, and it cannot be swallowed silently.
- **Channels are bounded.** `let Ends { tx, rx } = Task.chan[Msg, 64]()`. `Tx` and `Rx` are `@unique`. `tx.send(take m) ! {Cancelled, Closed}`.
- **No `select` in v0.1.** Fan-in is done with a merger task.
- **Race freedom by construction.** No shared mutable state; values are moved. There is no `Send`/`Sync`.

### 6.4 Native deterministic simulation testing (DST)

Determinism closure:
- **All nondeterminism is capability-gated**, and `std.sim` provides implementations: `SimClock`, `SimRng`, `SimNet`, `SimDisk`, `SimTask`, `SimAlloc`.
- **Language-fixed behaviour:** strict IEEE-754 (no FMA contraction, no fast-math), unobservable addresses, insertion-ordered maps, stable sort.

```bl
@test
fn failed_journal_leaves_ledger_unchanged() ! {Denied} with Rng {
    var l = ledger.genesis(500)
    with Auth = AllowAll.new(),
        Journal = SimJournal.flaky(200_000),
        Clock = SimClock.at(0) {
        for _ in 0..10_000 {
            let from = Rng.below(ledger.ACCOUNTS_MAX)
            let to = Rng.below(ledger.ACCOUNTS_MAX)
            let amount = u64(Rng.below(100))
            let g = try ledger.authorize(from, to, amount)
            let snapshot = l
            match ledger.execute(inout l, take g) {
                .Ok(_) => {},
                .Err(.JournalFull) | .Err(.SameAccount) | .Err(.ZeroAmount) |
                    .Err(.Frozen) | .Err(.Insufficient) | .Err(.Overflow) => {
                    assert l == snapshot
                },
            }
        }
    }
}
```

```sh
bl test                                   # unit tests (real capabilities forbidden unless granted)
bl test --sim --seed 42                   # harness binds std.sim for every `with` in the test signature
bl test --sim --seeds 10000 --jobs 16 --swarm --faults=all --max-events=10_000_000
bl test --replay crash.simtrace           # seed + choice trace + build hash; shrinking on the trace
bl test --sim --check                     # runs twice, compares event-log hashes (determinism)
```

- **Contracts are free oracles.** In sim builds, `requires`/`ensures`/`invariant` execute at every step. Violations use the same JSONL schema as SMT counterexamples (§5.6).
- **Simulation semantics.** A single-threaded scheduler orders events by `(virtual_time, task_seq, rng_tiebreak)`. Virtual time jumps to the next event. Faults are injected at the capability layer.

---

## 7. Typed `comptime`, Generics & Traits

### 7.1 Generics: bracket syntax, checked at the definition site

```bl
pub fn max[T: Ord](a: T, b: T) -> T
    ensures result.cmp(a) != .Less && result.cmp(b) != .Less
{
    if a.cmp(b) == .Less { b } else { a }
}
let m = max(3, 9)                 // inferred: no turbofish
let k = max[u64](x, y)            // explicit instantiation reuses postfix brackets
pub struct RingBuf[T, N: Cap] { … }   // N is a value param because `Cap` resolves to a type
```

- **Parameter classification.** `[X: B]` is a type parameter if `B` resolves to a trait, and a value parameter if `B` resolves to a type (including refinements). `[T]` alone is a data type parameter.
- **Definition-site checking.** The body is type-checked **once**, against the bounds only. Using a method outside the bounds is an error at the definition, never at instantiation.
- **Inference.** First-order unification from argument types and the expected type. No backtracking and no overload sets.
- **Coherence.**
  - At most one `impl Trait for Type`, located in the module of the trait or of the type.
  - Impl heads are `Ctor[distinct params]`.
  - No overlap, no blanket impls, no specialization, no orphan impls.

  The lookup is a hash probe.
- **Codegen.**
  - Debug builds compile one body per generic and pass a dictionary: a value witness (size, align, copy) plus a trait witness.
  - Release builds monomorphize hot instances within a budget: at most 8 variants per body, nesting depth at most 4, and at most 1.5× package MIR size.

### 7.2 Traits

```bl
pub enum Order { Less, Equal, Greater }

pub trait Ord {
    fn cmp(self, other: Self) -> Order
    lemma refl(x: Self) ensures x.cmp(x) == .Equal
    lemma flip(x: Self, y: Self) ensures (x.cmp(y) == .Less) == (y.cmp(x) == .Greater)
    lemma trans(x: Self, y: Self, z: Self)
        ensures x.cmp(y) == .Less && y.cmp(z) == .Less ==> x.cmp(z) == .Less
}

impl Ord for u32 {
    fn cmp(self, other: u32) -> Order {
        if self < other { .Less } else if self > other { .Greater } else { .Equal }
    }
    lemma refl(x: u32) {}                 // empty proof body: discharged by the solver
    lemma flip(x: u32, y: u32) {}
    lemma trans(x: u32, y: u32, z: u32) {}
}
```

### 7.3 Laws make generic proofs modular

A body-less `lemma` in a trait is a **law**:
- Generic code assumes laws. Each law is instantiated once, at every ground application of its method in the VC: one round, with no matching loops.
- Every `impl` must prove each law.
- `@derive(Eq, Ord, Hash, Encode, Debug)` produces the impl together with law proofs by a single standard-library induction ("fieldwise `Ord` is `Ord`").

`max` above is therefore proved once for every `T`:
- In the `then` branch, `flip(a, b)` gives `b.cmp(a) == .Greater`, and `refl(b)` gives `b.cmp(b) == .Equal`.
- In the `else` branch, `refl(a)` gives `a.cmp(a) == .Equal`, and the branch condition gives `a.cmp(b) != .Less`.

### 7.4 `comptime`

```bl
/// CRC-32 table built at compile time; the evaluator is pure, deterministic, step-budgeted.
comptime fn crc32_table() -> [u32; 256] {
    var t = [0; 256]
    for i in 0..256 {
        var c = u32(i)
        for _ in 0..8 {
            c = if (c & 1) == 1 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 }
        }
        t[i] = c
    }
    t
}
pub let CRC32: [u32; 256] = crc32_table()            // item `let` initializers run at comptime
comptime assert meta.size(Frame) <= 16               // relation between layout constants
```

- **Where comptime runs.** A `comptime fn` is type-checked before any call. It may run only in comptime contexts: item `let` initializers, array lengths, value generic arguments, and `comptime assert`. Any pure function may also be called at comptime.
- **What it can produce.** Comptime produces **values only**: no tokens and no new types.
- **Reflection.** `meta.size / align / fields / variants (T)` return ordinary comptime values. They are legal only under a matching kind.
- **Evaluator guarantees.**
  - Memoized on `(fn, type args, value args)`.
  - Hermetic: no capabilities, so no I/O.
  - Budgeted by `comptime_steps` in `bl.toml`. Exceeding the budget is diagnostic `C001`, reported at the source call site.
- **Attributes are a closed set:** `@test @linear @unique @capability @derive(..) @bits @nonlinear @repr(C) @inline @mono @trusted`. No attribute rewrites syntax.

---

## 8. Three Verified Programs

### (a) Bounded ring buffer `RingBuf[T, N]`

```bl
// ring.bl — fixed-capacity FIFO. Inline storage, never allocates, verified at Tier 1.

/// Legal capacities. The upper limit keeps head + i inside u32 without proofs at call sites.
pub type Cap = u32 where self > 0 && self <= 1_048_576

pub struct RingBuf[T, N: Cap] {
    items: [T; N],
    head: u32,
    count: u32,
    invariant self.head < N
    invariant self.count <= N
}

impl[T, N: Cap] RingBuf[T, N] {
    /// Empty buffer. `fill` initializes every slot so no memory is ever undefined.
    pub fn new(fill: T) -> RingBuf[T, N]
        ensures result.count == 0
    {
        RingBuf { items: [fill; N], head: 0, count: 0 }
    }

    pub fn len(self) -> u32
        ensures result == self.count
    {
        self.count
    }

    /// Physical slot of logical position `i`. Pure, so the specs below reuse it.
    /// Uses a compare instead of `% N` to stay in linear arithmetic.
    fn slot(self, i: u32) -> u32
        requires i < N
        ensures result < N
    {
        let j = self.head + i
        if j < N { j } else { j - N }
    }

    /// Logical element `i`, where 0 is the oldest.
    pub fn at(self, i: u32) -> T
        requires i < self.count
    {
        self.items[self.slot(i)]
    }

    /// Appends `x`. Fails with no state change when full.
    pub fn push(inout self, x: T) ! {Full}
        ensures self.count == old(self.count) + 1
        ensures self.head == old(self.head)
        ensures self.at(self.count - 1) == x
        ensures forall i in 0..old(self.count): self.at(i) == old(self.at(i))
        ensures fail old(self.count) == N && self == old(self)
    {
        if self.count == N { fail .Full }
        let tail = self.slot(self.count)
        assert tail < N                         // before the write: target slot in range
        self.items[tail] = x
        self.count += 1
        assert self.count <= N                  // after the write: capacity respected
    }

    /// Removes the oldest element. Fails with no state change when empty.
    pub fn pop(inout self) -> T ! {Empty}
        ensures self.count == old(self.count) - 1
        ensures result == old(self.at(0))
        ensures forall i in 0..self.count: self.at(i) == old(self.at(i + 1))
        ensures fail old(self.count) == 0 && self == old(self)
    {
        if self.count == 0 { fail .Empty }
        let x = self.items[self.head]
        self.head = if self.head + 1 == N { 0 } else { self.head + 1 }
        self.count -= 1
        assert self.count < N                   // negative space: a slot is now free
        x
    }
}

@test
fn fifo_order_survives_wraparound() ! {Full, Empty} {
    var r = RingBuf[u32, 2].new(0)
    try r.push(10)
    try r.push(20)
    let a = try r.pop()
    assert a == 10
    try r.push(30)                              // tail wraps to physical slot 0
    let b = try r.pop()
    let c = try r.pop()
    assert b == 20
    assert c == 30
    assert r.len() == 0
}
```

How it verifies (all Tier 1, linear arithmetic plus arrays, no lemmas):
- **Struct invariants.** `head < N` and `count <= N` are assumed at entry and re-proved at exit.
- **`push`, first `forall`.** It is a goal, so it is skolemized. `slot(i) ≠ slot(count)` for `i < count < N` is a case split in linear arithmetic.
- **`pop`, `forall`.** `slot'(i) = slot(i + 1)` follows from the two `head'` cases.
- **Clause order matters.** `count == old(count) - 1` comes first, so the well-formedness of `old(self.at(0))` (which needs `old(count) > 0`) follows from it.
- **No `Eq` bound needed.** Spec `==` on `T` is logical equality.

### (b) Verified ledger transfer: conservation, no overflow, capability-scoped

```bl
// ledger.bl — balance-conserving transfers. Pure core + capability-scoped shell.

pub let ACCOUNTS_MAX: u32 = 1024
pub type AccountId = u32 where self < ACCOUNTS_MAX

@derive(Eq)
pub struct Account {
    pub id: AccountId,
    pub balance: u64,
    pub frozen: bool,
}

@derive(Eq)
pub struct Ledger {
    accounts: [Account; ACCOUNTS_MAX],
    invariant forall i in 0..ACCOUNTS_MAX: self.accounts[i].id == i
}

pub enum TransferErr { SameAccount, ZeroAmount, Frozen, Insufficient, Overflow }
pub enum ExecErr { SameAccount, ZeroAmount, Frozen, Insufficient, Overflow, JournalFull }

/// Proof that the authority approved exactly this transfer. Linear: it is spent exactly once,
/// and only this module can build or open it because its fields are private.
@linear
pub struct Grant { from: AccountId, to: AccountId, amount: u64, nonce: u64 }

pub struct Entry { nonce: u64, from: AccountId, to: AccountId, amount: u64, at_ns: u64 }
pub struct Receipt { pub nonce: u64, pub at_ns: u64 }

@capability
pub trait Auth {
    fn approve(inout self, from: AccountId, to: AccountId, amount: u64) -> u64 ! {Denied}
}

@capability
pub trait Journal {
    fn append(inout self, e: Entry) ! {JournalFull}
}

// ---------- specification ----------

/// Sum of the first `n` balances, in mathematical integers so the spec itself cannot overflow.
ghost fn sum(accts: [Account; ACCOUNTS_MAX], n: u32) -> int
    requires n <= ACCOUNTS_MAX
    decreases n
{
    if n == 0 { 0 } else { sum(accts, n - 1) + accts[n - 1].balance }
}

pub ghost fn total(l: Ledger) -> int {
    sum(l.accounts, ACCOUNTS_MAX)
}

/// Updating one slot shifts every prefix sum that covers it by exactly that slot's delta.
lemma sum_update(a: [Account; ACCOUNTS_MAX], b: [Account; ACCOUNTS_MAX], k: u32, n: u32)
    requires n <= ACCOUNTS_MAX && k < ACCOUNTS_MAX
    requires forall i in 0..ACCOUNTS_MAX: i == k || a[i] == b[i]
    ensures k < n ==> sum(b, n) == sum(a, n) - a[k].balance + b[k].balance
    ensures k >= n ==> sum(b, n) == sum(a, n)
    decreases n
{
    if n > 0 { sum_update(a, b, k, n - 1) }
}

/// The transfer rule, used both at runtime and in specs.
pub fn can_transfer(l: Ledger, from: AccountId, to: AccountId, amount: u64) -> bool {
    from != to &&
        amount > 0 &&
        !l.accounts[from].frozen &&
        !l.accounts[to].frozen &&
        l.accounts[from].balance >= amount &&
        l.accounts[to].balance <= u64.MAX - amount
}

// ---------- pure core ----------

pub fn genesis(balance: u64) -> Ledger {
    var accounts = [Account { id: 0, balance, frozen: false }; ACCOUNTS_MAX]
    for i in 0..ACCOUNTS_MAX
        invariant forall k in 0..i: accounts[k].id == k
    {
        accounts[i].id = i
    }
    Ledger { accounts }
}

/// Names the first violated rule. Fails exactly when the rule is false.
pub fn validate(l: Ledger, from: AccountId, to: AccountId, amount: u64) ! TransferErr
    ensures can_transfer(l, from, to, amount)
    ensures fail !can_transfer(l, from, to, amount)
{
    if from == to { fail .SameAccount }
    if amount == 0 { fail .ZeroAmount }
    if l.accounts[from].frozen || l.accounts[to].frozen { fail .Frozen }
    if l.accounts[from].balance < amount { fail .Insufficient }
    if l.accounts[to].balance > u64.MAX - amount { fail .Overflow }
}

/// Infallible state transition. Only `from` and `to` change, and the total is conserved.
pub fn apply(inout l: Ledger, from: AccountId, to: AccountId, amount: u64)
    requires can_transfer(l, from, to, amount)
    ensures total(l) == old(total(l))
    ensures l.accounts[from].balance == old(l.accounts[from].balance) - amount
    ensures l.accounts[to].balance == old(l.accounts[to].balance) + amount
    ensures forall i in 0..ACCOUNTS_MAX: i == from || i == to || l.accounts[i] == old(l.accounts[i])
{
    ghost let before = l.accounts
    assert l.accounts[from].balance >= amount       // before the debit: funds present
    l.accounts[from].balance -= amount               // no underflow: from can_transfer
    ghost let mid = l.accounts
    sum_update(before, mid, from, ACCOUNTS_MAX)
    l.accounts[to].balance += amount                 // no overflow: from can_transfer
    sum_update(mid, l.accounts, to, ACCOUNTS_MAX)
    assert l.accounts[to].balance >= amount         // after the credit: credit landed
}

// ---------- capability-scoped shell ----------

pub fn authorize(from: AccountId, to: AccountId, amount: u64) -> Grant ! {Denied} with Auth {
    let nonce = try Auth.approve(from, to, amount)
    Grant { from, to, amount, nonce }
}

/// Spends one grant: validate, then write ahead to the journal, then apply.
/// A failed attempt still burns the grant (nonce reuse is impossible) and leaves `l` untouched.
pub fn execute(inout l: Ledger, take g: Grant) -> Receipt ! ExecErr with Journal, Clock
    ensures total(l) == old(total(l))
    ensures fail l == old(l)
{
    let Grant { from, to, amount, nonce } = g        // consumes the linear grant
    try validate(l, from, to, amount)                // TransferErr ⊆ ExecErr by variant name
    let at_ns = Clock.now_ns()
    try Journal.append(Entry { nonce, from, to, amount, at_ns })
    apply(inout l, from, to, amount)                 // last statement that touches `l`
    Receipt { nonce, at_ns }
}
```

How it verifies:
- **Conservation (Tier 2).** `sum_update` is proved by induction: the recursive lemma call is the induction hypothesis, and `decreases n` justifies it. `apply` then needs only linear arithmetic: `total' = total - amount + amount`.
- **No overflow.** Both machine-arithmetic VCs follow from `can_transfer`, and `requires` brings that into scope.
- **Ledger invariant.** `accounts[i].id == i` is preserved because only `.balance` fields are written. That is a record update, so the frame is automatic.
- **Capability scoping.**
  - Only `execute` can touch `Journal` or `Clock`, and only `authorize` can mint a `Grant`.
  - Neither `validate` nor `apply` can do I/O.
  - Since `l` is never passed to `Journal.append`, its value is untouched there.
- **The DST test in §6.4** exercises `ensures fail l == old(l)` under injected journal faults.

### (c) Bounded binary frame parser

Wire format: `[magic 0xB1][version:4 | flags:4][len_hi][len_lo][payload: len ≤ 1024][checksum: u8]`.

```bl
// frame.bl — zero-copy, bounded, total. Constant shifts and masks keep this in Tier 1 linear arithmetic.

pub let MAGIC: u8 = 0xB1
pub let VERSION: u8 = 1
pub let HEADER_LEN: u32 = 4
pub let PAYLOAD_MAX: u32 = 1024
pub let FRAMES_MAX: u32 = 256

pub enum FrameErr { Truncated, BadMagic, BadVersion, Oversize, BadChecksum }
pub enum StreamErr { Truncated, BadMagic, BadVersion, Oversize, BadChecksum, TooMany }

/// Durable byte range into a caller-owned buffer. A view cannot be stored, so we store this.
pub struct Span { pub lo: u32, pub hi: u32, invariant self.lo <= self.hi }

pub struct Frame {
    pub flags: u8,
    pub body: Span,
    pub next: u32,
    invariant self.body.hi < self.next
    invariant self.body.hi - self.body.lo <= PAYLOAD_MAX
}

pub let NO_FRAME: Frame = Frame { flags: 0, body: Span { lo: 0, hi: 0 }, next: 1 }

pub struct FrameList {
    pub items: [Frame; FRAMES_MAX],
    pub count: u32,
    invariant self.count <= FRAMES_MAX
}

/// 8-bit additive checksum. Pure and total: the loop is bounded by bytes.len.
pub fn checksum(bytes: [u8]) -> u8 {
    var acc: u8 = 0
    for b in bytes {
        acc = acc +% b
    }
    acc
}

fn be16(hi: u8, lo: u8) -> u32
    ensures result <= 65_535
{
    u32(hi) * 256 + u32(lo)
}

/// Parses one frame at `at`. Every failure is named. Never copies the payload.
pub fn parse_frame(src: [u8], at: u32) -> Frame ! FrameErr
    requires at <= src.len
    ensures result.body.lo == at + HEADER_LEN
    ensures result.next <= src.len
    ensures src[result.body.hi] == checksum(src[result.body.lo..result.body.hi])
{
    if src.len - at < HEADER_LEN { fail .Truncated }
    if src[at] != MAGIC { fail .BadMagic }
    let version = src[at + 1] >> 4                   // constant shift: div 16
    if version != VERSION { fail .BadVersion }
    let flags = src[at + 1] & 0x0F                   // low mask: mod 16
    let len = be16(src[at + 2], src[at + 3])
    if len > PAYLOAD_MAX { fail .Oversize }
    let lo = at + HEADER_LEN
    if src.len - lo < len + 1 { fail .Truncated }    // payload plus one checksum byte
    let hi = lo + len
    let body = src[lo..hi]                           // zero-copy scoped view
    if src[hi] != checksum(body) { fail .BadChecksum }
    Frame { flags, body: Span { lo, hi }, next: hi + 1 }
}

/// Parses the whole stream into `out`. Terminates because each frame consumes at least 5 bytes.
/// On failure `out` holds the frames parsed so far (`inout` never rolls back).
pub fn parse_all(src: [u8], inout out: FrameList) ! StreamErr
    ensures forall k in 0..out.count: out.items[k].next <= src.len
{
    out.count = 0
    var pos: u32 = 0
    while pos < src.len bound src.len
        invariant pos <= src.len
        invariant forall k in 0..out.count: out.items[k].next <= pos
        decreases src.len - pos
    {
        if out.count == FRAMES_MAX { fail .TooMany }
        let f = try parse_frame(src, pos)            // FrameErr ⊆ StreamErr by variant name
        assert f.next > pos                          // progress: positive space
        out.items[out.count] = f
        out.count += 1
        pos = f.next
    }
    assert pos == src.len                            // no trailing garbage: negative space
}

/// Consumer: projects each payload without copying it.
pub fn payload_bytes(src: [u8], frames: FrameList) -> u64
    requires forall k in 0..frames.count: frames.items[k].next <= src.len
{
    var total: u64 = 0
    for k in 0..frames.count
        invariant total <= u64(k) * 1024
    {
        let f = frames.items[k]
        let body = src[f.body.lo..f.body.hi]         // view lives for this iteration only
        total += u64(body.len)
    }
    total
}
```

How it verifies (Tier 1, linear arithmetic and arrays only):
- **Header fields.** `>> 4` and `& 0x0F` normalize to `div 16` and `mod 16`, and `be16` multiplies by a literal.
- **Termination.** `decreases src.len - pos` holds with entry measure `src.len ≤ bound src.len`, so the bound is met, and `f.next > pos` gives strict decrease. `f.next > pos` itself follows from the `Frame` invariants plus `body.lo == pos + 4`.
- **Safety VCs.**
  - **Bounds:** `src[hi]` is in range because `src.len - lo ≥ len + 1`.
  - **Overflow:** `payload_bytes` stays within range because `k < 256` and each payload is at most 1024.
  - **View obligations:** `src[f.body.lo..f.body.hi]` is valid from the `Span` invariant (`lo ≤ hi`), `hi < next`, and the `requires`.
- **Checksum.** `checksum` contains a loop, so it is opaque in specs. The `ensures` matches by syntactic congruence.

---

## 9. Toolchain & compile-speed guarantees (summary)

| Command | Does | Budget |
|---|---|---|
| `bl check` | Parse, resolve, type, checked MIR, Tier 0 | <50 ms p95 for an edit to one body; target >200k LOC/s cold |
| `bl build` | Debug build via Cranelift; dictionary-passing generics; all unproved checks kept | Cold 100k LOC in ~475 ms (research 02 budget) |
| `bl build --release` | Optimizing build via LLVM; bounded monomorphization; checks removed only where proved | — |
| `bl verify` | Tiers 1 and 2 in the background; cached by content hash; at most 2 workers; 250 ms interactive deadline per VC | Never blocks `check` or `build` |
| `bl build --verified` | Fails closed on any unproved, unknown or stale obligation; reports `assume` and `@trusted` | — |
| `bl test [--sim]` | Unit tests and DST | — |
| `bl fmt` / `bl audit` / `bl doc --llm` | Canonical format (4-space indent, 100 columns, 70-line function limit); trust inventory; token-dense API and contract summaries | — |

Structural guarantees behind those budgets:
- **One package boundary per directory.** Each directory is one package, and the package graph is an acyclic DAG.
- **Binary summaries.** `.blmeta` has independently hashed sections: signatures, layouts, witnesses, effects and contracts, and optional MIR. Importers decode lazily.
- **No SMT on the compile path.** SMT is never used for type checking or to decide whether code may run.
- **No search anywhere.** No expansion phase, no overloads, no implicit search, and no import cycles.

---

## 10. Open decisions for adjudication

1. **Closures.** v0.1 bans them. Higher-order APIs go through traits and `spawn(fn_item, …)`. Should a non-capturing `fn` type for synchronous callbacks be added?
2. **Same-brand pools.** The brand type prevents mixing pools of different types. Should two pools of the *same* brand be rejected by a package-level lint, or by a runtime pool epoch stored in `Handle`?
3. **Custom derives.** The v0.1 derive set is closed (`Eq Ord Hash Encode Debug`). Should user-defined comptime derives be allowed, given that comptime cannot create types or impls?
4. **`Bag[T]` (multiset) theory.** It is in Tier 2 for v0.1. Promote it to Tier 1 once CVC5 bag decidability and certificates are validated?
5. **Multiple instances of one capability** (`with Clock, Clock`, from research 07). v0.1 allows one instance per trait per scope. Add named instances later?
6. **Strictness of the trailing-comma rule.** Go-style ASI makes `}` followed by a newline inside a `match` require `},`. Should the parser keep requiring the comma, or also accept the newline as an arm separator? The formatter output is canonical either way.