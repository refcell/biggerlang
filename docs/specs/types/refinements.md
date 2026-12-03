# Refinements
> Source: https://refcell.github.io/biggerlang/specs/types/refinements
> Distinguish transparent aliases from checked nominal types, and understand how refinements interact with writes, exclusive loans, and const parameters.
A refinement names a distinct type whose values satisfy a predicate. An alias gives an existing type another name. Only a refinement introduces a new validity check, and reading a refinement as its base type does not grant permission to write through it as that type.

## Aliases and nominal types

The declaration `type A = T;` makes `A` a transparent alias for `T`. The declaration `type R = T where P;` introduces a nominal type `R` with base type `T`. The predicate `P` refers to the candidate base value as `self`. The keyword `where` introduces a refinement predicate, not a generic bound.

```bl
type Word = u16;
type Port = u16 where self != 0;

fn is_system_port(p: Port) -> bool {
    p < 1024
}

fn is_zero(word: Word) -> bool {
    word == 0
}

fn zero_port_probe(p: Port) -> bool {
    is_zero(p)
}
```

`Word` is exactly `u16`; it does not admit a different set of values or require a conversion. `Port` is not `u16`, even though its base type is `u16`. Two separately declared refinements do not become the same type by using identical predicates. An alias for a refinement, on the other hand, names that same refinement and does not remove its predicate.

An `R` can be read as its base `T` in an operand or a default read-only (`in`) argument. The comparison in `is_system_port` reads `p` as a `u16`. The call to `is_zero` does the same through an `in` argument. Neither case turns a base value into a refinement, nor does either grant mutable access to `p` as a `u16`.

## Checked construction and writes

`R(x)` checks the predicate on `x`. This check is a verification condition (VC), and if the predicate is false at runtime the operation traps. `R.check(x)` instead returns `?R`: `.Some` contains a valid `R`, and `.None` reports that the predicate was false.

```bl
type Port = u16 where self != 0;

fn known_port(n: u16) -> Port
    requires n != 0
{
    Port(n)
}

fn parse_port_number(n: u16) -> ?Port {
    Port.check(n)
}
```

The precondition of `known_port` supplies the fact needed to prove the constructor check. It does not change the type of `n` from `u16` to `Port`; the constructor still marks the checked boundary. `parse_port_number` is appropriate when zero is an ordinary input that the caller must handle rather than a violated obligation.

Every write to a refinement rechecks its predicate. Inferred facts about the old value do not survive mutation. For example, after `set_port` writes a new value, the predicate still guarantees that the port is nonzero; a fact that it had a particular port number before the write does not carry over.

```bl
type Port = u16 where self != 0;

fn set_port(inout p: Port, n: u16)
    requires n != 0
{
    p = Port(n);
}
```

## Predicates must be defined on the entire base type

A refinement predicate must be pure, executable, deterministic, and float-free. It must be defined on **every** base value, including values that it rejects. In particular, rejecting a base value must not require evaluating a partial operation on an input outside that operation's domain.

The compiler checks definedness without an SMT solver. Every partial operation must be guarded in a way those checks can confirm. Guard the operation *before* evaluating it:

```bl
type SmallDivisor = u32 where self != 0 && 100 / self > 1;
```

For `self == 0`, the left side of `&&` is false and the division is not evaluated. For every remaining `u32`, the divisor is nonzero. The following declaration does not satisfy the definedness rule:

```bl invalid
type UnguardedDivisor = u32 where 1 / self > 0;
```

The compiler rejects this declaration with `T060`: evaluating the predicate for `self == 0` would divide by zero. This is a declaration error, not a failed `R.check` returning `.None`. A call-site precondition or a proof about which values a particular caller supplies cannot repair an undefined predicate.

### Calls in specifications

A spec may call a ghost function, a lemma, or a pure executable function with only `in` parameters and no caps. Permission to call a function in a spec is not permission to use a non-executable function in a refinement predicate.

Before using a spec call, establish its argument ranges and the callee's `requires`. Otherwise the call is not well-formed (`V009`) and supplies neither a postcondition nor a body to the proof. Once those obligations are established, the verifier can use the certified contract without unfolding it. Unfolding additionally requires the body's safety VCs.

Clause order matters: each `requires` can use only earlier `requires`. Each postcondition can use the established preconditions and earlier postconditions on the same exit path. A later clause cannot justify a partial call in an earlier one.

## `inout` requires an exact type match

`inout` is exclusive copy-in/copy-out semantics implemented by reference. The argument place must have **exactly** the parameter's type. The refinement-to-base permission is a rule for reads, not an `inout` conversion.

```bl invalid
type Port = u16 where self != 0;

fn zero(inout n: u16) {
    n = 0;
}

fn reset() {
    var port = Port(8080);
    zero(inout port);
}
```

`zero` can write zero to a `u16`. If `zero(inout port)` were accepted, its final write would leave zero in a `Port`, contradicting the predicate. The compiler rejects the call on the type mismatch, before verification and without depending on an inspection of `zero`'s body. The call would still be ill-typed if `zero` happened not to make any writes.

Conversely, a `u16` place cannot serve as `inout Port`, even when its current value is known to be nonzero. A transparent alias is different: a place of type `Word` is a `u16` place, so it can be passed to `zero`. To update a `Port` in place, accept `inout Port` and write a valid `Port`, as in `set_port`. To run base-type operations first, use a separate base-typed place and validate the replacement before storing it as a `Port`.

### Exclusive access inside an invariant-bearing struct

Passing the exact field type is necessary but not sufficient when a field belongs to a struct that declares an `invariant`. An `inout` loan of a sub-place is legal only inside the struct's defining module (`O002`) and adds a restoration VC. The enclosing invariant can be temporarily false between restoration points; it cannot be assumed while dirty.

Restore the affected invariant before any read that depends on it, transfer, call, spawn, or return involving the root. In particular, check restoration at ordinary exits, including failure exits. For a private `-> inout ... from self` projection, consume the result with `with inout`; the parent stays frozen until the closing `}`, where its invariant is asserted. A `pub` function returning `-> inout ... from self` on an invariant-bearing struct is forbidden (`O003`). A public field type alone cannot make such a projection legal.

These restoration points govern the **enclosing struct invariant**. They do not defer the check on a write to a **nominal refinement**.

## Refined const parameters

A const parameter can have a refinement type. Given `const N: R` and `type R = T where P;`, the predicate with `N` substituted for `self` is available throughout the item. The compiler checks that predicate at each instantiation; a const value that violates it is rejected with `C010`.

```bl
type Cap = u32 where self > 0 && self <= 1_048_576;

fn nonempty[const N: Cap]() -> bool
    ensures result
{
    N > 0
}

comptime assert nonempty[4]();
```

For a comptime assertion, its callee must be available at comptime. The same refinement rule can be used without a comptime call from an assertion:

```bl
type Cap = u32 where self > 0 && self <= 1_048_576;

fn nonempty[const N: Cap]() -> bool
    ensures result
{
    N > 0
}

fn check_capacity() -> bool {
    nonempty[4]()
}
```

## Dependent types (R83)

Refinements generalize to value-indexed type families (`type Fin[ghost n: usize] = usize where self < n;`), dependent function telescopes (Π-types), and dependent struct fields (Σ-types) using the same `ghost` and `where` keywords. See [Dependent Types](./dependent-types) for QTT-0 erasure, telescope scoping (`T061`, `T063`), and Tier-1 verification (`V013`).

At `nonempty[4]`, the const argument satisfies both bounds and the generic item can rely on `N > 0`. The following call instead fails at instantiation, not when its body executes:

```bl invalid
type Cap = u32 where self > 0 && self <= 1_048_576;

fn nonempty[const N: Cap]() -> bool {
    N > 0
}

fn bad_capacity() -> bool {
    nonempty[0]()
}
```

The same pattern supports fixed-size containers: a refined capacity gives all methods a nonzero upper-bounded constant without making callers repeat a `requires` at every operation. It does not replace other checks, such as the bounds on a particular index or the budget for a concrete layout.

**Normative reference:** Constitution, Part 1 §§3.2, 4.4; Part 2 §§5.1, 5.3–5.4, 6.1, 6.3, 6.5, 9a.
