# Proposal B: BiggerLang Architecture (Go-Speed & TigerStyle)

**Compile a body once. Borrow a place only while you can see the borrower. Prove a call from its signature, not its implementation.** These three rules are the center of Proposal B. They rule out some good programs: a parser cannot return a borrowed slice, a generic cannot discover methods at instantiation, and a proof that needs unrestricted induction does not belong in the v0.1 core.

The three programs below are specification conformance cases, with deductive proofs. They are not claimed to have passed a BiggerLang compiler. The repository contains research, not that compiler; likewise, the latency numbers below are acceptance targets, not measurements.

## 1. Design contract and compiler budget

The unit of naming is the directory, the unit of code generation is the function, and the unit of proof reuse is the obligation. All `.bl` files in a directory share one module. `use net::frame;` imports a module under its final component; `frame::parse` names its export. Imports form a DAG. No wildcard imports, re-exports, module initializers, or mutable globals. Declarations are private unless `pub`.

| Critical-path wall time | Cold, 100k LOC | Resident, one body edit |
|---|---:|---:|
| Read, scan, parse | 35 ms | 2 ms |
| Decode interfaces, index, resolve | 28 ms | 3 ms |
| Types, modes, capabilities, call edges | 52 ms | 4 ms |
| Checked MIR, resource and stack bounds | 54 ms | 4 ms |
| VC dependency indexing and status publication | 20 ms | 2 ms |
| Native instruction selection and emission | 133 ms | 7 ms |
| Link executable / publish runner generation | 49 ms | 3 ms |
| Scheduling and slack | 19 ms | 3 ms |
| **End-to-end p95 gate** | **390 ms: 256,410 LOC/s** | **28 ms** |

**Measurement contract.** Eight pinned physical Zen 4 cores, Linux x86-64, local NVMe, preinstalled toolchain and sysroot. Cold starts a fresh process with no project artifacts, interface cache, or proof cache; report cold-file-cache and warm-file-cache runs separately. Count nonblank, noncomment source lines once, including project dependencies. Time through a runnable native debug executable **and** initial proof statuses. Warm means a resident process, a ≤128-MIR-instruction ordinary function edit, stable ABI, unchanged call edges, and publication to a runner paused between requests. Measure with background proof workers active. Publish tokens, MIR instructions, executable bytes, peak RSS, and generic-body counts alongside LOC. Broad interface changes, full relinks, release optimization, and completion of new proofs have separate distributions.

**Implementation path.** Scan once into a token arena; parse into indexed nodes; seal signatures before checking bodies. `.bli` binary interfaces have separately hashed symbol, layout, capability, contract, and witness sections and offsets for individual declarations. Importers never parse dependency source. A shared worker pool lowers checked MIR directly to native debug code with local folding, linear-scan registers, explicit checks, and line tables. The resident runner calls through stable entry slots; replace a generation only at quiescence. A failed edit never publishes half a generation. Cache reads include negative lookups. A changed body with the same interface does not invalidate ordinary callers.

**Hard bans.** No textual includes, macros, parser speculation, type-directed lexing, overload resolution, implicit conversions, recursive witness search, implicit heap promotion, stored references, hidden destructors, unwinding, implicit error conversion, unbounded loops, user recursion, function pointers, or user FFI. No SMT on the type-check or runnable-code barrier. No debug monomorphization. No unproved assumption removes a memory check. A valid but expensive proof may remain pending; it must never be reported as verified.

This tightens the targets in `research/02-go-fast-compiler.md`, §§4–6, rather than treating that track’s weaker targets as achieved results.

## 2. Vocabulary

**File extension:** `.bl`. UTF-8 files; ASCII identifiers and operators; `//` to end of line. Whitespace and newlines separate tokens but have no grammatical meaning. Mandatory statement semicolons. No semicolon insertion.

| Role | All reserved words |
|---|---|
| Declarations and modules | `use pub fn struct enum type trait impl for const comptime cap` |
| Bindings and access | `let var set mut take copy make view from count` |
| Control and results | `if else match while bound return fail try do` |
| Verification | `requires ensures fails onerror invariant decreases where old result all assert edit before after` |
| Structured work | `fork job join` |
| Boolean literals | `true false` |

That is the whole keyword table. `Self`, `self`, `u8`, `u16`, `u32`, `u64`, `u128`, their signed counterparts, `bool`, `unit`, `bytes`, `Task`, `Ok`, and `Err` are **not** lexer keywords. Primitive types, their checked conversion functions, and the built-ins described below have fixed prelude bindings. `Self` is bound by a trait, `self` by a refinement or record invariant. No capitalization rule selects a grammar production.

## 3. Predictive grammar

Quoted strings below are terminals. `id` excludes reserved words; `num` is an unsigned decimal token. `?`, `*`, and `+` outside quotes are EBNF operators. `list(X)` means `X ("," X)*`, never a trailing comma. `Q` denotes a qualified name. This is the core source grammar, not a sketch that delegates expressions or contracts to a second parser.

```ebnf
file     = ("use" Q ";")* item* EOF ;
Q        = id ("::" id)* ;
item     = "pub"? decl ;
decl     = "fn" sig block
         | "comptime" "fn" sig block
         | "const" id ":" ty "=" e ";"
         | "type" id "=" ty "where" e ";"
         | "struct" id gp? "{" (id ":" ty ";")* inv* "}"
         | "enum" id gp? "{" (id ("(" list(ty) ")")? ";")+ "}"
         | "cap" id "(" list(field)? ")" ";"
         | "trait" id "{" ("fn" sig ";")+ "}"
         | "impl" Q "for" ty "{" (id block)+ "}" ;
field    = id ":" ty ;
gp       = "[" list(paramT) "]" ;
paramT   = id ":" ("type" | Q) ;
ty       = Q ("[" list(ty) "]")? | "[" ty ";" size "]" ;
size     = num | Q ;
sig      = id gp? "(" list(param)? ")" "->" ty ("!" Q)?
           ("requires" e ";")* ("fails" "." id "if" e ";")*
           ("ensures" e ";")* ("onerror" e ";")* ;
param    = ("mut" | "take" | "cap")? field ;
inv      = "invariant" e ";" ;
block    = "{" stmt* "}" ;
place    = id (("." id) | ("[" e "]"))* ;

stmt     = "let" id (":" ty)? "=" e ";"
         | "var" id (":" ty)? "=" e ";"
         | write | "do" e ";" | "assert" e ";"
         | "return" e? ";" | "fail" e ";"
         | "if" e block ("else" block)?
         | "while" e "bound" size inv* "decreases" e ";" block
         | "view" id "=" place "from" e "count" e block
         | "edit" place "before" e "{" write+ "}" "after" e ";"
         | "fork" "bound" size "{" job+ "}" "join" block ;
write    = "set" place "=" e ";" ;
job      = "job" id "=" Q "(" list(arg)? ")" ";" ;

e        = conj ("||" conj)* ;
conj     = cmp ("&&" cmp)* ;
cmp      = sum (("==" | "!=" | "<" | "<=" | ">" | ">=") sum)? ;
sum      = prod (("+" | "-") prod)* ;
prod     = unary (("*" | "/" | "%") unary)* ;
unary    = ("!" | "-" | "try" | "copy") unary | post ;
post     = atom (("." id) | ("[" e "]") | ("(" list(arg)? ")"))* ;
arg      = ("mut" | "take" | "cap") place | e ;
atom     = Q | num | "true" | "false" | "(" e ")"
         | "[" list(e) "]" | "." id ("(" list(e) ")")?
         | "make" ty "(" list(e)? ")"
         | "old" "(" e ")" | "result"
         | "all" "(" id "," size "," e ")"
         | "if" e "{" e "}" "else" "{" e "}"
         | "match" e "{" arm+ "}" ;
arm      = "." id ("(" list(id) ")")? "=>" e ";" ;
```

**One factoring detail is normative:** in `atom` the `.Tag` alternative ends after `id`. Its optional payload parentheses shown above are *the first call suffix of `post`*, not a second optional production. Equivalently, the literal LL(1) production is `atom ::= ... | "." id | ...`; `.Some(x)` builds `Apply(Tag(Some), [x])`. This matters: giving both productions ownership of `(` would make the displayed shorthand nonpredictive.

**Why one token suffices.**

- The scanner uses maximal munch for a fixed punctuation set (`:`, `::`, `=`, `==`, `=>`, etc.). It never splits tokens based on a binding. No strings, interpolation, layout tokens, or contextual keywords in the core.
- After optional `pub`, declaration FIRST sets are singleton distinct keywords. Imports start only with `use`. In a struct, fields start with `id`, invariants with `invariant`, and the list ends with `}`.
- Every statement starts with its own keyword; only `set` starts a `write`. There is no general expression statement. Statement `if` and value `if` are reached in different nonterminals. Both require braces; value `if` requires `else`. A statement’s optional `else` cannot start the next statement.
- A type starts with `id` or `[`. Only **type** context admits type application. In expressions `x[i]` is **always** indexing. Explicit generic call arguments do not exist. `make T(...)`, not `T {...}`, constructs records; `{` after a condition always opens its body.
- `mut`, `take`, and `cap` do not start expressions, so argument modes need no peek past the first token. `try` starts a unary expression, not a second call production. In `return`, `;` selects the empty alternative.
- At each precedence level the continuation operators are disjoint from those of its enclosing level and its delimiters. Suffix starters `.`, `[`, `(` cannot terminate a postfix expression in a valid surrounding production. The path continuation is `::`, not `.`. All optional lists distinguish their closing delimiter from FIRST(element). Clause keywords terminate contract expressions. There is no right operand parsed and then put back.

The parser consumes one token per advance, never rewinds, and never asks whether `x` names a type. Invalid calls, including calling a number, are rejected **after** parsing. Cap parse nesting at 128; each recovery consumes a token or returns to an enclosing delimiter. Flat enum patterns deliberately avoid a general pattern-matrix search: one arm per tag, exact payload arity, no guards, wildcard, or duplicate arms. For nested sums, nest `match`.

## 4. Storage and operational semantics

| Form | Meaning |
|---|---|
| `x: T` | Read an initialized place for the call. No copy implied. |
| `mut x: T` / `f(mut x)` | One exclusive place, initialized on entry and every ordinary exit, including failure. No implicit rollback. |
| `take x: T` / `f(take x)` | Transfer an owned initialized slot. The caller’s slot becomes uninitialized. |
| `cap p: C` / `f(cap p)` | Delegate one scoped authority. It cannot become ordinary data. |
| `view v = b from s count n { ... }` | Read-only byte window. Evaluate once, check `s <= b.len` then `n <= b.len - s`. Freeze the backing place until `}`. |

`bytes` is a read-parameter or lexical-view type, never a field, result, owned local, or job payload. A fixed byte array can supply a `bytes` parameter without copying. Durable parse results contain offsets and lengths, **not** views. A result offset applies to the input supplied; it is not an identity token for a subsequently modified buffer.

**Places, not pointers.** Open permissions left to right, keeping earlier arguments protected during evaluation of later ones. Track root and field path; a dynamic index conflicts with the entire indexed array for exclusivity. Distinct record fields are disjoint. Reborrowing suspends the parent’s conflicting access. Trie ancestor/subtree counters cost `O(events × path depth)`; depth is capped at 32. `swap(mut a[i], mut a[j])` is rejected even if an SMT solver might prove `i != j`. No addresses as values, hidden interior mutation, or escape analysis.

**Value costs.** Scalars and unit are implicitly copyable; copying an existing aggregate into an owned destination requires `copy`. Fresh constructors and call results initialize destinations directly. No copy-on-write, reference counts, or implicit deep clones. Array indices and lengths are `u32`. Numeric literals acquire the required operand type; if still unconstrained, an in-range literal defaults to `u32`. No variable undergoes implicit promotion. A prelude conversion such as `u32(x)` is checked. Arithmetic, indexing, conversion, and division retain their defined safety checks in development and release. Overflow and failed safety assertions abort, with no unwind or language-level handler. `&&` and `||` evaluate left to right and short-circuit.

**Resources.** Transitive ordinary data may be discarded; trusted resource types are linear. A moved resource must reach a consuming call or owned return on every ordinary exit. No overwriting a live resource, wildcard disposal, partial resource moves, or divergent initialization states at joins/back edges. In v0.1 there is no user-defined destructor or automatic cleanup: error-path cleanup has to appear before `fail`, or ownership must be returned in an error payload.

**Static first.** Arrays and records have fixed layouts; arrays have a positive compile-time length. Fields are in declaration order with natural alignment capped at 16; sums use an unsigned tag of the smallest standard width that fits and aligned payload storage. Padding is unobservable. No recursively sized types. Default storage is a bounded static image, frame, or caller slot. Startup may ask a host `InitAlloc` capability for a bounded backing region; failure is an explicit result. Seal initialization before running application entry points: no `InitAlloc` in their transitive signatures. Reuse slots inside existing storage rather than growing it. Pool handles, where needed, carry pool identity, slot, and generation; resolving requires the live pool, checked occupancy, and matching identity/generation. Retire a slot instead of wrapping its generation.

**Write boundaries.** Every direct write through `mut` must occur in `edit`; local `var` writes use `set`. An `edit` names one root, tests `before`, executes straight-line writes beneath it, restores the root’s declared invariant, and tests `after`. Both predicates must read the edited root; both checks remain on in production. The write list cannot call user functions, delegate a capability, take a view, suspend, or exit early. Invariants may be open inside the list and are not assumed there after a write. This is an assertion pair, **not** a rollback transaction. Delegating a `mut` place to another function instead delegates the responsibility for its write boundaries. A record’s defining module alone can construct it or write its fields; exported fields can be read. No direct `mut` delegation of a field of an invariant-bearing aggregate that could bypass the aggregate’s invariant.

## 5. Proof kernel

### Contracts have outcome semantics

- `requires P;` is an obligation of every caller, an assumption at entry.
- `fails .Tag if P;` is an **ordered entry-state decision table**: the first true row determines the error tag; if none is true, the function must succeed. A declared fallible function either gives no table (no outcome-classification guarantee) or lists every error tag exactly once. Payload correctness, if needed, belongs in `onerror`. Short-circuit evaluation means a later row may rely on earlier rows being false.
- `ensures P;` holds on **every success**; `result` is the success payload. `onerror P;` holds on **every error**; there `result` denotes the error enum. `old(e)` uses the function-entry environment. No implicit failure atomicity.
- `invariant P;` on a record is established at construction and restoration. On a loop it is proved at entry and each back edge. `decreases M;` is an unsigned natural rank; on a taken iteration it strictly decreases. Additionally prove the body cannot be entered with exhausted `bound N` fuel. A terminating loop that may require `N+1` iterations is **not** verified.
- `type Port = u16 where self > 0;` is a nominal refinement. Its constructor is the checked conversion `Port(x)`, not implicit solver-driven subtyping. Core specs may use `old`, `result`, and `all(i,N,P)`; `all` expands to the conjunction for `u32` constants `0..N-1`, with `N ≤ 32`, no nesting. Spec-only expressions never feed executable data.

**Logic.** One arithmetic interpretation: exact fixed-width bitvectors with signedness, plus *separate definedness goals* for checked operations. If the sum of two `u64` balances may exceed `u64.max`, specify conservation in `u128`; do not silently change the meaning of `+` in a contract. The logic is quantifier-free bitvectors, Boolean connectives, finite algebraic tags/products lowered to selectors, ground uninterpreted symbols, and extensional arrays with bitvector indices/values (**QF_AUFBV**). No integer/bitvector bridge, mathematical heap, recursive SMT definitions, unbounded quantifiers, or arbitrary program execution in specs. `store(a,i,x)` is the proof-only fixed-array update, subject to the same index obligation as writing `a[i]`. Array equality is element equality, not byte or padding equality; use canonical zero/default outside the declared index domain in the logical encoding. Views lower to backing-array identity, base and length, not a new heap.

Executable expressions in assertions are restricted to pure primitives, reads, and Boolean operators. Logical expressions in contracts additionally admit the spec built-ins. Contract terms must themselves be defined on the paths where evaluated. In particular, the verifier cannot prove a postcondition by letting its index go out of bounds.

**VC pipeline.** Checked MIR → passive SSA and shared branch predicates → one obligation per safety check, contract clause, invariant boundary, or rank check. At a loop head havoc modified locals, assume the invariant, and prove preservation and exit; do not enumerate iterations. Track hidden loop fuel as an iteration counter and prove the bound separately. Recognize `i = 0; ... set i = i + 1;` as an induction variable equal to the counter if that is its only update on every back edge; otherwise require a proof from supplied invariants/rank, including the sufficient rule `initial rank ≤ N` and `rank strictly decreases`. At calls, check preconditions, freshen only `mut` roots, split success/error, import the declared outcome contract. Capability operations are relations constrained only by the trusted provider contract, never by a particular simulated return.

Tier zero uses checked constant, range, equality, and read-after-write derivations. Remaining goals go to a budgeted bitvector/array solver. For the strict profile, lower ground array operations with read-over-write, congruence and fresh extensionality witnesses, then bit-blast to CNF. Accept a checked refutation of the negated goal; a solver’s `unsat` string alone is not an attestation. The lowering, type/ownership kernel, certificate checker, code generator, and declared host primitives are in the trust boundary. No user `assume`.

**Latency and caching.** Targets on the showcase plus a published corpus of ≤128-MIR-instruction functions: fresh proof **p50 ≤5 ms/function, p95 ≤25 ms/function**, individually reported by arithmetic width and array use. Not a worst-case theorem about SMT. Two background workers, 50,000 conflict budget per obligation, 25 ms interactive wall watchdog; cap at 32,768 shared term nodes per function before bit-blasting. Excess is `budget`, never success. Offline `bl verify` may raise resource budgets; unsupported logic stays unsupported.

1. Cache VC construction by normalized body MIR, signature, actual projections of callee/witness contracts, used layouts, and encoding version.
2. Cache a certificate by hash of the canonical obligation **including all hypotheses**, width/overflow semantics, and proof schema. Spans, comments, and file mtimes are separate. Coalesce identical in-flight hashes.
3. Revalidate certificates after checker changes. Negative/inconclusive outcomes carry solver, version, and budget; retry only on explicit request or changed search policy. An unchanged caller proof is not permission to ship a changed, uncertified callee.
4. `bl verify` succeeds only for a closed graph of checked bodies and witnesses plus an enumerated trusted-host manifest. `bl run` may run pending code with safety checks, but may not label it verified.

**Counterexample JSONL.** Stable UTF-8 byte ranges are half-open. Replay against source semantics before claiming a concrete failing execution. A loop-head model can instead be an *inductive countermodel*: evidence that the supplied invariant is insufficient, not evidence that a real input reaches that state.

```json
{"v":1,"code":"V-POST","status":"sat","kind":"replayed","fn":"ring::push","span":{"file":"ring.bl","bytes":[318,351],"ast":"push/ensures/1"},"clause":"r.len == old(r.len) + 1","input":{"r":{"head":0,"len":0,"buf":[0,0,0,0]},"x":7},"exit":{"tag":"Ok","r":{"head":0,"len":0,"buf":[7,0,0,0]}},"trace":["entry","fails.Full=false","edit","return"],"vc":"sha256:7d289cfd8408a42ecfcfb662552557d00b05a9694fc09ea6291aa8372a2f155a"}
```

Illustrative diagnostic for a mutant missing the length update and its corresponding after-check. `timeout`, `budget`, and `unsupported` have no invented witness. Source edits suggested as machine-applicable must be rechecked against the original source digest.

## 6. Errors, authority, concurrency and deterministic simulation

`T ! E` is a must-consume result with tags `.Ok(T)` and `.Err(E)`, where `E` is a closed nominal enum. `return v;` constructs success; `fail .Closed;` constructs an error. `try f(...)` propagates only the **same nominal error type**, with its exact post-state and ordinary resource-exit checks. Otherwise use an exhaustive `match`. A result cannot disappear through `do`, a dead binding, a discarded aggregate, or scope exit. `do` requires `unit`. There is no hidden `From` conversion or exceptional edge.

A `cap` declaration introduces a sealed authority class with immutable public metadata. Only the entry host can mint one from an explicit grant manifest. Neither a same-shaped record nor `make` constructs one. Effect signatures are the **actual named cap parameters**, not a second `uses` list: `cap grant: Debit` declares authority and `cap grant` at the call delegates it. No ambient authority, callback capture, effect inference across modules, or resumable handlers. Ordinary `mut` is a visible local state transition, not permission for external effects. `Clock`, `Rng`, `Disk`, `Net`, and `Task` are standard capability classes; adding a host operation requires a model, resource bound, and simulator implementation.

**Bounded parallelism is deliberately small.**

```bl
fork bound 2 {
  job a = checksum(left);
  job b = checksum(right);
} join {
  set combined = a + b;
}
```

- `fork` requires a `Task` parameter in the enclosing signature; exactly one is permitted there. It is the explicit scheduling operation. The job list is static, nonempty, and its length must not exceed the compile-time bound, at most 64. Allocate job frames, result slots and ready entries before starting any child. Jobs cannot themselves transitively fork in v0.1.
- Child input is an owned scalar, explicit aggregate `copy`, or `take`; no loan or view crosses into a child. Distinct host grants may be delegated exclusively for the duration. Do not delegate the same capability root twice. The host must not represent one exclusive resource as two independent grants.
- `join` is an explicit barrier. No parent code between launch and barrier, detached children, implicit cancellation, or automatic first-error policy. All children finish; names in the join block hold results in declaration order. Each fallible result must be consumed. No blocking channels in v0.1. Host operations available to jobs are bounded polls with explicit `Pending`/failure outcomes, never indefinite waits. A fixed buffer and a bounded next-round fork suffice for a pipeline.
- The import DAG, direct-call cycle check, and trait-leaf rule below exclude direct, mutual, and dictionary-mediated recursion. The build computes maximum stack and parallel workspace along call edges from frame sizes, using a sum for concurrently live child frames. Reject images above the manifest’s byte budget. This is a bound on language work/storage, not on a hostile OS’s scheduling latency.

**`bl test --sim --seed 42`.** The same checked program runs with simulator grants. One scheduler thread; schedule only at job launch, host-operation boundaries, and job completion. Ready jobs are sorted by stable spawn ordinal, then selected by a seeded choice among eligible jobs. Use versioned SplitMix64 streams derived from `(seed, test ID, spawn ordinal, capability ordinal)`; scheduler choices have a separate stream. Virtual time jumps to the earliest enabled timer. Network operations may drop, duplicate, delay, or deliver a bounded packet; disk writes distinguish buffered state from explicitly synchronized state; a crash discards unsynchronized writes according to the recorded model. No raw wall clock, environment lookup, pointer order, randomized collection traversal, or floating-point nondeterminism in this core.

Record build hash, simulator/model version, grants, event budget, and ordered `(site ID, eligible alternatives, choice)` records. `bl test --replay failure.simtrace` checks eligibility before applying each choice; shrinking removes choices and reruns the oracle rather than pretending a smaller seed is a smaller failure. A million-event default budget reports `simulation_budget`, not success or proof of deadlock. DST can falsify a protocol property for a trace; it cannot certify all schedules.

## 7. Typed comptime, traits and generics

```bl
trait Order {
  fn less(x: Self, y: Self) -> bool;
}
impl Order for Port {
  less { return u16(x) < u16(y); }
}
fn earlier[T: Order](a: T, b: T) -> T {
  return if Order::less(b, a) { copy b } else { copy a };
}
comptime fn twice(n: u32) -> u32 {
  return n + n;
}
const slots: u32 = twice(8);
```

A trait method inherits its parameter names, modes, result and contracts in the `impl`. The example promises **no ordering laws**: the compiler must not infer transitivity from the word `Order`. A declared `ensures` is a law the implementation must establish. Generic code can use only declared contracts at actual calls; no global quantified trait axioms. Trait methods in v0.1 are nongeneric leaves: primitives and bounded local control flow, no user calls, capability use, or fork. This sacrifices trait composition to close the indirect recursion hole without whole-program target search.

`[T: type]` admits a plain, discardable, copyable data type; `[T: Order]` additionally demands one exact nominal witness. Generic ABI arguments are capped at **256 bytes and alignment 16**. No generic resources, associated types, supertraits, overlapping or conditional impls, specialization by users, or fallback witnesses. The defining module of a concrete nominal type owns its `(trait,type)` entry; only the prelude supplies primitive entries. An unannotated call must determine each type parameter by matching declared parameter types to already known argument types. No search through return context, implicit type conversions, or candidate lists. Generic-to-generic calls may forward a parameter or use a closed type, not build an ever-growing type expression around a parameter.

**Debug:** emit one symbol per generic function in its defining module. Pass read-only descriptors `(size, alignment, method slots)`, opaque read-only addresses, and a caller-owned result slot. Compiler-created scratch for a bare `T` uses a 256-byte aligned-capacity slot (16-byte alignment); copy exactly `size` bytes. For compound local layouts involving `T`, compute a conservative fixed frame bound at definition time from the parameter maxima or reject it against the frame cap. No boxing, per-type body cloning, or user-fabricated descriptors. Instantiated aggregate layouts are interned metadata, not new compilations of function bodies.

**Release:** start with the same always-available generic symbol. Consider closed direct call sites in descending profile count, tie-broken by stable symbol ID. With no profile, use static call-site count. Clone only if a witness call or opaque copy can become direct; at most **four** clones per generic body, depth **two**, and total added MIR ≤ **25%** of unspecialized package MIR. Otherwise keep the dictionary call. One emitter per `(body hash, concrete types, witnesses, target ABI, optimization profile)`. Clones must preserve checks, allocation behavior, and control flow semantics; proofs are parametric, not silently weakened for specialized code.

**Comptime:** ordinary typed MIR evaluated by a hermetic interpreter, only for a `const` initializer or constant dependency. `comptime fn` takes and returns plain values; no capabilities, views into host memory, syntax values, declaration generation, or target IO. Check every branch before evaluation. No recursion; memoize by typed body, actual arguments, dependencies, and target layout. Limit to 10,000 MIR steps and 64 KiB working storage per initializer, one million steps per module. Exhaustion is a diagnostic, never a runtime fallback. Sizes in types and bounds are literals or previously resolved `u32` constants. **Typed constant computation is not generic body instantiation.**

For agents, `bl fmt` has one output; `bl doc --llm` emits signatures, contracts, bounds, and grants without bodies; `bl check --json` and `bl verify --json` use the same span convention. Measure verified pass@1 and total prompt, output, diagnostic, and repair tokens on matched tasks. Raw source character count would reward deleting the very contract an agent needs.

## 8. Three conformance programs and their proofs

Each listing is a complete library module. There are no omitted helpers, assumed user lemmas, unsafe blocks, or test-only axioms. The ring uses capacity four so its physical postcondition is readily inspected; the parser uses a 16-byte protocol maximum, not a machine-dependent limit.

### A. Bounded FIFO ring

```bl
pub struct Ring {
  buf: [u32; 4];
  head: u32;
  len: u32;
  invariant self.head < 4 && self.len <= 4;
}
pub enum Full { Full; }
pub enum Empty { Empty; }

pub fn empty() -> Ring
  ensures result.head == 0 && result.len == 0;
  ensures result.buf == [0, 0, 0, 0];
{
  return make Ring([0, 0, 0, 0], 0, 0);
}

pub fn push(mut r: Ring, x: u32) -> unit ! Full
  fails .Full if r.len == 4;
  ensures r.head == old(r.head);
  ensures r.len == old(r.len) + 1;
  ensures r.buf == store(old(r.buf), (old(r.head) + old(r.len)) % 4, x);
  onerror r == old(r);
{
  if r.len == 4 { fail .Full; }
  let n = r.len;
  let slot = (r.head + n) % 4;
  edit r before r.len < 4 {
    set r.buf[slot] = x;
    set r.len = n + 1;
  } after r.len == n + 1 && r.buf[slot] == x;
  return;
}

pub fn pop(mut r: Ring) -> u32 ! Empty
  fails .Empty if r.len == 0;
  ensures result == old(r.buf[r.head]);
  ensures r.head == (old(r.head) + 1) % 4;
  ensures r.len == old(r.len) - 1;
  ensures r.buf == old(r.buf);
  onerror r == old(r);
{
  if r.len == 0 { fail .Empty; }
  let n = r.len;
  let h = r.head;
  let x = r.buf[h];
  edit r before r.len > 0 {
    set r.head = (h + 1) % 4;
    set r.len = n - 1;
  } after r.len == n - 1 && r.head == (h + 1) % 4;
  return x;
}
```

**Proof.** Interpret the queue as `Q[j] = buf[(head+j)%4]` for `0 ≤ j < len`. No invariant about unoccupied slots is needed: all slots are initialized and unoccupied contents are unobservable through `pop`. `empty` establishes the invariant and the empty sequence. On successful push, `h,n ≤ 3`, hence `h+n ≤ 6`, the index is in `0..3`, and `n+1 ≤ 4`. The exact `store` postcondition preserves each older logical element: for `j<n<4`, `n-j` is between one and three and therefore not divisible by four. The new element is at logical index `n`. On successful pop, `1 ≤ n ≤ 4`, `h+1 ≤ 4`; no underflow, overflow or invalid read occurs. The new logical index `j` denotes the old index `j+1` by modular addition; the result is exactly the old first element. Both error exits precede the first write. This proves FIFO order across wraparound, not just counter safety.

### B. Capability-scoped ledger transfer

A ledger has two distinct named balances and one direction of transfer. This intentionally small state machine exposes every changed balance. A host grant authorizes one ledger identity and a per-transfer ceiling; it is **not** a lifetime spending budget.

```bl
pub cap Debit(ledger_id: u32, ceiling: u64);
pub struct Ledger {
  id: u32;
  source: u64;
  target: u64;
}
pub enum TransferError {
  Denied;
  Zero;
  Funds;
  Overflow;
}

pub fn open(id: u32, source: u64, target: u64) -> Ledger
  ensures result.id == id && result.source == source && result.target == target;
{
  return make Ledger(id, source, target);
}

pub fn transfer(cap grant: Debit, mut l: Ledger, n: u64) -> unit ! TransferError
  fails .Denied if grant.ledger_id != l.id || n > grant.ceiling;
  fails .Zero if n == 0;
  fails .Funds if n > l.source;
  fails .Overflow if n > u64.max - l.target;
  ensures l.id == old(l.id);
  ensures l.source == old(l.source) - n && l.target == old(l.target) + n;
  ensures u128(l.source) + u128(l.target) ==
          u128(old(l.source)) + u128(old(l.target));
  onerror l == old(l);
{
  if grant.ledger_id != l.id || n > grant.ceiling { fail .Denied; }
  if n == 0 { fail .Zero; }
  if n > l.source { fail .Funds; }
  if n > u64.max - l.target { fail .Overflow; }

  let a = l.source;
  let b = l.target;
  edit l before n <= l.source && n <= u64.max - l.target {
    set l.source = a - n;
    set l.target = b + n;
  } after l.source == a - n && l.target == b + n;
  return;
}
```

**Proof.** Let the entry balances be `a,b`, and `M=2⁶⁴−1`. Each rejected row returns exactly its tag before mutation. Falling through gives a matching grant, `0<n≤ceiling`, `n≤a`, and `n≤M−b`. Hence `0≤a−n≤M` and `0≤b+n≤M`; the two checked machine operations equal ordinary subtraction and addition. The edit changes only those fields. Both sides of the conservation clause are at most `2M < 2¹²⁸`, and `(a−n)+(b+n)=a+b`. No alias hypothesis about two caller-supplied account pointers is necessary. `open` constructs an in-memory value; it does not establish global uniqueness of ledger IDs or authorize committing that value to storage. A persistence adapter would separately need a storage grant and a uniqueness contract.

### C. Bounded binary frame parser

Wire format: one unsigned length byte `n`, followed by **exactly** `n` seven-bit payload bytes; `0 ≤ n ≤ 16`. Return an offset/count descriptor. Reject a missing header, oversized declaration, mismatched physical length, or high-bit payload byte, in that order.

```bl
pub struct Frame {
  first: u32;
  length: u32;
  invariant self.first == 1 && self.length <= 16;
}
pub enum FrameError {
  Missing;
  Oversize;
  Length;
  Data;
}

pub fn parse(src: bytes) -> Frame ! FrameError
  fails .Missing if src.len == 0;
  fails .Oversize if src[0] > 16;
  fails .Length if src.len != 1 + u32(src[0]);
  fails .Data if !all(k, 16, k >= u32(src[0]) || src[1 + k] <= 127);
  ensures result.first == 1 && result.length == u32(src[0]);
  ensures result.first + result.length == src.len;
  ensures all(k, 16, k >= result.length || src[result.first + k] <= 127);
{
  if src.len == 0 { fail .Missing; }
  let n = u32(src[0]);
  if n > 16 { fail .Oversize; }
  if src.len != 1 + n { fail .Length; }

  view payload = src from 1 count n {
    var i: u32 = 0;
    while i < n bound 16
      invariant i <= n;
      invariant all(k, 16, k >= i || payload[k] <= 127);
      decreases n - i;
    {
      if payload[i] > 127 { fail .Data; }
      set i = i + 1;
    }
  }
  return make Frame(1, n);
}
```

**Proof.** The ordered table is important: `src[0]` is evaluated only after excluding an empty input, and the `.Data` row only after establishing `src.len=1+n` and `n≤16`. The view therefore exists and `payload[k]=src[1+k]` for `k<n`. At loop entry `i=0`, so the prefix invariant is vacuous. On a taken iteration `i<n≤16`, making the read safe. A high byte witnesses the failed conjunction at `k=i`. Otherwise the old prefix plus the just-checked byte establishes the invariant for `i+1`; that addition is at most 16. The natural rank `n−i` starts at most 16 and falls by exactly one on every back edge. Thus even a valid maximum-size frame cannot exhaust the bound with its guard still true. Normal exit gives `i=n`; the invariant becomes the entire success predicate. No returned value contains the view, and no caller input is mutated on either outcome.

**Shipping criterion.** First make these modules and their single-fault mutants a gate: wrong ring slot must fail FIFO framing, omitted credit must fail conservation, and an off-by-one payload read must fail bounds or termination verification. Then gate cold and edit latency on representative modules, not just these examples. A language that meets its speed target by accepting any of the three mutants has missed the point of Proposal B.