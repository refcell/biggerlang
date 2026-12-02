# Research 08: Comptime, Generics & Traits

## Why proc macros are banned

A Rust procedural macro is `TokenStream -> TokenStream` in a crate built with `proc-macro = true`. That crate is codegen'd to a **host** dylib, `dlopen`ed into the compiler, and run unsandboxed before the consumer crate can finish parsing. Three effects follow directly.

**Builds.** Normal crates pipeline on metadata. A proc-macro crate cannot: dependents wait for host codegen and link, including `check`, including cross builds. The macro then parses tokens through `syn` / `quote` / `proc-macro2` (tens of thousands of host lines) and emits a second program that is parsed, resolved, type-checked, and monomorphized again. Clean builds pay the macro compiler. Incremental builds pay the expanded tree.

**Agents and LSP.** The text the agent reads is not the program. Spans exist only if the macro copied them. A half-typed buffer makes the parser abort, so the item vanishes from the language server. Completion inside a derive means executing untrusted host code. Rename and go-to-def are guesses about tokens that are not in the file.

**Proofs.** Verus, Creusot, Prusti, Aeneas, and Kani see post-expansion IR. A spec written on the surface does not denote the AST that is proved. The macro is an arbitrary host program: clock, filesystem, or a cfg flag can emit different code under verification than in production, so every macro crate sits in the trusted base. Rust verifiers paper over missing syntax by *being* macros (`verus!`, `#[requires]`), which drops formatting, IDE, and a stable spec tree. Declarative `macro_rules` derives only shrink token rewriting. They are not a substitute.

## Typed comptime, checked before instantiation

Zig has the right surface and the wrong judgment. `type` is a compile-time value, generic containers are functions, calls are memoized, `@typeInfo` walks a closed layout algebra, and the evaluator is hermetic (no I/O, no FFI, branch quota). But a body is semantically analyzed only for concrete arguments. An untaken `if (T == u32)` arm is not checked. `anytype` fails inside the callee, not at the call. The language server cannot complete on an unbounded parameter. `@Type` reifies fields, not method sets, so "derives" still want a side channel. C++ templates are the same disease with worse diagnostics: concepts reject bad *arguments*, but two-phase lookup still type-checks the body at instantiation. Nim generics and structural `concept`s are instantiation-checked too, and open symbols resolve in the instantiation scope, so one generic text means different programs at different calls.

Rust, Swift, Go, and Mojo check the body **once**, against the bounds. A bad type fails at the call ("`Point` is not `Ord`"). BiggerLang takes Zig's evaluator and Rust's judgment. Mojo's split (parameters in `[]`, arguments in `()`, nominal bounds, body checked at the definition, specialization only in the backend) is the shape. Mojo stops at signatures and `comptime assert`. Laws have to go further (next section).

Rules:

- A `comptime` function is type-checked before any call. A type parameter is usable only through its bounds and through a closed kind algebra.
- `match @kind(T)` refines. The `Int` arm sees an integer; the `Struct` arm sees fields; the bound's kinds must be covered. Every arm is checked at the definition. Untaken arms are not a back door for latent errors.
- Evaluation is pure, deterministic, step-limited, memoized on `(fn, type args, value args)`. It returns values and types, never tokens. `@struct` / `@enum` / `@fn` re-enter the type checker.
- Failures are typed (`Option` / a missed bound) and reported at the source call, not in an expansion stack.

That is what makes errors cheap (one body, not N cascades), completions real (the bound is the API), and a proof of the body a proof of every instantiation. Parametricity is the side condition: call-site name lookup or methods outside the bound make definition-site proofs unsound and force per-instantiation checking.

## Static traits, brackets, coherence, specialization

**Why not `<T>`.** `f(a<b, c>(d))` is not context-free. It is either a generic call or two comparisons. C++ asks the symbol table (and `template` in dependent positions). Rust keeps `<` as less-than in expression position and spells instantiation `::<T>` (turbofish). Nested `Vec<Vec<T>>` also collides with `>>`. One token of lookahead cannot commit on `<`. Swift ducks the call-site form by forbidding explicit function specialization.

`]` is not an operator. `[` always opens a group, so the bracket spine is LL(1): no symbol table, no `>>` split. Go and Mojo already parse this way. Go's leftover ambiguity is semantic. `f[x](y)` is one postfix bracket list; the type checker decides whether `x` is a type (instantiate) or a value (index). That decision does not feed the parser. BiggerLang copies it and has no turbofish. `<` is only comparison.

Bounds live in the same list: `[T: Ord + Hash, const N: uint]`. Inside a type-parameter nonterminal, `:` starts bounds, `+` conjoins them, `,` separates parameters, `]` closes. That nonterminal is entered after `fn` / `struct` / `enum` / `trait` / `impl` / `type`, or in type position (`Vec[i32]`). Expression position uses the same postfix brackets; a mixed type/value list is a type error, not a parse error. Value parameters require the `const` keyword so `[N: uint]` is not a type parameter whose bound is `uint`. `where` holds associated-type constraints that do not fit the bracket (`where I.Item: Eq`).

**Traits.** Nominal, not Go's implicit method sets (those make coherence "whatever methods happen to be in scope"). Methods, associated types, supertraits, default methods, laws. An associated type is a functional dependency: `Iterator::Item` is unique per `Self`, which is what `for` and `collect` need. Multi-impl relations (`From[U]`) are type parameters of the trait. The body of a generic may call only what the bounds name. `dyn Trait` is opt-in dynamic dispatch, not the default.

**Coherence without orphan rules.** Rust allows `impl Trait for Type` only when the trait or the type is local, so `Hash` is globally unique and a later upstream impl cannot collide under separate compilation. The bill is newtypes and impls that cannot sit next to the use. Swift allows retroactive conformances and then fights duplicate protocol-witness tables (`@retroactive` in Swift 6). BiggerLang uses local coherence:

- A **canonical** impl of a coherence-sensitive trait (`Eq`, `Ord`, `Hash`, `Encode`) is sealed to the module that defines the type (or the trait, for foreign primitives) and is imported with the type. Implicit search sees at most that one.
- Every other impl is **named** and never selected implicitly: `sort[Point, lex](xs)`. A future upstream canonical impl does not collide with it.
- Two visible canonical impls are a use-site error that names both. There is no crate-graph orphan walk.

**Bounded specialization.** Rust specialization is unstable because overlap meets lifetimes and coherence (the "always applicable" hole). An override is legal only when both impls are in the same module, the bounds form a strict lattice (`T: Ord + Copy` refines `T: Ord`; incomparable bounds error), lifetimes are not keys, and the override's spec refines the general spec. Callers proved against the general contract stay valid.

**Codegen is a backend choice.** Definition-site checking does not require emitting one body per type. Default: Go's hybrid. Stencil by layout shape (size, alignment, pointer map; all pointers share one shape) and pass a read-only dictionary of method pointers, associated-type descriptors, and sub-dictionaries. Swift's ABI split is the same idea seen at runtime: a value witness (size, align, copy, drop) plus a protocol witness, which is what separate compilation of generics needs when the concrete type is not in this crate. `dyn Trait` is that dictionary made explicit. `@mono`, or an inlined comptime-known argument, erases the dictionary on the hot path. Proofs never see it.

## Reflection and derives

`@kind`, `@fields`, `@variants`, `@methods`, `@size`, `@align` are total functions on the kind algebra. They return ordinary comptime values and are legal only under a product/sum bound or inside the matching arm. Field records carry name, type, offset, visibility. That is enough for encode, hash, and equality.

`@derive(Eq, Hash, Debug, Encode)` is a closed hook. It runs a pure stdlib comptime function on the typed definition and re-checks the resulting impl witness. It does not invent undeclared methods and it does not emit tokens. No host crate, no second parser: microseconds, deterministic. A custom derive is an explicit comptime call (`derive_eq[Point]()`), still inside the type checker. `@repr(C)`, `@packed`, `@inline`, `@mono` are a closed typed set. Open `@meta(key, value)` only attaches reflection data. No attribute rewrites syntax.

## Verifying generics once

Rust `Eq` is a marker. Reflexivity is a comment, so a lying impl type-checks and falsifies every generic proof that used `==`. Verus and Dafny put the law on the interface. Verus splits spec, proof, and exec, erases ghost code, assumes trait laws while proving the generic, and demands proofs at the impl; `rustc` then monomorphizes only exec code. Dafny checks the generic once in Boogie (trait lemmas, or an abstract module of type + predicate + lemmas refined by a concrete module) and lowers traits to target interfaces plus runtime type descriptors.

```text
trait Eq {
  fn eq(self, other: Self) -> bool
  law refl(x: Self): eq(x, x)
  law sym(x: Self, y: Self): eq(x, y) ==> eq(y, x)
  law trans(x: Self, y: Self, z: Self):
    eq(x, y) && eq(y, z) ==> eq(x, z)
}
trait Ord: Eq {
  fn cmp(self, other: Self) -> Ordering
  law total(x: Self, y: Self):
    cmp(x, y) == Less || cmp(x, y) == Equal || cmp(x, y) == Greater
  law antisym(x: Self, y: Self): cmp(x, y) == Equal ==> eq(x, y)
  law trans(x: Self, y: Self, z: Self):
    cmp(x, y) == Less && cmp(y, z) == Less ==> cmp(x, z) == Less
}
```

`fn sort[T: Ord](xs: []mut T)` is proved **once**, using `law_total` as an axiom, without inspecting `T`. `impl Eq for Point` must discharge the laws. `@derive(Eq)` discharges them by one stdlib induction: fieldwise `Eq` is `Eq`. Instantiation is substitution of that impl proof. Re-proving each monomorph would scale with uses and would couple the proof to layout. A comptime function is either parametric (proved like `sort`, per refined `@kind` arm) or fully concrete, in which case the verifier reruns the same evaluator. Determinism makes that run a proof oracle for closed terms. A `Copy` specialization is admitted only with a refinement of the `Ord` spec the caller saw.

## Grammar

```text
item        ::= attr* item_kind
attr        ::= '@' ident ( '(' attr_args ')' )?
attr_args   ::= ident ( ',' ident )* | comptime_expr
item_kind   ::= fn | comptime_fn | trait | impl | struct | enum | const_item

fn          ::= 'fn' ident tparams? params ret? where? block
comptime_fn ::= 'comptime' 'fn' ident tparams? params ret? where? block
tparams     ::= '[' tparam ( ',' tparam )* ']'
tparam      ::= 'const'? ident ( ':' bounds )?
bounds      ::= bound ( '+' bound )*
bound       ::= path type_args?
where       ::= 'where' constraint ( ',' constraint )*
constraint  ::= type ':' bounds | type '==' type
params      ::= '(' ( param ( ',' param )* )? ')'
param       ::= ( 'comptime' | 'mut' )? ident ':' type
ret         ::= '->' type

type        ::= path type_args? | '[]' type | '[' type ';' comptime_expr ']'
              | 'dyn' bounds | 'fn' params ret? | '(' type ')'
type_args   ::= '[' type ( ',' type )* ']'

trait       ::= 'trait' ident tparams? ( ':' bounds )? where? '{' trait_item* '}'
trait_item  ::= 'type' ident ( ':' bounds )? where?
              | 'fn' ident tparams? params ret? where?
              | 'law' ident params ':' expr
impl        ::= 'impl' tparams? path type_args? 'for' type ( 'as' ident )? where? impl_body
struct      ::= 'struct' ident tparams? '{' field* '}'
enum        ::= 'enum' ident tparams? '{' variant* '}'
const_item  ::= 'const' ident ':' type '=' expr

postfix     ::= primary ( bracket | call )*
bracket     ::= '[' arg ( ',' arg )* ']'
arg         ::= expr
call        ::= '(' args ')'
comptime_expr ::= 'comptime' block
```

LL(1): the item keyword selects the production. `'['` after a name in item or type position enters `tparams` / `type_args` and `']'` closes it, with no lookahead past the bracket. `'['` after an expression primary is the same `postfix` list; the type checker, not the parser, splits type application from index. `'<'` and `>>` are never delimiters. `:` in `tparam` is a bound; `:` in `param` is ascription; the nonterminal decides. `+` in `bounds` is conjunction. Named impls are `impl Ord for Point as lex`, so the head is always a path and `as` is an optional tail. No LL(2) peek to distinguish a name from a trait.

```text
@derive(Eq, Hash, Encode)
struct Point { x: i32, y: i32 }

fn sort[T: Ord](xs: []mut T) { /* Ord only */ }
fn dot[const N: uint, T: Ring](a: [T; N], b: [T; N]) -> T

trait Iterator {
  type Item
  fn next(self: mut Self) -> Option[Self.Item]
}
fn collect[I: Iterator](it: I) -> Vec[I.Item]
  where I.Item: Eq

impl[T: Eq] Eq for Vec[T] { /* laws from the element laws */ }
impl Ord for Point as lex { /* named; pass it explicitly */ }

comptime fn span_of[T: Product]() -> uint {
  var n = 0
  for f in @fields(T) { n = n + @size(f.ty) }
  return n
}
```

`sort[Point](pts)` and `xs[i]` share `bracket`. `Point` is a type and `i` is a value, settled after parsing. The source that is edited, completed, and proved is the source that runs.