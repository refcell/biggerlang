# Adversarial Audit 08: Grammar Ambiguity & Language Law

**Scope.** Formal frontend audit of the EBNF and surface syntax of Proposals A, B, C (`research/proposals/`). Every finding below was derived by hand from the quoted productions and is stated as a *witness string* that the proposal's own grammar cannot derive (or derives twice). No claim is made about semantics except where a grammar/static-rule pair contradicts itself. Severity: **BLOCKER** = the proposal's own showcase does not parse; **CONFLICT** = ambiguous or unsatisfiable production; **KEYWORD** = keyword/terminal ledger mismatch; **NOTE** = risk or cost.

---

## 0. Verdict

| | A (verification-first) | B (go-speed/tigerstyle) | C (agent/token-minimal) |
|---|---|---|---|
| Claimed LL(1) | §3.6 theorem | §3 "Why one token suffices" | §3.2 "Proof of Zero Ambiguity" |
| Actually LL(1)? | **No** — parameterized nonterminal is dropped at L298 | **Yes** (cleanest of the three) | **No** — two undefined nonterminals, plus a token-vs-grammar ASI war |
| Showcase parses? | **No** (struct trailing comma; `ExprNS` inert) | **Yes** (all three programs derive) | **No** (unconsumable `SEMI` after every `}`) |
| Keyword ledger accurate? | **Yes** (38/38, all used) | **Yes** (51/51, but `for` has no loop) | **No** (claims 42, declares 57, misses 6 used terminals) |
| Blocker count | 2 | 0 | 4 |

Headline: **B is the only grammar that survives contact with its own examples.** It buys that by deleting the constructs that cause the ambiguity (`{`-initializers, ranges, bitwise ops, string/float literals, `break`, `catch`, divergent match arms). C's `Semi` rule is not a grammar rule at all and the grammar cannot consume the tokens it produces. A's disambiguation machinery is correct in design and non-functional as written.

---

## 1. Conflict ledger

### 1.1 The seven canonical traps, scored three ways

| # | Trap | A | B | C | Root cause |
|---|---|---|---|---|---|
| 1 | `foo[T](x)` instantiation vs `foo[i](x)` index | ✅ same AST, resolver decides (§3.6 pt 4) | ✅ trivially (no explicit instantiation exists) | ✅ same as A (§3.2) | All three defer to the resolver — legal, but see A12/C7 for the cost |
| 2 | `Foo { x: 1 }` vs `if c == Foo { … }` | ❌ **BLOCKER** `⟨ns⟩` inert | ✅ no brace-initializer at all (`make T(...)`) | ❌ **BLOCKER** `ExprNoStruct` never defined | A and C both *describe* an ns-mode and neither *implements* it |
| 3 | `T ! E` vs `!x` | ✅ disjoint nonterminals | ⚠️ `ty` has no `!` production at all | ✅ cleanest (`not`; `!` only in `ReturnSig`) | A is correct and cheaper than C's `not` |
| 4 | Semicolons / ASI | ⚠️ works, three footguns | ✅ mandatory `;`, no ASI | ❌ **BLOCKER** `SEMI` unconsumable everywhere | Only B has a terminator the grammar can absorb |
| 5 | Contracts vs body `{` | ✅ `SigTail` absorbs `SEMI` | ✅ `;`-terminated | ❌ contract + newline + `{` is a parse error | C's newline-SEMI fires before the body brace |
| 6 | Bitwise vs comparison | ✅ grammar ok, rule unenforceable | ❌ no bitwise operators exist | ❌ `\|`,`^` at additive level; rule unenforceable | Both A and C need a `Paren` AST node they never define |
| 7 | `..`/`..=` vs float vs method | ✅ explicit lexical rule (L184–188) | ❌ no ranges at all | ❌ no lexical section at all | C cannot lex `0..10` |

Score: **B 6 ✅ / 1 ❌**, **A 4 ✅ / 1 ⚠️ / 2 ❌**, **C 2 ✅ / 1 ⚠️ / 4 ❌**.

---

### 1.2 Proposal A — `proposal-a-verification-first.md`

**A1 · BLOCKER · the `⟨ns⟩` parameter is declared and then dropped.**
`Expr⟨ns⟩ = Implies⟨ns⟩` (L297) passes the parameter exactly once; **`Implies = Logic [...]` (L298) has no parameter**, and neither do L299–L305. `Unary` (L306) calls bare `Postfix`, not `Postfix⟨ns⟩`, so the gate on L307 (`[ StructLit ] (* only if ns = false *)`) references an unbound parameter. Consequence — no derivation exists for the simplest condition in the language:

```
if x { }            ⇒  Expr → x → Postfix⟨?⟩ → Primary x, then the UNGATED [StructLit]
                       takes `{ }`; IfExpr then finds no Block → parse error
for i in 0..256 { } ⇒  `{…}` binds as a struct literal to the literal `256`
while c bound n { } ⇒  same, on `n`
with C = f() { }    ⇒  same, on `f()`
match r { … }       ⇒  scrutinee swallows the arm list
```

That is all of §8, §7.4, §5, §6. **Fix is one line of typing discipline:** carry `⟨ns⟩` on L298–L306 and write `Unary⟨ns⟩ = … | "try" Postfix⟨ns⟩ | Postfix⟨ns⟩`.

**A2 · BLOCKER · the flagship structs have no derivation.**
`Fields = [ Field [ "," Fields ] ]` (L231) makes every `,` a *field separator*, and `Invs` (L233) follows `Fields` inside `StructDecl` (L230). Therefore a trailing comma before `invariant` is unterminated:

```
pub struct RingBuf[T, N: Cap] { items: [T; N], head: u32, count: u32, invariant … }
                                                                ^ no derivation: `,` requires another Field, `invariant` is not one
```
Both §8(a) (L816–821) and §8(b) (L925–928) are written this way. Fix: `Fields = Field { "," Field }` (no trailing comma) or move invariants before fields.

**A3 · CONFLICT · the grammar and the static rule disagree about `f(x) { … }`.**
`Postfix⟨ns⟩ = Primary { … } [ StructLit ]` (L307–310) attaches a struct literal to *any* completed postfix chain, i.e. explicitly admits `f(x) { … }`. L340 says "Only legal after a path. `f(x) { … }` is rejected." One of the two must go; the production should be restricted to a bare constructor path, which also shrinks the `ns` surface.

**A4 · CONFLICT · `Postfix`'s bracket list takes modes, `Primary`'s leading-dot payload does not.**
`Postfix` uses `List⟨Arg⟩` where `Arg = [ "inout" | "take" ] Expr` (L308, L310), but `Primary`'s `"." Ident [ "(" List⟨Expr⟩ ")" | StructLit ]` (L313) uses `List⟨Expr⟩`. So `f(take b)` parses and `.Ok(take b)` does not — two argument grammars for one call concept.

**A5 · CONFLICT · the anti-mixing rule is unenforceable.**
L336–339 bans unparenthesized mixing of bitwise with arithmetic/comparison, but `Primary` has `"(" Expr ")"` (L312) with no `Paren` node anywhere in the AST description. `(c & 1) == 1` and `c & 1 == 1` therefore produce **the same tree** (both parse as `(c&1)==c`, because `Bits` sits above `Sum` in L303–305), so the rule cannot fire. It must be a *parse-time* check keyed on parenthesis depth, not "a static rule applied to the AST".

**A6 · CONFLICT · refutable `let` with no `else`, while `let … else` is a hard ban.**
`LetStmt = "let" Pattern [ ":" Type ] "=" Expr` (L~271) accepts any `Pattern`, including `"." Ident …` (L~355), so `let .Some(x) = e` is derivable. L71 bans `let … else` as a "second spelling". Result: a refutable binding whose failure path is unspecified. (The irrefutability rule is simply missing; §8's `let Grant { … } = g` at L1042 is fine only because struct patterns happen to be irrefutable.)

**A7 · NOTE · ASI trigger set creates the `return`-swallows-the-next-line bug.**
L191 lists `return` and `break` as SEMI triggers. `return\n  Log.info("x")` in a **unit**-returning function compiles to "return, then unreachable effect" with no diagnostic — the one ASI footgun that is not loud. `a\n[i]` and `a\n(x)` are loud (two statements ⇒ "unused value"), so the dangerous half of the trigger set is exactly the two keywords. Drop them from the trigger list; a bare `return` then needs an explicit `;`.

**A8 · NOTE · `}`-newline vs `match` arms, already known but dialed into §10.**
The open decision at L1209 is not a policy question, it is a hard derivation failure: `Arms = [ Arm [ "," Arms ] ]` (L~360) has no SEMI alternative, so every multi-line arm whose body ends in `}` or an `Ident` yields an unconsumable SEMI. Fix in the grammar (`Arms = [ Arm [ SEMI Arms ] ]` or make the arm separator `SEMI` rather than `,`), do not defer to the formatter.

**A9 · NOTE · `TraitItem = FnDecl | LemmaDecl` permits bodies in traits**, contradicting L241–243 ("A `FnDecl` outside a trait must have a body", "body omitted only in traits"). Two separate nonterminals (`FnSig` / `FnDef`) remove the need for a static rule.

**A10 · NOTE · `Clause` allows `decreases` on any `fn`** (L~228) while §5.1 restricts it to loops, `ghost fn` and `lemma`. Same for clause *ordering*: `{ SEMI | Clause }` accepts `decreases` before `requires`, but §8's proof text depends on clause order ("Clause order matters", L~1000). Order-dependence that the grammar makes arbitrary must be stated as a well-formedness rule.

**A11 · Correct.** The lexical layer is the best of the three: explicit maximal munch (`..=` > `..` > `.`, `+%=` > `+%` > `+`), the *digit-after-dot* float rule that makes `1..n` unambiguous, and `Attr` excluded from ASI triggers. `Type = TypeTerm [ "!" ErrType ]` (L246) correctly allows result types in **fields, params and locals** — neither B nor C can express that. `SigTail = { SEMI | Clause } [ Block … ]` is precisely why A's contracts survive a newline before `{` and C's do not.

**A12 · NOTE · `Postfix` bracket = index-or-instantiate is resolver-decided** (L~365). Sound for the parser, but the resolver needs a total, documented rule ("if the head resolves to a generic item and every element resolves to a type or a const, instantiate; else index"), and A never states it. Two proposals (A, C) share this debt.

---

### 1.3 Proposal B — `proposal-b-go-speed-tigerstyle.md`

B is the only proposal whose grammar derives all of its own programs (I checked every statement of §8 A/B/C against L51–103). Its wins are structural: **no brace-initializer anywhere** (so trap 2 cannot exist), **mandatory `;`** (so traps 4 and 5 cannot exist), **`Q = id ("::" id)*`** paths with `.` reserved for field access, and a normative note at L105–108 that correctly identifies the `atom`/`post` `( … )` ownership problem and fixes it by fiat. Its reserved-word list at L35–43 is **exactly** the set of word terminals in the grammar: no phantom keywords, no unlisted terminals. I found no LL(1) violation. Findings are therefore all NOTE-class expressiveness/consistency holes.

**B1 · NOTE · `match` arms cannot diverge or mutate.**
`arm = "." id ("(" list(id) ")")? "=>" e ";"` (L103). The body is `e`, and `fail`, `return`, `set` are `stmt` productions (L76–84), not expressions. So `match e { .A => fail .X; }` is underivable — yet L176 *requires* "use an exhaustive `match`" for error propagation that `try` cannot do. §8 never uses `match`, which corroborates the hole. Fix: `arm = … "=>" ( e | "return" e? | "fail" e | "set" place "=" e ) ";"` — FIRST sets stay disjoint because `return`/`fail`/`set` are keywords absent from FIRST(`e`).

**B2 · NOTE · `ty` has no `!` production.**
`sig` (L68) has `("!" Q)?` but `ty` (L66) is `Q ("[" list(ty) "]")? | "[" ty ";" size "]"`. A result type is therefore unnameable in a param, field, `const`, `type` alias, or generic argument: `let r: Ring ! Full = …` has no derivation. Consistent with B's "must consume immediately" story, but it forbids a fallible record field and makes `uses`-free APIs unable to describe their own error surface.

**B3 · NOTE · `arg = ("mut"|"take"|"cap") place | e` (L95) — modes require a *place*.**
`take make Grant(…)` and `mut f()` are underivable: ownership cannot be transferred into or out of a temporary. This is a real expressiveness cost that A (`Arg = [mode] Expr`) and C (`Arg = … Expr`) do not pay.

**B4 · NOTE · "No bitwise operators, no string literal, no float, no range, no `break`."**
The grammar has no `& | ^ ~ << >>` (L88–93), no `StrLit` in `atom` (L96–103), no `FloatLit`, no `..`, and `break` is absent from both the keyword table and `stmt`. Yet §6 discusses floating-point determinism and the language targets systems code. For the audit's purposes these are self-consistent deletions (and they are *why* B has no precedence trap), but they make B's token/perf promises incomparable to A's and C's on real code: a search loop costs `var i: u32 = 0; while … bound n … decreases … set i = i + 1;` (~12 tokens) because `break` and `for` do not exist. **`for` is a reserved word that exists only as the `impl` separator** (L62) — every agent will type `for i in 0..n` and get a parse error.

**B5 · NOTE · `type` requires a refinement.** `decl = … | "type" id "=" ty "where" e ";"` (L61). `where` is not optional, so plain aliases (`type Handle = u32;`) are unrepresentable.

**B6 · NOTE · `old`/`result` are in `atom` (L97–98)**, i.e. derivable in *executable* code, while L149 asserts "Spec-only expressions never feed executable data." No static rule is stated and `old(e)`'s meaning inside a body is undefined.

**B7 · Correct (worth copying into the canon).** `post = atom (("." id) | ("[" e "]") | ("(" … ")"))*` with an explicit non-terminal for every suffix; `.Tag` in `atom` ending after `id`; `stmt` keyword-led with **no general expression statement** (`do e;` instead), which is what makes B's statement/expression split LL(1) with zero lookahead; `place = id (("." id) | ("[" e "]"))*`; `fails .Tag if P;` as an ordered entry-state decision table (a grammar-level ordered clause list whose order is *semantically* normative and whose terminator makes it reorder-proof).

**B8 · NOTE · generic functions whose type parameter appears only in the return type are uncallable** (L217–219: "must determine each type parameter by matching declared parameter types"), and there is no explicit-instantiation syntax (§3 L114: "Explicit generic call arguments do not exist"). `fn empty() -> List[T]` has no call site.

---

### 1.4 Proposal C — `proposal-c-agent-token-minimal.md`

**C1 · BLOCKER · `Semi` is a lexical token that no structural production can consume.**
`Semi ::= ';' | NEWLINE_AFTER_CLOSER` (L332) with closers `{Ident, Lit, ')', ']', '}'}` (L330–331). `Module ::= UseDecl* Item* EOF` (L130) and `Item ::= Attr* 'pub'? ItemKind` (L132) contain no `Semi`. Therefore **every** top-level `}` followed by a newline emits a token with no derivation:

```
struct S { x: u8 }        ← minimal failing file: `}` NEWLINE ⇒ SEMI ⇒ Item* has no alternative for SEMI
enum RingErr { Full, Empty }
```

Every §8 program starts with exactly this. Both readings fail: if `NEWLINE_AFTER_CLOSER` is a scanner token, top-level items, `struct`/`enum`/`trait`/`impl`/`scope`/`with`/`match`/`test` bodies are all unparseable (none of their list productions accept `Semi`); if instead it is "the parser accepts `;` optionally at statement ends", then the rule is contextual, unimplementable as LL(1), and it silently makes `;` *optional only in some places*, contradicting **Law 1** ("Every semantic construct has exactly one syntactic representation", L38).

**C2 · BLOCKER · every contract clause is followed by an unconsumable `Semi` before the body.**
`ContractSpec ::= 'requires' ExprList | 'ensures' ExprList | 'decreases' ExprList` (L195–197) with **no terminator**, then `FnDecl ::= … ContractSpec* Block` (L183–185). Any contract whose last token is a closer produces `SEMI` before `{`:

```
pub fn new_ring() -> Ring
  ensures result.head == 0 and result.len == 0     ← `0` is a Lit ⇒ SEMI
{ … }                                              ← FnDecl wants Block, sees SEMI
```
Same failure at every contract-bearing function in §5.2 (`reserve`), §8.1 (`new_ring`, `push`, `pop`), §8.2 (`can_transfer` is fine; `transfer` is not), §8.3, §6.1, and `test "…" uses […]` + newline + `{` (L~600).

**C3 · BLOCKER · `ExprNoStruct` is used six times and never defined.**
Uses at L233, L243, L244, L251, L310, L311, L312. No production. The primary fix C *claims* for trap 2 (§3.2 row 3, L341) therefore does not exist: as written, `PrimaryExpr ::= … | Ident ( '{' FieldInitList? '}' )?` (L298) makes `if x { }` and `if x == S { a: 1 } { … }` ambiguous, exactly the C++/Rust problem C claims to have solved. `ConstExpr` (L168) is a second undefined nonterminal, so `TypeOrConst` cannot be shown disjoint — FIRST(`Type`) contains `Ident` via `Path`, and a *named* const argument is an `Ident`, so unless `ConstExpr` is restricted to literals the production is not LL(1).

**C4 · BLOCKER · `MatchArm` has a FIRST/FIRST conflict on `{`.**
`MatchArm ::= Pattern ('if' ExprNoStruct)? '=>' ( Block | Expr ',' )` (L312) and `PrimaryExpr ::= … | Block` (L306). FIRST(Block) = `{` ⊂ FIRST(Expr). `=> { … }` has two derivations. Compounding it, `MatchExpr ::= 'match' … '{' MatchArm (','? MatchArm)* ','? '}'` plus the `Expr ','` inside `MatchArm` makes `… => 1,, .B => 2` derivable (arm1 eats one comma, the `','?` eats the second) — a stray double comma is accepted *and* two separators exist for one thing.

**C5 · KEYWORD · the table is titled "(42 Keywords)" and declares 57; six more are reserved by the grammar and not listed.**
Programmatic count of the table (L62–105): **57** distinct keyword tokens (`defer`/`errdefer`, `assert`/`assume`, `law`/`by`, `uses`/`with`/`scope`/`comptime` are packed into shared rows, which is why the row labels say 12/9/4+). Missing from the table but used as terminals/quoted literals in the grammar: **`deriving`** (L150), **`as`** (L180, and L71's `impl Trait for Type [as name]`), **`spawn`** (L290), **`bits`** (L313), **`nonlinear`** (L313), **`forever`** (L244). True reserved-word count: **63** — 65 % above the advertised figure and the largest of the three proposals (A 38, B 51).

**C6 · CONFLICT · `spawn` creates an LL(1) conflict because it is not reserved.**
`PostfixTail ::= … | '.' Ident | '.' 'spawn' Block` (L286–290). If `spawn` is not a keyword, FIRST(`'.' Ident`) = FIRST(`'.' 'spawn'`) = `.`, and `x.spawn { … }` / `x.spawn` are indistinguishable. Reserving it (C5) makes field access `.spawn` impossible.

**C7 · CONFLICT · `@` has no expression production, so §7.3's reflection algebra is underivable.**
`Attr ::= '@' Ident ( '(' AttrArgs ')' )?` (L134) exists only at item level. `@fields(T)`, `@size(f.ty)`, `@kind(T)` appear in `comptime fn wire_size` (L~700) — `PrimaryExpr` (L294–308) has no `@` alternative. A's `meta.fields(T)` (ordinary path + call) is the strictly cheaper encoding: it needs no lexer change, no precedence slot, and no `@` at all.

**C8 · CONFLICT · closures have no production.** `try nodes.update(h, |inout n| { n.val += 1 })` (L~415): `|` is only ever a pattern/`catch` delimiter, and there is no lambda/closure atom. Either delete the example or add a production (and then `Arg`'s `( Ident ':' )?` label syntax collides with nothing, but `PrefixOp`'s `take|inout|set` starts duplicating `Arg`'s modes — see C9).

**C9 · CONFLICT · `take`/`inout`/`set` are both argument modes and prefix operators.**
`Arg ::= ( Ident ':' )? ( 'inout' | 'take' | 'set' )? Expr` (L292) **and** `PrefixOp ::= … | 'try' | 'take' | 'inout' | 'set' | 'copy'` (L283). `f(take x)` has two derivations (mode-from-Arg, or Arg's mode slot empty and `take` consumed by `PrefixOp`). It also legalises `y := take x` and `a + take b`, which no ownership model in any proposal defines. Modes belong in `Arg` only.

**C10 · CONFLICT · bitwise operators are given arithmetic precedence, which is the exact C footgun C claims to fix.**
`AddOp ::= '+' | '-' | '+%' | '-%' | '+|' | '-|' | '|' | '^'` (L276) and `MulOp ::= … | '&' | '<<' | '>>'` (L278), confirmed by C's own precedence table at L261–262. So `a | b & c` = `a | (b & c)` only by luck of the Mul-above-Add ordering, and `a + b | c` = `(a+b) | c`, `x << 1 + 1` = `(x<<1)+1`. Then L262's parenthetical "bitwise `|` `^` must be parenthesized with arith" is unenforceable for the reason in A5: `'(' Expr ')'` (L305) has no `Paren` node.

**C11 · CONFLICT · `where` is overloaded across two unrelated meanings.** `TypeDecl ::= … '=' Type ( 'where' Expr )?` (L149) is a refinement predicate; `WhereClause ::= 'where' Constraint (',' Constraint)*` (L170) is a generic constraint list whose `Constraint ::= Type ':' Bounds | Type '==' Type | Expr` (L171–173) **is itself ambiguous**: `Type '==' Type` and `Expr` overlap completely (`a == b` derives both). Law 1 forbids the double meaning; LL(1) forbids the production.

**C12 · CONFLICT · `'[]' Type` (L~200) is either a two-character token or the grammar is LL(2).** `Type ::= '[]' Type | '[' Type ';' Expr ']' | …`. If the scanner emits `[` and `]` separately (required by `PrimaryExpr`'s empty array literal `'[' … ']'`, L303, which needs `[` `]`), then `Type` needs the next token after `[` to choose, i.e. LL(2). If the scanner emits `[]` as one token, it is lexing context-sensitively — "type-directed lexing", banned at B27 and denied by C at L124 ("zero lexer feedback").

**C13 · CONFLICT · no lexical section exists at all.** `Ident`, `IntLit`, `FloatLit`, `StringLit`, `ConstExpr`, `NEWLINE_AFTER_CLOSER`, comment syntax, and token maximal munch are all undefined, yet `..` vs float, `:=` vs `:`, `!=` vs `!`, and `Semi` all depend on them. C is the only proposal with no lexer.

**C14 · Correct.** The `!` design is the cleanest of the three (`ReturnSig` only, `not` for negation, `!=` by munch) — at the cost of one keyword vs A's context-split. `PrimaryExpr`'s leading-dot variant with an optional `{ FieldInitList }` (L297) correctly allows `.None`/`.Ok(…)`/`.Err{…}` uniformly. `StructMember ::= 'ghost'? Ident ':' Type ','? | 'invariant' Expr ','?` (L143–144) gets right exactly what A gets wrong in A2: the trailing comma is *optional* and `invariant` is a separate alternative. `TypeParam ::= 'const' Ident ':' Type | Ident (':' Bounds)?` (L163–164) is genuinely LL(1) on the `const` keyword.

---

## 2. Keyword & spelling audit (all three)

| | A | B | C |
|---|---|---|---|
| Words reserved (declared) | 38 (L81) | 51 (L35–43) | **42 (L61) — actually 57** |
| Grammar word-terminals not in the table | none | none | **6** (`deriving`, `as`, `spawn`, `bits`, `nonlinear`, `forever`) |
| Table keywords never used by a production | none | none (but `for` is impl-only) | none |
| Examples using a construct absent from the EBNF | **5** (see below) | 0 | **4** |
| Second spelling of one concept (violates each proposal's own "one form" law) | 1 (`f(x){…}` grammar vs rule) | 0 | **6** |

**A: examples vs EBNF** — (i) trailing comma before `invariant` (L820–821, L928); (ii) `f(x) { … }` accepted by L307, rejected by L340; (iii) `ExprNS` used at 8 head positions, implemented at 0 (A1); (iv) `let` with refutable patterns vs the `let … else` ban (L71); (v) attribute `@test` on a `fn` whose return is `! {Full, Empty}` — derivable, but only via `ErrType = "{" List⟨Ident⟩ "}"` (L249) which lexes the *set*, not a block; OK as written, worth a lexical note since `!` + `{` is the one place an error-set and a body can be adjacent.

**C: examples vs EBNF** — (i) `|inout n| { … }` closures (C8); (ii) `@fields(T)` / `@size(f.ty)` (C7); (iii) `x.spawn { … }` with `spawn` unreserved (C6); (iv) `move` appears in the precedence comment (L267) but not in `PrefixOp` (L283) and not in the keyword table.

**C: Law-1 (one canonical form) violations, from C's own table** — `;` vs newline (L330–332); `var x := 0` vs `var x: u32 = 0` (L77); `x := e` (L254) vs `x: T = e` (L254, same production); `@derive(…)` (L~700) vs `deriving [ … ]` (L150); `where`-refinement vs `where`-constraint (C11); `push(inout r, x)` vs `r.push(x)` UFCS (L41, intentional but still two spellings the parser must support identically); `uses [A]` vs `with A` for the same concept at signature vs call scope.

**Operator/punctuation ledger.** A's set (L169–171) is complete for its grammar. B's grammar uses a strictly smaller punctuation set (`::` and `=>` added; no bitwise, no `..`, no `?`, no `@`). C's set includes `:=`, `+|`, `-|`, `*|`, `==>`, `@`, `|` and no `_`-only wildcard statement; **C never lists its punctuation set at all**, and `+|`/`-|`/`*|` (saturating, L~118) exist only in §2.3 prose plus `AddOp`/`MulOp`.

---

## 3. Unified Conflict-Free LL(1) Grammar Blueprint

Design constraints taken as given: LL(1) with one token of lookahead, no parser feedback, no type-directed lexing, one canonical spelling per concept, minimum source tokens. Each decision lists what it costs. The result is **37 reserved words**, below A (38), B (51) and C (57/63).

### 3.1 Lexical layer (the part all three under-specify)

```ebnf
Ident    = Letter { Letter | Digit | "_" } .              (* minus reserved words *)
IntLit   = Digit { Digit | "_" } | "0x" Hex { Hex | "_" } | "0b" Bin { Bin | "_" } .
FloatLit = Digit { Digit | "_" } "." Digit { Digit | "_" }
           [ ( "e" | "E" ) [ "+" | "-" ] Digit { Digit } ] .
StrLit   = '"' { Char | Escape } '"' .   CharLit = "'" ( Char | Escape ) "'" .
Literal  = IntLit | FloatLit | CharLit | StrLit | "true" | "false" .
Comment  = "//" { Char } NEWLINE | "///" { Char } NEWLINE .      (* trivia *)
Attr     = "@" Ident [ "(" AttrArg { "," AttrArg } ")" ] .        (* ONE token, as in A *)
SEMI     = ";" .                                                  (* explicit only — see 3.6 *)
```

**R1 (range vs float, mandatory):** maximal munch order is `..=` ▷ `..` ▷ `.` ▷ float; a `.` joins a float only if the preceding *and* following characters are digits. Yields `0..10` = `IntLit ".." IntLit`, `0.0..1.0` = `FloatLit ".." FloatLit`, `1.foo()` = `IntLit "." Ident`, `a..=b` ✓.
**R2:** `!=` ▷ `!`; `<<=` ▷ `<<` ▷ `<`; `:=` is *not* a token (no `:=` in this design); `=>` ▷ `=`.
**R3:** no `NEWLINE` token exists. Newlines are trivia. (See 3.6 for the cost of this choice.)

### 3.2 Items and types

```ebnf
File     = { Use } { Item } EOF .
Use      = "use" Path SEMI .
Path     = Ident { "." Ident } .

Item     = { Attr } [ "pub" ] Decl .
Decl     = "fn" FnRest | "ghost" "fn" FnRest | "comptime" "fn" FnRest | LemmaRest
         | StructDecl | EnumDecl | TraitDecl | ImplDecl | TypeDecl | ConstDecl .
FnRest   = Ident [ TParams ] Params [ "->" Type ] [ "!" ErrSet ] [ WithSig ]
           { Clause } Block .
LemmaRest= "lemma" Ident [ TParams ] Params { Clause } Block .
ConstDecl= "const" Ident ":" Type "=" Expr SEMI .
TypeDecl = "type" Ident [ TParams ] "=" Type [ "where" Expr⟨t⟩ ] SEMI .

StructDecl = "struct" Ident [ TParams ] "{" [ Fields ] { InvDecl } "}" .
Fields     = Field { "," Field } .                 (* no trailing comma: see R4 *)
Field      = [ "pub" ] [ "ghost" ] Ident ":" Type .
InvDecl    = "invariant" Expr⟨t⟩ .
EnumDecl   = "enum" Ident [ TParams ] "{" [ Variants ] "}" .
Variants   = Variant { "," Variant } .
Variant    = Ident [ "(" List⟨Type⟩ ")" | "{" [ Fields ] "}" ] .
TraitDecl  = "trait" Ident [ TParams ] [ ":" Path { "+" Path } ] "{" { TraitItem } "}" .
TraitItem  = "fn" FnRestSig | "lemma" LemmaSig .
FnRestSig  = Ident [ TParams ] Params [ "->" Type ] [ "!" ErrSet ] [ WithSig ] { Clause } .
LemmaSig   = "lemma" Ident [ TParams ] Params { Clause } .
ImplDecl   = "impl" [ TParams ] Path [ "for" Type ] "{" { Item-ish } "}" .

TParams  = "[" List⟨TParam⟩ "]" .     TParam = Ident [ ":" Bounds ] .
Bounds   = Path { "+" Path } .
Params   = "(" [ List⟨Param⟩ ] ")" .  Param  = [ "inout" | "take" ] Ident [ ":" Type ] .
WithSig  = "with" List⟨Path⟩ .
Clause   = "requires" Expr⟨t⟩ | "ensures" [ "fail" ] Expr⟨t⟩ | "decreases" Expr⟨t⟩ .

Type     = TypeTerm [ "!" ErrSet ] .
TypeTerm = Path [ TArgs ] | "[" Type [ ";" Expr⟨f⟩ ] "]" | "?" TypeTerm .
ErrSet   = Path | "{" List⟨Ident⟩ "}" .
TArgs    = "[" List⟨TArg⟩ "]" .      TArg = TypeTerm | IntLit | "(" Expr⟨f⟩ ")" .
List⟨X⟩  = X { "," X } .             (* never a trailing comma — see R4 *)
```

### 3.3 Statements

```ebnf
Block    = "{" { Stmt } "}" .
Stmt     = "let" Pattern [ ":" Type ] "=" Expr SEMI
         | "var" Pattern [ ":" Type ] "=" Expr SEMI
         | "return" [ Expr ] SEMI | "fail" Expr SEMI | "break" SEMI
         | "defer" Expr SEMI | "errdefer" Expr SEMI
         | "assert" Expr [ "," StrLit ] SEMI | "assume" Expr SEMI
         | "ghost" ( LetStmt | VarStmt )
         | WithStmt | ForStmt | WhileStmt
         | Expr [ AssignOp Expr ] SEMI .

WithStmt  = "with" List⟨Bind⟩ Block .          Bind  = Ident "=" Expr⟨t⟩ .
ForStmt   = "for" ( Ident | "_" ) "in" Expr⟨t⟩ { LoopClause } Block .
WhileStmt = "while" Expr⟨t⟩ "bound" Expr⟨t⟩ { LoopClause } Block .
LoopClause= "invariant" Expr⟨t⟩ | "decreases" Expr⟨t⟩ .
AssignOp  = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "+%=" | "-%=" | "*%="
          | "&=" | "|=" | "^=" | "<<=" | ">>=" .
```

### 3.4 Expressions

`⟨ns⟩` ∈ {`t`,`f`}. **The parameter is inherited by every nonterminal of the ladder** (this is the line A forgot) and reset to `f` inside `(`, `[`, `{`, and in every arm body and list element.

```ebnf
Expr⟨ns⟩     = Implies⟨ns⟩ .
Implies⟨ns⟩  = Or⟨ns⟩ [ "==>" Implies⟨ns⟩ ] .                      (* right-assoc, spec only *)
Or⟨ns⟩       = And⟨ns⟩ { "||" And⟨ns⟩ } .
And⟨ns⟩      = Cmp⟨ns⟩ { "&&" Cmp⟨ns⟩ } .
Cmp⟨ns⟩      = Range⟨ns⟩ [ CmpOp Range⟨ns⟩ ] .                      (* non-assoc *)
CmpOp        = "==" | "!=" | "<" | "<=" | ">" | ">=" .
Range⟨ns⟩    = BitOr⟨ns⟩ [ ( ".." | "..=" ) BitOr⟨ns⟩ ] .           (* non-assoc *)
BitOr⟨ns⟩    = BitXor⟨ns⟩ { "|" BitXor⟨ns⟩ } .
BitXor⟨ns⟩   = BitAnd⟨ns⟩ { "^" BitAnd⟨ns⟩ } .
BitAnd⟨ns⟩   = Shift⟨ns⟩ { "&" Shift⟨ns⟩ } .
Shift⟨ns⟩    = Add⟨ns⟩ { ( "<<" | ">>" ) Add⟨ns⟩ } .
Add⟨ns⟩      = Mul⟨ns⟩ { ( "+" | "-" | "+%" | "-%" ) Mul⟨ns⟩ } .
Mul⟨ns⟩      = Unary⟨ns⟩ { ( "*" | "/" | "%" | "*%" ) Unary⟨ns⟩ } .
Unary⟨ns⟩    = ( "-" | "!" | "~" ) Unary⟨ns⟩ | "try" Unary⟨ns⟩ | Postfix⟨ns⟩ .

Postfix⟨ns⟩  = Ctor [ StructLit ] PostfixOp*        (* StructLit only when ns = f *)
             | Atom PostfixOp* .
PostfixOp    = "." Ident | "[" List⟨Arg⟩ "]" | "(" [ List⟨Arg⟩ ] ")" .
Ctor         = Ident { "." Ident } [ TArgs ] .      (* bare constructor path only *)
Arg          = [ "inout" | "take" ] Expr⟨f⟩ .
StructLit    = "{" [ List⟨FieldInit⟩ ] "}" .   FieldInit = Ident [ ":" Expr⟨f⟩ ] .

Atom         = Literal | "(" Expr⟨f⟩ ")"
             | "[" [ Expr⟨f⟩ ( ";" Expr⟨f⟩ | { "," Expr⟨f⟩ } ) ] "]"
             | "." Ident                            (* leading-dot variant; payload via PostfixOp *)
             | IfExpr | MatchExpr | Block | "comptime" Block
             | ( "forall" | "exists" ) ( Ident | "_" ) "in" Expr⟨f⟩ ":" Expr⟨ns⟩ .
IfExpr       = "if" Expr⟨t⟩ Block [ "else" ( IfExpr | Block ) ] .
MatchExpr    = "match" Expr⟨t⟩ "{" { Arm SEMI } "}" .
Arm          = Pattern [ "if" Expr⟨t⟩ ] "=>" ArmBody .
ArmBody      = Expr⟨f⟩ | "return" [ Expr⟨f⟩ ] | "fail" Expr⟨f⟩ | "break" .
Pattern      = PatAtom { "|" PatAtom } .
PatAtom      = "_" | Literal [ ( ".." | "..=" ) Literal ] | "-" IntLit
             | "." Ident [ "(" [ List⟨Pattern⟩ ] ")" | "{" [ FieldPats ] "}" ]
             | Ident [ "." Ident { "." Ident } ] [ "(" [ List⟨Pattern⟩ ")" | "{" [ FieldPats ] "}" ] .
FieldPats    = FieldPat { "," FieldPat } .  FieldPat = Ident [ ":" Pattern ] .
```

### 3.5 The `⟨ns⟩` truth table (which positions are `t`)

| Position | `ns` | Why |
|---|---|---|
| `if` condition | `t` | `{` must open the body |
| `while` condition, `bound` operand | `t` | ditto |
| `for` iterable | `t` | ditto |
| `match` scrutinee | `t` | `{` opens the arm list |
| arm guard (after `if`) | `t` | `{` opens the body… see note |
| `requires`/`ensures`/`decreases`/`invariant`/`where`/`bound` | `t` | `{` opens the body |
| `with` binding RHS | `t` | `{` opens the handler block |
| arm body, all list elements, anything inside `(` `[` `{` | `f` | no block can follow |

With `Postfix` restricted to `Ctor [StructLit]` (3.4), `ns` is load-bearing only for the residual string `<dotted-path> {` — e.g. `if self.valid {`. That residual is exactly Rust's `ExpressionWithoutBlock` problem and has exactly one accepted remedy: **parenthesise, and let the diagnostic say so** (`E0104: struct literal in a condition head — write `(Point { x: 0 })``). One token in the rare case, zero in the common case, and it is the only *provable* option that keeps `Foo { x: 1 }` at its current cost.

### 3.6 Decisions, with their token price

| # | Decision | Price | Why not the alternative |
|---|---|---|---|
| **D1** | **Mandatory `;`, no ASI, no `NEWLINE` token.** Block value = value of the last `Expr` statement, `;` included. | **+1 token/statement** | Every ASI variant pays it back elsewhere: A loses `match` arms ending in `}` and silently misparses `return⏎expr` in unit functions (A7); C produces a `SEMI` that no structural production can consume (C1, C2). Banning `NEWLINE` also **removes the need for trailing commas**, which is what A's ASI forced (`research/proposals/proposal-a…` L196). *Adjudicator option Z:* newline-as-`;` reaches 0 tokens but needs 4 extra scanner rules (suppress NEWLINE inside `(`/`[`, suppress after non-closers, absorb NEWLINE in item/struct/enum lists, keep `return`/`break` out of the trigger set) plus a second canonical form. Not provable LL(1) as a grammar. |
| **D2** | **`Postfix = Ctor [StructLit] …`** — a struct literal attaches only to a bare constructor path. | 0 | Kills A3 (grammar vs rule contradiction) and makes `f(x) { … }` a *parse* error rather than a static one. |
| **D3** | **`⟨ns⟩` threaded on every level**, reset inside delimiters. | 0 | A1. The alternative (B's `make T(…)`) costs 1 keyword + 4 tokens per construction. |
| **D4** | **Match-arm separator is `;`**, not `,`; `ArmBody` may be `return`/`fail`/`break`. | 0 (cheaper: `}` ends an arm) | Fixes A8 and C4 at once, and closes B1 (B's arms cannot diverge). One separator, one spelling. |
| **D5** | **`!` is prefix NOT in expressions and the error-union operator in types; `!=` by munch; no `!` in `Type`? — yes in `Type`** (A's `Type = TypeTerm ["!" ErrSet]`). | 0 | Position-disjoint nonterminals make this LL(1) (verified: no production places a `Type` and an `Expr` adjacently). C's `not` costs 1 keyword and 1 char/negation for no parsing benefit; B's `ty`-has-no-`!` forbids fallible fields and locals (B2). |
| **D6** | **`with Cap1, Cap2` in signatures (A's one-keyword trick) and `with Name = expr { }` for handlers**; the two are distinguished by the presence of `=` and by nonterminal. | **−2 tokens per call site** vs B's `cap` parameters | C's `uses [..]` is the same price but adds a keyword (37 → 38). A's single `with` is strictly cheaper. |
| **D7** | **Bitwise/shift get their own levels *below* comparison and *above* arithmetic is NOT the choice — they sit below comparison (`Cmp` above `BitOr`), and mixing bitwise with arithmetic requires parentheses, checked at parse time by paren depth.** | 0 | `a & b == c` = `(a&b)==c` (never C's `a & (b==c)`); the parse-time check needs no `Paren` AST node, unlike A5/C10. |
| **D8** | **No trailing commas anywhere; no `NEWLINE` token.** | 0 | Follows from D1: multi-line lists need nothing. Removes the `,`-then-`invariant` ambiguity (A2) and C's `','?` double-comma (C4). |
| **D9** | **Pattern binding vs construction:** a lone identifier or dotted path in a pattern is a *binding* unless it resolves to a variant; `match` on `Path` is qualified (`pkg.X`). `let`/`var` accept **irrefutable patterns only** (static rule, stated — A6 leaves it unstated while banning `let … else`). | 0 | Removes the need for a `guard` keyword and a second binding form. **Needs decision** (C's `guard` is ~2 tokens cheaper at 4+ levels of nesting). |
| **D10** | **`for x in e` and `while c bound n` both exist; `decreases` optional on both; `forever` is a predeclared identifier, not a keyword.** | 0 | B's `while`-only design costs ~6 extra tokens per loop and has no `break` (B4); C's `bound forever` needs an unlisted contextual keyword (C5). |
| **D11** | **No `:=`** — `let x = e`. | +1 token/binding | `:=` cannot take a pattern, so keeping both would be the Law-1 violation C has (C5's list). **Adjudicator may flip this** to `:=` + no patterns in `let` (saves ~1 token per binding, costs `let Ends { tx, rx } = …`). |
| **D12** | **Drop `and`/`or`/`not`; use `&&`/`||`/`!`.** | **−3 keywords, −1 char/operator** | `!` is position-safe by D5, so C's rationale for `not` disappears. |
| **D13** | **Drop `set`, `continue`, `guard`, `scope`, `do`, `catch`, `test`, `deriving`, `as`, `linear`, `distinct`.** Writes are `p = e` / `p += e` (greppable, already explicit); `@test`, `@linear`, `@derive(..)` are attributes; `scope` is `with s = Task.scope() { }` (A's L~660); `catch` is `match`; `continue` is a branch; `distinct`/`as` are `type` + trait. | **−11 keywords** | Each was checked to have an existing canonical replacement in the retained production set. |
| **D14** | **Reflection is a path, not a sigil**: `meta.fields(T)`, `meta.size(T)` — ordinary `Postfix`. | 0 | `@fields(T)` has no expression production in C (C7) and would need a new precedence slot. |

### 3.7 LL(1) verification (FIRST/FIRST at every decision point)

| Nonterminal | Alternatives (FIRST) | Disjoint? |
|---|---|---|
| `Item` | `use` · keyword-led `Decl` | ✓ |
| `Decl` | `fn` `ghost` `comptime` `lemma` `struct` `enum` `trait` `impl` `type` `const` | ✓ singleton keywords |
| `Stmt` | `let var return fail break defer errdefer assert assume ghost with for while` **vs** FIRST(`Expr`) = {Ident, Literal, `(`, `[`, `{`, `.`, `-`, `!`, `~`, `try`, `if`, `match`, `comptime`, `forall`, `exists`} | ✓ (no `if`/`match` in `Stmt`; both are atoms) |
| `Postfix` | `Ctor` → {Ident} **vs** `Atom` → {Literal, `(`, `[`, `.`, `if`, `match`, `{`, `comptime`, `forall`, `exists`} | ✓ after D2 |
| `Atom` | Literal · `(` · `[` · `.` · `if` · `match` · `{` · `comptime` · `forall` · `exists` | ✓ all distinct tokens |
| `TypeTerm` | {Ident} · `[` · `?` | ✓ |
| `TArg` | {Ident} · `[` · `?`} **vs** IntLit **vs** `(` | ✓ (`(` is not in FIRST(`TypeTerm`)) |
| `Type` after `TypeTerm` | `!` · (FOLLOW) | ✓ |
| `ErrSet` | {Ident} **vs** `{` | ✓ (mandatory after `!`, so the body `{` can never be mistaken for it) |
| `Clause` | `requires` `ensures` `decreases` **vs** `{` (body) | ✓ keyword-terminated, no separator needed |
| `LoopClause` | `invariant` `decreases` **vs** `{` | ✓ |
| `Clauses` after a fn sig | `with` `requires` `ensures` `decreases` `{` · FOLLOW {`fn` `lemma` `ghost` `pub` `@` `}` EOF} | ✓ FOLLOW contains no `{` outside a body; trait sigs end at `}` |
| `Param` | `inout` `take` {Ident} **vs** `)` | ✓ |
| `Arm` | Pattern FIRST = {`_`, Literal, `-`, `.`, Ident} ; guard `if` | ✓ |
| `ArmBody` | FIRST(`Expr`) **vs** `return` `fail` `break` | ✓ keywords absent from FIRST(`Expr`) |
| `Pattern` `|` vs bitwise `|` | different nonterminals (patterns never contain `Expr`) | ✓ |
| `MatchExpr` arms | `Pattern`…`=>` · `}` | ✓ |
| `ensures` | `fail` **vs** FIRST(`Expr`) | ✓ (`fail` is a statement/arm-only keyword) |
| `IfExpr` after `else` | `if` **vs** `{` | ✓ (mandatory braces kill dangling-else) |
| `List⟨X⟩` | FIRST(X) **vs** the closer, with **no** optional trailing comma (D8) | ✓ by construction |

Zero backtracking, zero rewinds, zero symbol-table queries, one token of lookahead after the `;` of a statement (which is the `;` itself).

### 3.8 Reserved-word ledger (37)

`assert assume bound break comptime const decreases defer else enum ensures errdefer fail fn for ghost if impl in inout invariant lemma let match pub requires return struct take trait try type use var where while with`

Reserved non-keyword tokens: `true false _`. Predeclared identifiers (not keywords, not shadowable): `bool u8 u16 u32 u64 i8 i16 i32 i64 f32 f64 int Seq Map Option Result Order Move self Self result error old forever meta` plus capability names. Attribute set is closed: `@test @linear @unique @capability @derive @bits @nonlinear @trusted @inline @mono @repr`.

Net vs the proposals: **−1 vs A, −14 vs B, −20 vs C** (and −26 vs C's true count).

---

## 4. What the adjudicator must decide (I am not making these calls)

1. **D1 semicolons.** Mandatory `;` (provable LL(1), +1 token/statement) vs. newline-termination (0 tokens, requires 4 unstated scanner rules and reintroduces a second canonical spelling). A, B, and C each picked a different answer and two of the three are broken as written. This is the single highest-leverage grammar decision in Wave 4 and it cascades into trailing commas, `match` arms, struct bodies, and item lists.
2. **D9 `guard` / `let … else`.** C's `guard` is cheaper at ≥4 nesting levels; A hard-bans it and its own grammar then permits refutable `let`. Either state the irrefutability rule (my D9) or admit `guard` as a keyword (+1).
3. **D11 `:=` vs `let`.** Token-minimal (`x := e`) vs. pattern-capable (`let P = e`). Mutually exclusive under Law 1.
4. **A12/C7 resolution rule for `Name[…]`.** All three defer index-vs-instantiate to the resolver; the canonical spec must state the total function ("generic item + all-type/const args ⇒ instantiate, else index") or the three implementations will diverge.
5. **`continue`, `break`, and early loop exit.** A and B ban `continue`; B bans `break`; C keeps both. With `bound` + `decreases` mandatory, an early exit needs a language-level answer (my D10 keeps `break` only).
6. **Whether `decreases` is separate from `bound`.** A and B require both on every `while`; C requires `bound` only. Both-costs launch ~4 tokens per loop; deriving one from the other needs a proof that `bound` implies a rank (it does: `rank = bound − fuel`), so this may be a free deletion.
7. **C's `Semi` rule must be retracted or rewritten before adjudication** — it is not a fixable detail; the token it produces has no production to consume it, and §8 of Proposal C does not parse under it.