# Generics and Traits
> Source: https://refcell.github.io/biggerlang/specs/types/generics-traits
> Specify bracket instantiation, closed trait coherence, law proofs, and the transitive restriction on witness calls.
Generics parameterize items over types and compile-time values. Traits constrain type parameters with statically resolved implementations and proved contracts. They do not introduce trait objects, runtime type selection, or open-ended implementation search.

## Parameters and arguments

Declare parameters in square brackets after the item name. A type parameter can be unconstrained or carry one or more trait bounds joined by `+`. A const parameter is declared with `const` and has a type. The bounds belong on the parameter; `where` is reserved for refinement predicates.

```bl
pub struct FixedArray[T, const N: usize] {
    data: [T; N],
}

pub struct BoundedMap[K: Eq + Hash, V, const N: usize] {
    keys: [K; N],
    vals: [V; N],
    len: usize,
}
```

Type parameters accept only non-linear types (`K010`). Polymorphism over linear types is reserved for standard-library `@affine` containers. `Spsc` specifically rejects a linear element type with `K012` rather than the general `K010`.

A const parameter is a value, not a type. For example, `N` can determine an array length. A refined const parameter supplies its predicate throughout the generic item and is checked at instantiation (`C010`). See [Refinements](./refinements) for the distinction between a checked const argument and an ordinary value precondition.

```bl
fn first[T, const N: usize](xs: [T; N]) -> T
    requires N > 0
{
    xs[0]
}

fn empty[T]() -> ?T {
    .None
}

fn example() -> ?u32 {
    let xs: [u32; 2] = [3, 5];
    let n = first[u32, 2](xs);
    if n == 3 { empty[u32]() } else { .Some(n) }
}
```

When brackets are absent, inference is first-order. In the example, `first(xs)` can infer `T` and `N` from the argument type. A type parameter that appears only in the return type must be supplied explicitly: `empty[u32]()`, not `empty()`, even when the surrounding result type is known.

## A bracket has one meaning

Parsing does not consult declarations to distinguish instantiation from indexing. A bracket suffix first becomes `Bracket(base, args)`. Resolution then assigns it one meaning, or rejects it:

1. **Instantiation.** The base must be a path naming a generic item, with no intervening suffix between that path and the bracket. The number of arguments must match the item's arity (`R040`).
2. **Indexing.** Otherwise, the bracket has exactly one argument and its base must be an array, slice, or `str` (`T050`).

For an instantiation in an expression, the resolver reinterprets the bracket arguments as follows:

| Argument shape | Interpretation |
| --- | --- |
| A path | A type or const, according to resolution |
| `P[...]` | A type |
| `[E]` | A slice type |
| `[E; N]` | An array type |
| Any other expression | A comptime const |

Use `Option[T]` and `Result[T, E]` for `?T` and `T ! E` inside expression-form brackets. A type-position argument list accepts type syntax directly. Const literals accepted directly in that list are integer, negative integer, character, and boolean literals. A bare path can also resolve to a const. Parenthesize another const expression, as in `Buf[T, (2 * N)]`.

Thus `first[u32, 2]` instantiates the path `first`, while `xs[0]` indexes an array. An arity mismatch on a resolved generic path is an instantiation error; it does not cause the resolver to retry the bracket as indexing.

## Trait signatures and coherence

A trait contains only bodiless `fn`, `ghost fn`, and `lemma` signatures. A `lemma` signature declares a law. Trait declarations themselves cannot take generic parameters, have associated types, or provide defaults. `Self` denotes the implementing type. The mode declared on `self` determines the receiver mode at a call written `x.method(...)`.

There is at most one impl for a given **(trait, type)** pair. The impl must be in the package defining the trait or the package defining the type, and this permission does not allow both packages to provide competing impls. Blanket, conditional, overlapping, and orphan impls are forbidden. There is no specialization and no rule for choosing the “most specific” of several candidates. An inherent impl, which has no `for` clause, is not a trait implementation; the ban on blanket trait impls does not prohibit inherent methods on a parameterized type.

An implementation inherits the trait's contracts verbatim. It does not get to narrow what callers can supply, weaken what they can conclude, or reinterpret a trait's law for one type. Trait-impl items do not carry a `pub` modifier.

## Laws are proof obligations

Each implementation must discharge every law declared by its trait. Law proofs must be non-circular: the proof cannot assume the law it is establishing, either directly or through another proof that depends on it. A method implementation may provide the facts needed in a law proof; the law under proof may not supply those facts in return. Law sets are checked for vacuity.

```bl
trait Same {
    fn same(self, other: Self) -> bool;

    lemma reflexive(x: Self)
        ensures x.same(x);
}

struct Code {
    value: u32,
}

impl Same for Code {
    fn same(self, other: Self) -> bool {
        self.value == other.value
    }

    lemma reflexive(x: Self)
        ensures x.same(x)
    {}
}

fn same_value[T: Same](a: T, b: T) -> bool {
    a.same(b)
}
```

The reflexivity proof can establish `x.same(x)` from the concrete comparison of the two field values. It cannot use reflexivity as a premise. The example declares just one law for `Same`; it is not a complete specification of equality.

- **`Eq`** must be an equivalence relation: reflexive, symmetric, and transitive.
- **`Ord`** must be a total order consistent with `Eq`. A total order imposes reflexivity, antisymmetry, transitivity, and comparability; it must agree with `Eq` on which values compare equal.

In specifications, `==` on a generic `T` denotes logical identity and requires no `Eq` bound. That rule does not turn executable equality into an unconstrained generic operation or establish the laws of a trait implementation.

## Witness-free trait implementations

A call through a generic bound uses a *witness*: the implementation of the required trait operation for the concrete type. For example, `a.same(b)` in `same_value` calls through the bound `T: Same`. The direct executable call graph must be acyclic, including generated helpers. Checking only direct edges, however, would miss a cycle closed by a witness call.

The compiler computes `may_call_witness` as a transitive closure:

1. If `f` calls through a generic bound, `may_call_witness(f)` holds.
2. If `f` directly calls `g` and `may_call_witness(g)` holds, `may_call_witness(f)` also holds.
3. A trait-impl method for which `may_call_witness` holds is rejected with `K020`.

The restriction concerns the whole chain of direct callees, not just the syntax of a method body. Moving a bound call into an ordinary helper, or supplying explicit type arguments to the helper's generic callee, does not evade it.

```bl invalid
trait Score {
    fn score(self) -> u32;
}

struct Entry {
    value: u32,
}

fn dispatch[T: Score](x: T) -> u32 {
    x.score()
}

fn score_entry(x: Entry) -> u32 {
    dispatch[Entry](x)
}

impl Score for Entry {
    fn score(self) -> u32 {
        score_entry(self)
    }
}
```

`dispatch` calls through `T: Score`. That marks `score_entry`, which directly calls `dispatch`, and then marks the `Entry` implementation of `score`. `K020` rejects that method even though its body contains only a direct call. Without the rule, the witness for `Entry` would complete the cycle from `dispatch` through `Entry.score` and `score_entry` back to `dispatch`.

Witness targets still enter resource summaries for permitted calls. The summary cannot stop counting stack or other resources where a generic bound is invoked.

### Recursive proof code

The direct executable graph has no recursion. A recursive cycle of `ghost fn` or `lemma` calls instead requires a proved well-founded `decreases` measure. `@fuel(k)` on a recursive ghost function bounds SMT unfolding depth, not execution or proof termination: after `k` unfoldings per VC, the function is treated as uninterpreted. Fuel does not replace the termination proof, and termination does not permit a circular trait-law proof.

**Normative reference:** Constitution, Part 1 §§3.2–3.3, 3.6, 4.6; Part 2 §§5.1, 6.1, 6.3, 7.4, 8.2–8.3.
