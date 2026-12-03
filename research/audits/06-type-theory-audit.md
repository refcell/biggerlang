# Adversarial Audit 06: Type Theory, Generics & Comptime

## Review plan result

- **Correct:** Proposal B is the soundest starting kernel. Nominal refinements avoid implicit subtyping; associated types, conditional impls, function pointers, and dictionary-mediated recursion are excluded; comptime has explicit step and memory limits (`proposal-b-go-speed-tigerstyle.md:137,149,194,218-226`).
- **Blocker:** A and C do not define refinement variance, and their direct-call recursion bans do not explicitly cover trait witnesses. C additionally introduces associated types, conditional impls, named witnesses, first-class function values, and reflection without the necessary normalization, effect, and privacy rules.
- **Note:** None of the proposals eliminates “function coloring.” Capabilities and typed errors are colors. A and B avoid higher-order coloring by making general higher-order functions inexpressible; C exposes the problem but provides no effect-row polymorphism.
- **Needs decision:** Whether v0.1 should retain C’s associated types and first-class callbacks. The binding rules below take the conservative option: exclude them until their soundness rules are implemented.

References below use **A**, **B**, and **C** for the three proposal filenames.

## 1. Refinement subtyping is currently a mutable-alias exploit

Given:

```bl
type Port = u16 where self > 0

fn zero(inout x: u16) {
    x = 0
}
```

A calls `Port` a subtype of `u16` (A:517); C likewise advertises refinement subtypes (C:429-455). Neither specifies where that subtype relation may be used.

This call must be **ill-typed**:

```bl
var p: Port = 1
zero(inout p)                 // forbidden
```

If accepted using `Port <: u16`, `zero` returns a caller-visible `Port` containing zero. A’s entry/exit invariant checks could trap afterward (A:533-541), but that is not sound mutable subtyping: it converts a static type error into a deterministic trap and makes every refined `inout` boundary potentially trapping.

B avoids this by making `Port` nominal and requiring checked construction rather than implicit solver-driven subtyping (B:149).

### Required variance rule

| Position | `[Port; 4]` passed as `[u16; 4]` | Reason |
|---|---|---|
| Owned value or read-only `in` | Potentially sound | The callee cannot mutate the caller’s refined value. |
| `take` | Sound if abilities and layout are preserved | The callee owns the moved value; no refined caller place remains. |
| `inout` | **Reject** | The callee can write an arbitrary `u16` into refined storage. |
| `set` | **Reject by default** | Initialization with an arbitrary base value may violate the refinement. |
| Mutable slice/view | **Reject** | Same mutable-place problem. |
| Read-only slice/view | Potentially sound | Only if the root remains frozen for the entire view lifetime. |

User-defined generic constructors should be **invariant by default**. Built-in value arrays may be covariant only in owned/read-only positions. “Arrays have value semantics” does not justify covariance of an `inout` array place.

### Additional refinement holes

1. **Flow-sensitive narrowing must track SSA values, not names.**  
   C adds path conditions to the refinement context (C:455). Every write, mutable call, and loop backedge must invalidate facts about the old value:

   ```bl
   if x >= 1024 {
       x = 0
       listen(x)              // must not reuse the old Port refinement
   }
   ```

2. **Refinement predicates must be total over the entire base type.**  
   A predicate that divides by `self`, indexes another value, or calls a pure function with unmet `requires` is not a valid refinement merely because the solver can reason about successful evaluations. Narrowing must have defined behavior for every base value.

3. **Compile-time and runtime predicates must use identical semantics.**  
   Integer width, overflow, rounding, NaN behavior, and pure-function evaluation must not change when a check moves between SMT, comptime, and runtime.

4. **Named refinements need explicit identity rules.**  
   Type aliases may share implementations with their underlying type. Nominal refinements and C’s `distinct` newtypes must not silently inherit trait implementations or permit bidirectional conversion. Otherwise an automatically inherited base impl can overlap an explicitly written impl for the refinement.

5. **Subtyping must not trigger witness search during inference.**  
   Generic arguments should be inferred at their exact types, with conversions inserted only where the variance rules permit them.

## 2. Generics, traits, laws, and coherence

### 2.1 A and B have useful coherence restrictions; C states an invariant without a decision procedure

A bans associated types, specialization, blanket impls, and orphan impls, and restricts impl heads to `Ctor[distinct params]` (A:69,733-735). B is stricter: no associated types, supertraits, conditional or overlapping impls, fallback witnesses, or user specialization (B:220).

C permits:

- associated types and supertraits;
- generic impls with `where` constraints and type-equality constraints;
- arbitrary expressions in constraints;
- canonical and named impls of the same trait/type pair  
  (C:175-181,628).

Consequently, this overlap needs a specified rejection rule:

```bl
impl[T] Eq for Box[T] { ... }
impl Eq for Box[u32] { ... }
```

“One canonical impl per type” is the desired invariant, not an algorithm. With arbitrary comptime `where` expressions, overlap and witness selection can become undecidable.

Named impls such as `impl Ord for Point as by_y` are coherent only if:

- `(full trait arguments, self type, witness name)` is the uniqueness key;
- a named witness is never selected implicitly;
- associated projections, contracts, law proofs, ABI metadata, and proof caches include the witness identity;
- `@derive` cannot silently create a duplicate canonical or named impl.

### 2.2 Associated types require terminating normalization

C does not specify:

- whether an associated type is determined uniquely by each witness;
- projection syntax and visibility;
- occurs checks;
- whether projections may be recursive;
- whether associated types may be resources, views, or function types;
- how their layouts are represented in generic ABI descriptors;
- how equality constraints normalize without looping.

For example, normalization must not be able to pursue an infinite chain such as `T.Item -> U.Item -> T.Item`, or produce infinitely expanding layouts.

**For v0.1, banning associated types is the correct bounded choice.** A monomorphization limit is not a substitute for terminating type normalization.

### 2.3 Trait implementation signatures need behavioral subtyping

A inherits trait contracts (A:229-230), and B explicitly inherits names, modes, results, and contracts (B:218). C’s impl grammar writes complete function declarations again, making mismatch rules especially important.

An implementation must not:

- strengthen `requires`;
- weaken `ensures` or failure postconditions;
- change `in`, `inout`, `take`, or `set` modes;
- add error variants;
- add capabilities;
- change a pure trait method into an effectful one;
- return an incompatible associated or concrete type.

Otherwise generic code verified against the trait can call an implementation whose actual behavior violates the generic proof.

### 2.4 C’s `Ord` laws admit a concrete counterexample to its claimed `min` proof

C declares only `Eq` laws, `antisym`, and `trans_lt` for `Ord` (C:606-617), then claims `min` is verified once for every lawful implementation (C:620-627).

Consider an implementation with ordinary equivalence for `eq` and:

```bl
cmp(x, y) = .Greater       // for every x and y
```

This satisfies every stated `Ord` law:

- `antisym` is vacuous because `cmp` never returns `.Equal`;
- `trans_lt` is vacuous because it never returns `.Less`;
- the `Eq` laws are unaffected.

But `min(a, b)` takes the `.Greater` branch and returns `b`, while its postcondition requires:

```bl
result.cmp(a) != .Greater
```

That is false. Therefore the advertised proof cannot follow from the stated laws. Accepting it would require a hidden, unsound ordering axiom.

A’s `Ord` laws include reflexivity, flipping, and transitivity (A:742-770), but still do not define a total order: `cmp(x,y) = .Equal` everywhere satisfies them. B correctly refuses to infer ordering laws from a trait’s name (B:218).

A usable `Ord` needs at least:

- totality/trichotomy;
- reflexivity and comparison symmetry;
- transitivity of less and equality;
- consistency between `.Equal` and the intended `Eq`;
- substitution of equal values in comparisons.

Derived `Eq`, `Ord`, `Hash`, and `Codec` instances require corresponding field laws. IEEE floats must not receive ordinary reflexive `Eq`/total `Ord` derives unless the language explicitly chooses bitwise equality and a total ordering for NaNs and signed zero.

### 2.5 Law proofs must not be circular

A and C let generic verification assume trait laws while each impl must prove them (A:765-770; C:627). While proving impl `I`’s laws, the proof context must not already contain `I`’s laws as axioms. Otherwise every law proves itself.

Also:

- law expressions must be pure, total, deterministic, and well-defined;
- laws must not call capability-using or mutable methods;
- an unproved law makes the impl and all dependents unverified;
- no law may remove a runtime check until its proof is closed;
- C’s `assume` (C:101,237) cannot silently turn a law into a verified theorem.

One-round law instantiation, as in A, may be incomplete; that is acceptable if it yields `unproved`, not if the solver fills gaps with extra ordering assumptions.

### 2.6 Direct-call acyclicity does not exclude trait recursion

A claims an acyclic executable call graph and bounded stack (A:492), while C derives purity/totality from call-graph acyclicity (C:43). Neither explicitly includes dictionary edges.

The following shape creates recursion without an obvious direct-call cycle:

```bl
fn pump[T: Reenter](x: T) {
    x.go()
}

impl Reenter for X {
    fn go(self) {
        pump(self)
    }
}
```

The instantiated cycle is `pump[X] -> X.go -> pump[X]`. Debug dictionary passing does not remove it.

B alone explicitly closes this hole with its trait-leaf rule and states that it excludes dictionary-mediated recursion (B:194,218).

C’s first-class `fn` types create an additional dynamic-call recursion path (C:209,364). A syntactic direct-call graph cannot prove termination or compute a maximum stack when arbitrary function values can be passed back into their caller.

### 2.7 Handles permit recursive values, not recursive layouts

B explicitly bans recursively sized types and requires pool identity, occupancy, and generation checks (B:137). A’s `Handle[T,B]` has fixed-size fields and therefore safely breaks layout recursion, but its brand distinguishes only pool **types**, not two instances of the same pool type (A:447-459). A itself leaves same-brand pools unresolved (A:1205).

That is an identity-soundness hole: a handle from pool `p1` may pass index/generation checks in `p2` and access the wrong logical object. B’s per-pool identity rule, or an equivalent runtime pool epoch in A/C, is mandatory. C’s claimed “pool brand” check must likewise mean instance identity, not merely `Handle[Node]`’s type (C:392-394).

## 3. Higher-order effects: A and B reject `map`; C has not solved it

Consider:

```bl
fn map[T, U](xs: Slice[T], f: fn(T) -> U)
```

| Proposal | Actual status |
|---|---|
| **A** | Not expressible as written. Closures are banned and even adding a noncapturing `fn` type remains an open decision (A:59,1204). Trait-encoded callbacks still require every effect and error in the trait and caller signatures. |
| **B** | Not expressible. Function pointers are banned, and trait methods cannot use capabilities or call user functions (B:27,218). |
| **C** | Function types exist, including `ReturnSig` and `UsesClause` (C:209), but there are no capability-row variables. A plain `fn(T) -> U` must therefore mean pure and infallible. |

For C, passing a closure that allocates or fails to that `map` signature must be a **type error**. Accepting it by inferring and then hiding `Alloc` or `!E` would break purity, framing, deterministic simulation, and the caller’s error contract.

A fully general version needs explicit effect and error parameters, conceptually:

```text
map[T, U, E, ε](
    xs: Slice[T],
    f: fn(T) -> U !E uses[ε]
) -> ... !E uses[ε]
```

C’s `UsesClause ::= uses '[' IdentList ']'` cannot express `ε` (C:199). Thus C does not provide effect-polymorphic higher-order functions; it provides fixed-effect function types plus closures with unspecified effect-inference rules.

If function types are retained, their subtyping must be explicit:

- ordinary input types: contravariant;
- success results: covariant;
- error results: covariant only under a sound error-subset relation;
- capability sets: a function requiring fewer capabilities may be used where more are permitted;
- `inout` and `set` parameter types: invariant;
- no effect or error erasure in dictionaries, monomorphization, or closure conversion.

Two further C hazards must be fixed:

1. **Error widening cannot be name-only.**  
   C describes structural error widening as an `O(1)` bitset subtype check without stating payload compatibility (C:512). A correctly requires matching names **and payload types** (A:616); B requires the same nominal error type (B:176). Equal tags with different payloads are not subtypes.

2. **`Cancel` cannot be an implicit hidden error in a function type.**  
   C adds `Cancel` implicitly at suspension points under `Task` (C:572). It must appear in the computed and declared error type, including higher-order signatures and exhaustive matches. Otherwise `fn(T)->U !E` does not describe its actual outcomes.

## 4. Typed comptime: termination is not the whole soundness story

### Nontermination

- **A:** Step-budget exhaustion produces `C001`; this is sound if every evaluator call and loop iteration consumes budget (A:795-801).
- **B:** Strongest specification: typed MIR, no recursion, per-initializer steps and memory, per-module steps, and no runtime fallback (B:226).
- **C:** A default step bound is stated, but package-wide storage/step accounting and exhaustion behavior are not specified (C:636-652). Trait- or callback-mediated recursion makes the evaluator budget especially important.

All three must treat exhaustion, overflow, failed contracts, and invalid reflection as compile-time diagnostics. None may defer a failed comptime evaluation to runtime.

### Runtime-dependent types

A restricts evaluation to comptime contexts and prohibits producing new types (A:795-797). B restricts sizes to literals or resolved `u32` constants (B:226). C’s grammar permits general expressions in array lengths and const arguments, so it needs an equally explicit static separation rule.

A type-level expression must not mention:

- a runtime local or parameter;
- a capability or host state;
- a mutable global;
- a view into runtime memory;
- a non-comptime function call.

`comptime { ... }` must not capture runtime values merely because the expression appears in a comptime-looking block.

### Reflection and privacy

A and C expose fields and variants through reflection but give no visibility rule (A:797; C:652). B has no such reflection surface.

Reflection must not become a privacy bypass:

- code outside the defining module sees only exported fields/variants;
- private layout metadata is visible only where layout visibility explicitly permits it;
- reflection cannot read private field values, forge values, or bypass constructors and invariants;
- derives may inspect all fields only because they run at the type’s definition as trusted built-ins.

A also memoizes only on `(fn, type args, value args)` (A:799). That is insufficient for `meta.size`, `meta.align`, private layout changes, or target-dependent evaluation. B correctly includes dependencies and target layout (B:226).

C’s built-in derives generate typed MIR witnesses and law proofs (C:652). They are therefore part of the trusted compiler kernel, not ordinary harmless value-producing comptime functions. Their generated signatures, witnesses, and proofs must undergo the same checked-MIR and law verification as handwritten implementations.

## 5. NON-NEGOTIABLE TYPE-THEORY SOUNDNESS RULES FOR BIGGERLANG v0.1

1. **Nominal refinement formation.** Every refinement has one base type and one pure, deterministic, total, well-defined predicate. The predicate must be defined for every base value.

2. **Checked narrowing only.** Base-to-refined and refined-to-other-refined conversion uses an explicit checked constructor or a compile-time-valid literal. SMT never silently decides source-level subtyping.

3. **Explicit widening positions.** Refined-to-base widening is allowed only in owned-value and read-only positions. `inout`, `set`, and mutable views are invariant. Generic containers are invariant by default.

4. **Flow facts die with their SSA value.** Mutation, mutable calls, and loop havocking invalidate refinement facts. No lexical refinement assumption survives a write.

5. **Distinct means distinct.** A `distinct` newtype has no implicit base conversion and no implicit trait inheritance. Aliases and nominal refinements must not be conflated.

6. **First-order, terminating generics.** No higher-kinded types, cyclic aliases, infinitely expanding layouts, or recursively sized types. Type/layout normalization must terminate independently of optimization budgets.

7. **Closed coherence.** At most one canonical impl for each fully instantiated `(trait arguments, self-type head)` key. Enforce the orphan rule, reject overlap and derived duplicates, and prohibit conditional, blanket, fallback, and specialized impls in v0.1.

8. **No associated types in v0.1.** Reject them at the parser/type checker until projection uniqueness, normalization termination, layout, visibility, and witness-key rules exist.

9. **Exact implementation safety.** An impl cannot strengthen preconditions, weaken postconditions, change modes, add errors, or add capabilities. Witness identity is part of every generic call’s proof and ABI identity.

10. **Non-circular law proofs.** Generic code may assume a law only after the selected witness’s law proof is closed. An impl’s own laws are unavailable while proving that impl. `assume` and trusted derives cannot be hidden from the verified trust manifest.

11. **Adequate algebraic laws.** `Eq` must be an equivalence and match its specified logical equality. `Ord` must be total and consistent with `Eq`. Hash and codec laws must include their respective equality/round-trip constraints. Invalid field instances make derivation fail.

12. **Recursion includes indirection.** Stack and termination analysis must include instantiated trait witnesses and every other callable target. B’s non-generic, user-call-free trait-leaf rule is the v0.1 default. Optimization and dictionary passing must not introduce recursion or change witness selection.

13. **No general first-class callbacks in v0.1.** Statically named function items for intrinsics such as `spawn` are permitted; arbitrary closures/function values are rejected. Therefore the generic higher-order `map` example is rejected rather than secretly given ambient `Alloc` or hidden failure.

14. **If callbacks are later added, effects are first-class.** Function types carry exact success, error, capability, mode, and environment-ownership information. Effect-polymorphic APIs require explicit capability rows; there is no effect inference across a public signature and no implicit `Cancel`.

15. **Payload-safe errors.** Structural error subtyping requires identical tag identity and payload type, not merely matching names. Function-result error variance follows this relation; nominal error conversion remains explicit.

16. **Handles carry instance provenance.** Every handle resolution checks pool instance identity, slot bounds, occupancy, and generation. Type brands alone are insufficient. Recursive values use fixed-size handles/pools, never recursive inline storage.

17. **Comptime is hermetic and values-only.** No runtime inputs, capabilities, host I/O, syntax generation, type-returning evaluation, or runtime fallback. Array lengths and const generic arguments depend only on resolved comptime values.

18. **Comptime has hard resource bounds.** Count every interpreter operation, witness call, loop, reflection operation, and derive expansion. Enforce per-evaluation and per-package step, memory, and nesting limits; exhaustion is a diagnostic.

19. **Reflection respects abstraction.** Private fields and values are not externally inspectable. Reflection cannot forge invalid values. Closed derives are trusted compiler components and regenerate checked witnesses and proofs.

20. **Verification is closed-world.** No law, contract, reflection result, or comptime result may erase a check while pending, stale, assumed, or unproved. Cache keys include typed bodies, arguments, witnesses, law/contract dependencies, reflected definitions, target ABI/layout, and evaluator semantics.

**Final verdict:** adopt **B’s restricted kernel** as the v0.1 baseline, import A’s explicit trait-law mechanism only with non-circular proofs and stronger algebraic laws, and defer C’s associated types, named implicit conveniences, general callbacks, and open reflection until their missing soundness machinery exists.