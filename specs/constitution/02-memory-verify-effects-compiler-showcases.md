# BiggerLang v0.1 Constitution — Part 2: Memory, Verification, Concurrency, Compiler & Showcases

*Mode: draft plan (normative spec). This part continues `01-syntax-grammar-types.md`, and every snippet follows Part 1 §§2–3.*

*Error-code prefixes: `O` ownership/exclusivity, `K` linearity, `G` ghost, `V` verification, `S` simulation. Other prefixes are as in Part 1.*

*`G1-#n` and `G2-#n` refer to blockers in Audits 09 and 10.*

## §5. Memory, Ownership, Value Semantics, Views & Linear Resources

### 5.1 Parameter Modes & Zero Lifetimes (R16, R29)
- **`in`** is the default mode. The value is immutable for the whole call. It is passed by value (≤ 16 B) or by read-only pointer; §5.3 makes the choice unobservable.
- **`inout`** is exclusive copy-in/copy-out, implemented by reference. The argument type must equal the parameter type exactly (§4.4).
- **`take`** moves ownership.
  - Using a value after it has moved is K030.
  - `copy e` duplicates a non-linear value, so after `take copy x`, `x` is still usable.
  - Copying a linear value, or consuming one the caller does not own, is K031.
- **Receiver mode** is the mode declared on `self`; the call `x.m(…)` implies it.
- **Zero lifetimes.** There is no lifetime syntax and there are no stored references.
  - Only two kinds of result outlive their expression: `from p` results, and `-> inout`/`-> cap` results bound by `with`.
  - `p` stays loaned until the result's last use. This is checked by one intraprocedural pass, without SMT.
- **Type parameters** can only be instantiated with non-linear types (K010). Containers that are polymorphic over linear types are std-only (`@affine`). See §7.4 for the more specific `Spsc` diagnostic.

### 5.2 Layout, Stack Budget, Result Slots, `alloc.make`, No FFI (R67, R71, G2-#10)
- **Layout.** Fields are laid out in declaration order with natural alignment and are never reordered. There is no `@repr(C)`, no packed layout and no user FFI. Wire formats use explicit codecs.
- **Stack budget.** `value_stack_max = 64 KiB` applies to every by-value object, local, temporary and parameter copy. It is enforced as T070, checked per instantiation. Frame sizes feed the resource summaries in §8.2.
- **Result slots.** A literal or call in tail, `return` or `let` position is built directly in its destination.
- **Guaranteed single-binding NRVO.** If every return path yields the same local `v`, or a literal built from such locals, then `v` lives in the caller's result slot. No temporary is created and nothing is copied.
- **Heap construction.** `alloc.make(init) -> Box[T] ! AllocErr` evaluates `init` directly into the new heap block, never on the stack. It is mandatory for values above 64 KiB. `Box` is linear and is released with `alloc.free(take b)`.

### 5.3 Law of Exclusivity (R29, R30, G2-#9)
1. **Loan sets.** Each call forms one loan set. Each `scope` also forms one, covering all of its spawns.
   - Index expressions in argument places are evaluated once, left to right, then frozen.
   - A later argument cannot mutate a root that an earlier argument has loaned.
2. **Path overlap** is decided statically, without SMT.
   - `r.f` and `r.g` are disjoint, so split borrows such as `f(inout s.a, inout s.b)` are legal.
   - `r` overlaps every path that starts with `r.`.
   - `a[i]` overlaps `a[j]` unless both indices are distinct literals. Use `a.swap(i, j)` from std otherwise.
3. **O001.** An `inout` loan on any path of root `r` conflicts with every overlapping `in`, `inout` or `from r` loan.
4. **O002.** An `inout` sub-place of a struct that declares an `invariant` is legal only in that struct's defining module. It adds a restoration VC (§6.5). Outside the defining module, fields can only be read (R28).

### 5.4 Second-Class Views, Borrowed Returns, Projections (R61, G2-#8)
- **`view struct`** (for example `pub view struct Line { pub bytes: [u8], pub no: u32 }`) is second-class. It must not be stored in a non-view type, returned without `from`, passed to `spawn`, or passed by `take` (O010).
- **Borrowed returns.** A result of type `-> [u8] from src` (see §9c) stays valid only while the root of `src` is not mutated.
- **Projections.** `fn last(inout self) -> inout Frame from self` can only be consumed as `with inout f = out.last() { f.kind = 7; }`.
  - `out` is fully frozen inside the block.
  - The parent's invariant is asserted at the closing `}`.
- **O003.** A `pub` function returning `-> inout … from self` is forbidden on a struct that declares an `invariant`.

### 5.5 Pools, Branded Handles, Standard Collections (R63, R70)
- **`Pool[T, const N]` and `Handle`.**
  - Each `Pool.new()` mints a fresh ghost brand.
  - A `Handle` is 8 bytes and non-linear. It carries the brand as a ghost field, plus a runtime generation.
  - `get`, `set` and `remove` each have `requires h.brand == p.brand`, so mixing up handles from two pools is a proof error.
  - A stale generation returns `.None`. A slot whose generation counter would wrap is retired.
- **`Vec[T]`** is linear and has a fixed capacity, set by `Vec[T].with_capacity(cap alloc, n)`.
  - `push` returns `void ! Full`.
  - There is no hidden reallocation.
  - `v.free(cap alloc)` releases it.
- **`HashMap[K, V, const N]`** uses inline open addressing.
  - Keys must implement `Eq + Hash`; float keys are banned.
  - The hash is SipHash-1-3 with a fixed all-zero key.
  - **Iteration follows insertion order**, kept in a dense side array.
  - Entries are accessed through `with inout v = m.entry(k) { … }`.

### 5.6 Linear Resources, `defer`/`errdefer`, Ownership State Machine (R69)
- **Consumption.** A `linear struct` must be consumed exactly once on every ordinary exit (K030). It can be consumed by `take`, by `return`, by `join`, or by `let S { … } = x;` inside its defining module.
- **Ordinary exits** are: the tail expression, `return`, `fail`, `try` propagation, and `break`/`continue` that cross a defer. A trap is not an ordinary exit.
- **States**, tracked per path by Tier 0:
  - `Owned` allows `in`, `inout`, `take`, `defer` and `errdefer`.
  - `defer … take x …` moves `x` to `Reserved`. Only `in` and `inout` are then allowed, and the defer consumes `x` (defers run LIFO).
  - `errdefer … take x …` moves `x` to `ErrReserved`. `in` and `inout` are allowed, plus exactly one explicit `take` on the success path. Failure exits run the errdefer. A failure exit still reachable after that explicit `take` is K032.

```bl
fn copy_file(cap fs: Fs, src: str, dst: str) -> void ! IoErr {
    let r = try fs.open(src);
    defer fs.close(take r);
    let w = try fs.create(dst);
    errdefer fs.remove(take w);
    try fs.pipe(r, inout w);
    fs.commit(take w);
}
```

## §6. Native Formal Verification & SMT Semantics

### 6.1 Contract Clauses, Well-Formedness, `old`, Default Failure Frame (R31, R32, G2-#2, G2-#5)
- **Clauses.**
  - `requires` is checked at every call and assumed on entry.
  - `ensures` covers the success path; `result` names the return value.
  - `ensures err` covers the failure path; `error` names the `E` value.
  - `invariant` is used on structs (§6.5) and loops.
  - `decreases` is allowed only on `ghost fn`, `lemma` and `while`.
- **Left-to-right well-formedness (V009).** Each clause must be well-formed: spec-call argument ranges hold, callee `requires` hold, and indices are in bounds.
  - Check each `requires` from earlier `requires` only; check each postcondition from established `requires` and earlier postconditions on the same exit path.
  - For example, `ensures self.at(self.count - 1) == v` is well-formed when it comes after `ensures self.count == old(self.count) + 1`.
- **`old(e)`** is the value of `e` at function entry, after parameter binding. Inside a loop invariant it still means function entry. A `take` parameter mentioned in a postcondition denotes its entry value.
- **Spec equality.** In specs, `==` on a generic `T` is logical identity and needs no `Eq` bound.
- **Post-defer checking.** `ensures`, `ensures err` and the invariants of `inout` parameters are checked after every `defer` and `errdefer` has run.
- **Exact default failure frame.** Each `inout x` gets an implicit `ensures err x == old(x)`. The frame is dropped only if `x`, or a projection `x.…`/`x[…]`, appears **outside** every `old(…)` in some `ensures err`.
  - `ensures err old(self.count) == N` keeps the frame.
  - `ensures err out.count <= FRAMES_MAX` drops it.

### 6.2 Exact Arithmetic, Bit-Vectors & LIA (R23, R26, R41, R44, G2-#7, G2-#10)
- **Specs** compute over mathematical `int`. Machine values enter specs together with their range facts.
- **Executable operators** keep every §4.2 VC and every runtime trap.
- **Runtime contract checks** run in debug builds and under `--sim`. Default release builds check `requires` only.
  - These checks use **statically widened exact arithmetic**, at most 128 bits wide, with the width found by interval analysis.
  - A clause that needs more than 128 bits is proof-only, and `bl audit` lists it.
  - Quantifiers, reducers and ghost functions without `@fuel` run as bounded loops.
- **`old(e)` snapshots** hold only scalar or projected values. Under a quantifier, the whole projected range is snapshotted.
  - Snapshots live in a per-call scratch arena (`old_scratch_max = 1 MiB`), **never on the execution stack**.
  - Lower an aggregate failure frame to equality of its leaf projections, snapshotting entry values in scratch; if any required snapshot cannot be materialized, classify the clause as proof-only. This includes snapshots that would overflow the arena.
- **Default encoding is LIA**, plus arrays, uninterpreted functions and datatypes.
  - Multiplying two variables gets only sign and monotonicity axioms.
  - Signed `/` and `%` truncate; they are encoded by case splits on sign.
  - Signed `>>` is floor division.
- **Normalization applies to unsigned operands only**, with constant `k`:
  - `x >> k` becomes `x div 2^k`;
  - `x & (2^k-1)` becomes `x mod 2^k`;
  - `(a << k) | b` becomes `a*2^k + b`, but **only after** the VCs `0 <= b < 2^k` and `a*2^k < 2^W` are proved.
  - A side condition that fails is reported as V010, and goals that depend on it are suppressed.
- **`@bits`** encodes the whole function as bit-vectors, for widths ≤ 64. Spec `int` terms inside such a function use width `2W+2`. Needing more is V012.

### 6.3 Decidable Core, Spec Calls, Reducers, Quantifiers, Fuel (R24, R38, R39, G1-#5, G2-#3)
- **Decidable core.** Quantifier-free LIA with arrays, uninterpreted functions and datatypes, plus the forms below. There are no triggers.
  - Every VC ends as `proved`, `refuted` (with a counterexample) or `unproved`.
  - The core is sound but may be incomplete.
- **Spec calls** may call ghost functions, lemmas, and pure executable functions (only `in` parameters, no caps).
  - The call's argument ranges and the callee's `requires` must be discharged **first**. Otherwise the call is V009 and supplies **no** postcondition and **no** body.
  - Once they are discharged, the callee's certified contract may be used.
  - Unfolding the callee's body additionally requires the body's safety VCs.
- **Reducers.** `@sum(i in lo..hi: e)` and `@count(i in lo..hi: p)` have type `int`, and `e`/`p` may project fields. Their axioms are certified once, in the std proof corpus:
  - **empty:** an empty range gives 0;
  - **split:** a range can be split at any `m` in `lo..=hi`;
  - **point update:** apply the point-update shortcut only after proving all summands except `k` unchanged; count predicates as 0/1. After `a[k] = v` or `a[k].f = v`, the reducer then changes by `new(k) - old(k)` when `lo <= k < hi`, and by 0 otherwise;
  - **disjoint-field frame:** writing `a[k].g` leaves any reducer that reads only `a[_].f` unchanged, when `f != g`;
  - **repeat literal:** for a constant summand `c` over a valid repeated projection, the sum is `max(0, hi - lo) * c`.
- **Bounded quantifiers.** `forall(k in r: p)` and `exists(k in r: p)`.
  - Goals are skolemized.
  - Hypotheses get exactly one round of instantiation at the ground index terms of the VC.
  - An `exists` goal needs a ground witness.
- **Recursive proofs.** Every recursive `ghost fn` or `lemma` cycle requires a proved well-founded `decreases` measure; `@fuel(k)` limits ghost-function SMT unfolding only. After `k` unfoldings per VC, the function is uninterpreted.

### 6.4 Ghost Non-Interference (R27)
- **G001.** No value derived from ghost state may flow into an executable variable, field, argument, index, return value or `fail`.
- **G002.** Executable code must not call a `ghost fn`. A `lemma` call is a ghost statement.
- **G003.** Ghost code must not write executable places, use caps, allocate, or trap.
- **G004.** Ghost code must be pure and must terminate. Recursive cycles require a proved well-founded `decreases` measure (§6.3).
- **G005.** In an executable `while`, the guard, the `bound`, and any `decreases` used to derive fuel must not mention ghost variables, ghost fields, ghost calls, or spec-only forms (`@sum`, `@count`, quantifiers). G005 takes precedence over T062 for forbidden ghost forms.
- **G006.** Ghost state is erased. It must never affect layout, `@size_of`, derives, `Eq`/`Hash`, control flow or scheduling.

### 6.5 Struct Invariant Points & Deep Element Invariants (R28, G2-#4)
- **Assumed:**
  - on entry, for every `in` and `inout` parameter;
  - **deeply**, on every element or field read through an `in` or `inout` place, so `frames.items[k].body` carries `Span`'s invariant;
  - after a call, for every `inout` argument.
- **Asserted (V008):**
  - at every struct literal;
  - on element writes `a[i] = v` and `a[i].f = v`;
  - after a defining-module sub-place write to an `inout` root, at the next restoration point:
    - before that root is passed to a call or spawn;
    - at every ordinary exit, including `fail`;
    - at the closing `}` of a `with inout` block.
- **Between restoration points**, the invariant may be temporarily broken.
- A write invalidates the affected enclosing invariants for every ownership mode; re-establish them before any invariant-dependent read, transfer, call, spawn or return, and never assume a dirty invariant.

### 6.6 Proof Tiers, VC Cache Key, No `assume`, Certified Erasure (R21, R22, R37, R73)
- **Tier 0** runs in `bl check`, without SMT. It checks types, modes, exclusivity, linearity states, literal bounds, W1–W5 and the G rules.
- **Tier 1** runs in `bl verify`: parallel, incremental SMT, one query per VC, with deterministic resource limits instead of wall-clock limits.
- **Tier 2** is explicit `lemma` items.
- **There is no `assume`.** `@trusted` is std-only and is listed by `bl audit`.
- **VC cache key.** Each VC is cached under a content hash of:
  - the normalized VC;
  - every unfolded body, contract and law projection it used;
  - the layouts;
  - the arithmetic mode;
  - the encoder, solver and checker versions and options.
- **Certified erasure** happens only in `bl build --release --verified`, and only if the entire closed transitive obligation graph is certified.
  - If any obligation is uncertified, the build fails and lists the gaps. There is no partial erasure.
  - Checks at the cap boundary are never erased.
  - A plain `--release` build keeps every check.

### 6.7 Agent-Actionable Counterexample JSON (R59)
- Each diagnostic is at most about 200 tokens.
- Arrays are sparse: only touched indices appear, and `"*"` stands for the rest.
- Integers near a boundary print symbolically, e.g. `"N-1"`, `"2^64-1"`, `"FRAMES_MAX"`.
- Spans give the line plus a byte range.
- At most two `bl fix` hints are included.

```json
{"v":1,"code":"V003","fn":"frame.parse_all","at":{"f":"frame.bl","l":61,"b":[1840,1853]},
 "goal":"ensures err out == old(out)","why":"default failure frame","path":[48,57,59],
 "cex":{"out.count":{"old":"2","now":"0"},"out.items":{"0":{"body.hi":"4"},"*":"_"}},
 "fix":[{"op":"add_clause","text":"ensures err out.count <= FRAMES_MAX"}]}
```

## §7. Errors, Lexical Linear Capabilities, Concurrency & Bit-for-Bit DST

### 7.1 Error Unions (R55, R62, R66, R75)
- **`T ! E`** results are must-use (T040). `E` must be an enum.
- **Spread.** `enum StreamErr { ..FrameErr, TooMany }` includes every tag of `FrameErr`.
- **Tag identity** is `(name, payload_type)`. A duplicate name is R032.
- **`try` widening** is allowed only if every tag of the source exists in the target with the same identity. Otherwise it is T080.
- **Multiple `try`s** in one expression run strictly left to right. In `f(try a(), try b())`, if `a` fails then `b` never runs.
- **`.expect("why")`** on `?T` or `T ! E` creates a VC (V011). If the VC is unproved, the call traps at runtime. `bl audit` lists every `expect` with its reason string and proof status.

### 7.2 Sealed Second-Class Capabilities (R56, R77, R78, G2-#13)
- **Bundles** are caps with sub-cap fields, e.g. `pub cap App { net: std.net.Net, clock: std.time.Clock }`.
- **Caps are sealed.** They cannot be constructed, stored outside cap fields, copied or compared. They can be returned only through `-> cap`, and passed only in `cap` mode.
- **Exclusivity is path-sensitive.** `cap app.net` and `cap app.clock` may be lent at the same time, to two parameters or to two jobs. `cap app` overlaps `cap app.net`; an overlapping loan is O020.
- **Lexical attenuation.** `with cap one = app.net.only(host) { … }` seizes `app.net` and every overlapping path for the whole block. `app.clock` remains usable inside it.
- **Manifest.** `bl.toml [grants]` binds leaf caps. The host rejects any manifest whose **leaf** grants are not pairwise disjoint (S001).

### 7.3 Structured Concurrency (R79, G2-#9, G2-#11)
- **Syntax.** `scope cap t { spawn a = f(…); … } join { … }`. `t` must be a held `Tasks` cap, and it is seized for the whole scope.
- **Jobs.** A scope launches 1–64 static spawns of named functions. There is no cancellation, and the parent is suspended until `join`.
- **Results.** Spawn names are visible only in `join`, and `join` must consume every linear result.
- **Loans.**
  - All spawn arguments form one loan set (§5.3, §7.2).
  - Views and `from` results never cross a spawn (O010).
  - **O004:** sibling jobs may take disjoint `inout r.f1` and `inout r.f2` only if `r`'s type declares no `invariant`.
- **Traps under `--sim`.** When a job traps:
  - its siblings run to completion;
  - the host model reclaims every simulated resource of the scope;
  - the run ends with `simulation_trap(job_ordinal, span)`, and `join` is never entered.
  
  A trap in a native build aborts the process.

### 7.4 Non-Blocking `Spsc[T, const N]` (R80, G2-#12)
- **`Spsc[T, N].open(cap alloc) -> Chan[T, N] ! AllocErr`.** `Chan` is a `linear struct` with fields `pub tx: Tx[T, N]` and `pub rx: Rx[T, N]`. It declares no invariant, so its two ends can go to sibling jobs.
- **Non-blocking operations.** `tx.try_send(v) -> bool` and `rx.try_recv() -> ?T`. Neither blocks, and there is no `select`.
- **K012.** `T` must not be linear, so buffered items can be dropped when the channel is closed. For a linear `Spsc` element, report the more specific K012 instead of K010.
- **Lifecycle.** The ends are passed `inout` to the jobs, and the parent closes the channel after `join`.

```bl
fn pump(cap tasks: Tasks, cap alloc: Alloc) -> u64 ! AllocErr {
    var ch = try Spsc[Msg, 64].open(cap alloc);
    var n: u64 = 0;
    scope cap tasks {
        spawn p = produce(inout ch.tx);
        spawn c = consume(inout ch.rx);
    } join {
        n = u64(p) + u64(c);
    }
    Spsc.close(take ch, cap alloc);
    n
}
```

### 7.5 Host-Driven Bounded `step` (R72)
- There is no `forever`.
- A service exposes `pub fn step(inout s: S, cap io: App) -> Progress ! E`. Each call does bounded work, e.g. `for i in 0..STEP_EVENTS_MAX { … }` with `let .Some(ev) = io.net.poll() else { return .Idle; };`.
- The host or the simulator owns the outer loop, its pacing and shutdown.

### 7.6 Bit-for-Bit Deterministic Simulation: `bl test --sim --seed N` (R36, R81)
- **D1.** Execution is single-threaded. The next job is the one with minimum `(virtual_time, spawn_ordinal)`, where ordinals are static, in source order.
- **D2.** Only the scheduler advances virtual time.
- **D3.** Randomness comes from separate SplitMix64 streams keyed by `(seed, test_id, spawn_ordinal, cap_ordinal, stream_kind)`.
- **D4.** There are no ambient effects. Every cap is bound to a simulator model.
- **D5.** Every model is verified against its cap contracts, and conformance-tested (`bl test --conformance`).
- **D6.** Faults are drawn only from the `fault` stream, and every fault is traced.
- **D7.** The canonical float mode (§4.3) is used, and is re-pinned at host boundaries.
- **D8.** Hash keys are fixed, and iteration follows insertion order.
- **D9.** No behavior depends on addresses. Allocators always pick the lowest free slot.
- **D10.** `Spsc` results depend only on the schedule.
- **D11.** Traps are job-local, and resource exhaustion is a value returned by the model.
- **D12.** Integer semantics are total and layouts are fixed, so x86_64 and ARM64 runs are identical.
- **D13.** Comptime is hermetic. The trace header records the compiler, source and manifest hashes.
- **D14.** The `.simtrace` file logs every scheduling, RNG and fault decision.
  - `--replay F` is bit-exact.
  - `--sim --check` runs each seed twice and compares the trace hashes.
- **D15.** Solver and cache results never change code outside `--release --verified`. Sim builds lower the same checked MIR as other builds (§8.3).

## §8. Go-Speed Compiler Architecture, Layout-Descriptor ABI & Budgets

### 8.1 Single-Pass Forward Frontend (R46, R47)
- **Pipeline:**
  1. lex;
  2. LL(1) parse, with zero backtracking, no symbol lookup, no comptime, and a nesting cap of 128 (P090);
  3. resolve;
  4. first-order typing, modes and Tier 0;
  5. checked MIR;
  6. codegen.
- **No SMT in `bl check` or `bl build`.**
- **Parallelism.** Packages are processed in parallel in DAG order. Items within a package are processed in parallel once their signatures are known.

### 8.2 Latency Budgets & Honest BPE Token Protocol (R50, R52, R53)
All budgets are measured on the published reference machine.
- **Cold builds:** faster than 200k LOC/s, i.e. **≤ 390 ms per 100k LOC** for a debug `bl build`.
- **Warm rebuilds:** **under 50 ms at p95** from save to a *runnable* replacement. The budget covers:
  - reparsing and rechecking;
  - **reverse-edge recomputation of resource summaries** (frame size, stack depth, `may_call_witness`, caps used, instantiation budgets);
  - codegen;
  - **atomic publication** by rename.
  
  If any budget is exceeded, publication fails.
- **Honest token counts.**
  - Counts use a pinned public BPE vocabulary, whose hash is recorded.
  - They are measured on `bl fmt` output, contracts included.
  - They are compared against Go and Rust programs that pass identical tests, and the raw counts are published.

### 8.3 Layout-Descriptor Debug ABI (R48, R49, G1-#7)
- **Debug builds** compile each generic body once and pass it a hidden layout descriptor: size, alignment, offsets, and copy/eq/hash entry points.
- **Generic-sized locals** live in an aligned frame extension computed at function entry. The **whole** extension is capped at 4 KiB (C021).
- **Release builds** monomorphize. Each distinct instantiation key counts against `instantiations_max` (default 4096) and `instantiation_bytes_max` (default 64 MiB).
  - Exceeding either budget is C020, raised before publication.
  - There is no fallback to cloning or to the heap.
- **Debug and default release builds lower the identical checked MIR.** Every trap and contract check is inserted before lowering.

## §9. Three Complete, Grammar-Exact, Formally Verified Showcase Programs + Conformance Gate

**Private fields in `pub` contracts.** A `pub` contract may mention private fields of types defined in its own package. Outside that package, those fields are opaque, read-only terms: callers can match them but never write them.

### §9a `RingBuf[T, const N: Cap]`

```bl
pub type Cap = u32 where self > 0 && self <= 1_048_576;

pub enum RingErr { Full, Empty }

pub struct RingBuf[T, const N: Cap] {
    items: [T; usize(N)],
    head: u32,
    count: u32,
    invariant self.head < N && self.count <= N;
}

impl[T, const N: Cap] RingBuf[T, N] {
    pub fn new(fill: T) -> Self
        ensures result.count == 0
    {
        Self { items: [fill; usize(N)], head: 0, count: 0 }
    }

    pub fn len(self) -> u32
        ensures result == self.count
    {
        self.count
    }

    fn slot(self, i: u32) -> u32
        requires i < N
        ensures result < N
    {
        let j = self.head + i;
        if j >= N { j - N } else { j }
    }

    pub fn at(self, i: u32) -> T
        requires i < self.count
    {
        self.items[usize(self.slot(i))]
    }

    pub fn push(inout self, take v: T) -> void ! RingErr
        ensures self.count == old(self.count) + 1
        ensures self.at(self.count - 1) == v
        ensures forall(k in 0..old(self.count): self.at(k) == old(self.at(k)))
        ensures err old(self.count) == N
        ensures err error == .Full
    {
        if self.count == N {
            fail .Full;
        }
        let s = self.slot(self.count);
        self.items[usize(s)] = v;
        self.count += 1;
    }

    pub fn pop(inout self) -> T ! RingErr
        ensures self.count == old(self.count) - 1
        ensures result == old(self.at(0))
        ensures forall(k in 0..self.count: self.at(k) == old(self.at(k + 1)))
        ensures err old(self.count) == 0
        ensures err error == .Empty
    {
        if self.count == 0 {
            fail .Empty;
        }
        let v = self.at(0);
        self.head = if self.head + 1 == N { 0 } else { self.head + 1 };
        self.count -= 1;
        v
    }
}

@test
fn ring_fifo() {
    var r = RingBuf[u32, 4].new(0);
    r.push(take 10).expect("empty ring has room");
    r.push(take 20).expect("one of four used");
    let a = r.pop().expect("two queued");
    assert a == 10;
    assert r.len() == 1;
}
```

*Why the VCs hold:*
- **`slot`.** `Cap` is assumed for `N` (§4.4), so `j < 2^21` and nothing overflows.
- **`push`.** Its second `ensures` is well-formed because the first one comes before it. FIFO order follows because distinct `k < N` map to distinct slots.
- **Error paths.** Both error paths mention `self` only inside `old`, and both fail before any mutation, so the default frame `self == old(self)` holds.
- **`pop` with `N == 1`.** It is safe because the next head is computed inline, not through `slot(1)`.
- **`expect` calls.** Their VCs follow from `ensures err old(self.count) == N`.

### §9b `Ledger`

```bl
pub const ACCOUNTS_MAX: usize = 1024;
pub const BALANCE_MAX: u64 = 1_000_000_000_000;

pub enum TransferErr { NoSuchAccount, SameAccount, Insufficient, Overflow, Denied }
pub enum ExecErr { ..TransferErr, JournalFull }

pub cap Auth {
    fn approves(cap self, src: usize, dst: usize, amount: u64) -> bool;
}
pub cap Journal {
    fn append(cap self, src: usize, dst: usize, amount: u64, at: u64) -> bool;
}
pub cap Clock {
    fn now(cap self) -> u64;
}

struct Account {
    id: u32,
    balance: u64,
    invariant self.balance <= BALANCE_MAX;
}

pub struct Ledger {
    accounts: [Account; ACCOUNTS_MAX],
}

pub linear struct Grant {
    src: usize,
    dst: usize,
    amount: u64,
}

pub ghost fn total(l: Ledger) -> int {
    @sum(i in 0..ACCOUNTS_MAX: l.accounts[i].balance)
}

pub fn genesis(seed: u64) -> Ledger
    requires seed <= BALANCE_MAX
    ensures total(result) == seed
{
    var accounts = [Account { id: 0, balance: 0 }; ACCOUNTS_MAX];
    for i in 0..ACCOUNTS_MAX
        invariant @sum(k in 0..ACCOUNTS_MAX: accounts[k].balance) == 0
            && forall(k in 0..ACCOUNTS_MAX: accounts[k].balance == 0)
    {
        accounts[i].id = u32.exact(i);
    }
    accounts[0].balance = seed;
    Ledger { accounts }
}

fn validate(l: Ledger, src: usize, dst: usize, amount: u64) -> void ! TransferErr
    ensures src < ACCOUNTS_MAX && dst < ACCOUNTS_MAX && src != dst
    ensures l.accounts[src].balance >= amount
    ensures l.accounts[dst].balance + amount <= BALANCE_MAX
{
    if src >= ACCOUNTS_MAX || dst >= ACCOUNTS_MAX {
        fail .NoSuchAccount;
    }
    if src == dst {
        fail .SameAccount;
    }
    if l.accounts[src].balance < amount {
        fail .Insufficient;
    }
    if BALANCE_MAX - l.accounts[dst].balance < amount {
        fail .Overflow;
    }
}

fn apply(inout l: Ledger, src: usize, dst: usize, amount: u64)
    requires src < ACCOUNTS_MAX && dst < ACCOUNTS_MAX && src != dst
    requires l.accounts[src].balance >= amount
    requires l.accounts[dst].balance + amount <= BALANCE_MAX
    ensures total(l) == old(total(l))
{
    l.accounts[src].balance -= amount;
    l.accounts[dst].balance += amount;
}

pub fn authorize(
    l: Ledger,
    cap auth: Auth,
    src: usize,
    dst: usize,
    amount: u64,
) -> Grant ! TransferErr {
    try validate(l, src, dst, amount);
    if !auth.approves(src, dst, amount) {
        fail .Denied;
    }
    Grant { src, dst, amount }
}

pub fn execute(
    inout l: Ledger,
    take g: Grant,
    cap journal: Journal,
    cap clock: Clock,
) -> void ! ExecErr
    ensures total(l) == old(total(l))
{
    let Grant { src, dst, amount } = g;
    try validate(l, src, dst, amount);
    if !journal.append(src, dst, amount, clock.now()) {
        fail .JournalFull;
    }
    apply(inout l, src, dst, amount);
}
```

*Why the VCs hold:*
- **`genesis`.**
  - The loop writes only `.id`, so the disjoint-field frame axiom preserves the `@sum` invariant. The repeat-literal axiom gives a sum of 0 on entry.
  - `accounts[0].balance = seed` is a point update. Its element-invariant VC is `seed <= BALANCE_MAX`.
  - NRVO builds the 16 KiB array directly in the caller's slot.
- **`apply`.** It is package-private, so outside callers can't bypass the `Grant` flow. Its `requires` rule out `u64` overflow, and its two point updates sum to `-amount + amount`.
- **`execute`.**
  - `g` is consumed before any exit.
  - `try` widens `TransferErr` to `ExecErr` through the spread.
  - Every `fail` happens before `apply`, so the implicit `ensures err l == old(l)` holds.

### §9c `FrameParser`

```bl
pub const HEADER_LEN: usize = 4;
pub const PAYLOAD_MAX: usize = 1024;
pub const FRAMES_MAX: usize = 256;

pub enum FrameErr { Short, TooLong, BadSum }
pub enum StreamErr { ..FrameErr, TooMany }

struct Span {
    lo: usize,
    hi: usize,
    invariant self.lo <= self.hi && self.hi - self.lo <= PAYLOAD_MAX;
}

struct Frame {
    kind: u8,
    body: Span,
    next: usize,
}

pub struct Frames {
    items: [Frame; FRAMES_MAX],
    count: usize,
    invariant self.count <= FRAMES_MAX;
}

pub fn frames_new() -> Frames
    ensures result.count == 0
{
    let z = Frame { kind: 0, body: Span { lo: 0, hi: 0 }, next: 0 };
    Frames { items: [z; FRAMES_MAX], count: 0 }
}

fn checksum(src: [u8], lo: usize, hi: usize) -> u8
    requires lo <= hi && hi <= src.len
{
    var acc: u8 = 0;
    for i in lo..hi {
        acc = @wrap_add(acc, src[i]);
    }
    acc
}

fn be16(hi: u8, lo: u8) -> usize
    ensures result <= 65_535
{
    (usize(hi) << 8) | usize(lo)
}

fn parse_frame(src: [u8], at: usize) -> Frame ! FrameErr
    requires at <= src.len
    ensures result.next <= src.len && at < result.next
    ensures result.body.hi == result.next
{
    if src.len - at < HEADER_LEN {
        fail .Short;
    }
    let len = be16(src[at + 1], src[at + 2]);
    if len > PAYLOAD_MAX {
        fail .TooLong;
    }
    let lo = at + HEADER_LEN;
    if src.len - lo < len {
        fail .Short;
    }
    let hi = lo + len;
    if checksum(src, lo, hi) != src[at + 3] {
        fail .BadSum;
    }
    Frame { kind: src[at], body: Span { lo, hi }, next: hi }
}

pub fn parse_all(src: [u8], inout out: Frames) -> void ! StreamErr
    ensures forall(k in 0..out.count: out.items[k].body.hi <= src.len)
    ensures err out.count <= FRAMES_MAX
    ensures err forall(k in 0..out.count: out.items[k].body.hi <= src.len)
{
    out.count = 0;
    var at: usize = 0;
    while at < src.len
        invariant at <= src.len
        invariant out.count <= FRAMES_MAX
        invariant forall(k in 0..out.count: out.items[k].body.hi <= src.len)
        decreases src.len - at
    {
        if out.count == FRAMES_MAX {
            fail .TooMany;
        }
        let f = try parse_frame(src, at);
        at = f.next;
        out.items[out.count] = f;
        out.count += 1;
    }
}

pub fn payload_bytes(frames: Frames, src: [u8], k: usize) -> [u8] from src
    requires k < frames.count
    requires frames.items[k].body.hi <= src.len
    ensures result.len <= PAYLOAD_MAX
{
    let b = frames.items[k].body;
    src[b.lo..b.hi]
}
```

*Why the VCs hold:*
- **`be16`.** The shift loses no bits. The packing VC `usize(lo) < 2^8` licenses rewriting the result as `hi*256 + lo`, which is at most 65 535.
- **`parse_frame`.** `src.len - at >= 4` bounds all header indices, and `len <= PAYLOAD_MAX` discharges the invariant of the `Span` literal.
- **`parse_all`.**
  - The loop invariant together with the guard bounds the index in `out.items[out.count]`.
  - The point update preserves the `forall`.
  - The `decreases` measure is executable (T062, G005), and it strictly decreases because `at < f.next`.
  - The explicit `ensures err` mentions `out` outside `old`, which drops the false default frame `out == old(out)`.
  - `Frames`' invariant is restored at every exit.
- **`payload_bytes`.** The deep element invariant (§6.5) gives `lo <= hi` and `hi - lo <= PAYLOAD_MAX`.

### §9d Conformance Gate & Single-Fault Mutant Matrix (R45, G1-#1)
- **Gate.** `bl test --conformance` runs `bl fmt --check`, `check`, `verify` and every `@test` on §9a–9c, unmodified. `verify` must report zero `unproved`.
- **Mutant rule.** Each mutant applies exactly one edit. It passes only if its **first** diagnostic, in deterministic source order, carries the designated code. Any earlier diagnostic, or a different code, fails the gate.

| # | Single edit | Must fail with |
|---|---|---|
| M01 | 9a `Cap` bound → `<= 4_294_967_295` | V004 `self.head + i` in `slot` |
| M02 | 9a swap the first two `ensures` of `push` | V009 `at` argument range |
| M03 | 9a `pop` head update → `self.head = self.slot(1);` | V001 `i < N` (cex `N = 1`) |
| M04 | 9a insert `self.head = 0;` before `fail .Full;` | V003 frame `self == old(self)` |
| M05 | 9a `push`: `fail .Full;` → `fail .Empty;` | V003 `error == .Full` |
| M06 | 9a test `RingBuf[u32, 4]` → `RingBuf[u32, 0]` | C010 |
| M07 | 9c `@wrap_add(acc, src[i])` → `acc +% src[i]` | L010 |
| M08 | 9b delete `l.accounts[dst].balance += amount;` | V002 in `apply` |
| M09 | 9b move `apply(…);` above the journal `if` | V003 frame `l == old(l)` |
| M10 | 9b `ExecErr` drops `..TransferErr` | T080 at `try validate` |
| M11 | 9b `take g: Grant` → `g: Grant` | K031 |
| M12 | 9b delete `try validate(…);` in `execute` | V001 `apply` requires |
| M13 | 9b replace `accounts[0].balance = seed;` with `accounts[0].balance = 0;` | V002 `total(result) == seed` (`seed = 1`) |
| M14 | 9c replace `out.items[out.count] = f;` with `out.items[out.count + FRAMES_MAX] = f;` | V005 destination index |
| M15 | 9c delete both `ensures err` of `parse_all` | V003 frame `out == old(out)` |
| M16 | 9c `at = f.next;` → `at = at;` | V007 |
| M17 | 9c `@wrap_add(acc, src[i])` → `acc + src[i]` | V004 |
| M18 | 9c `be16`: `<< 8` → `<< 7` | V010 `usize(lo) < 2^7` |
| M19 | 9c delete the second `requires` of `payload_bytes` | V005 slice bounds |
| M20 | 9c `forall(k in …: …)` → `forall k in …: …` | P001 expected `(` |
| M21 | 9c drop `;` after `fail .TooMany` | P001 expected `;` |
| M22 | 9c replace `decreases src.len - at` with `decreases @count(j in at..src.len: true)` | G005 (takes precedence over T062 for forbidden ghost forms) |
| M23 | 9c add `impl Span { pub fn hi_mut(inout self) -> inout usize from self { self.hi } }` | O003 |

**V-code legend:**

| Code | Meaning |
|---|---|
| V001 | call precondition |
| V002 | postcondition |
| V003 | failure postcondition or default frame |
| V004 | arithmetic |
| V005 | bounds |
| V006 | loop invariant |
| V007 | termination |
| V008 | struct invariant |
| V009 | well-formedness |
| V010 | normalization side condition |
| V011 | `expect` |
| V012 | `@bits` width |
| V013 | dependent type obligation (Π/Σ/indexed refinement) |
