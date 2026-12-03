# Adversarial Audit 07: Concurrency, Capabilities & DST

Proposal C is not a concurrency design. It is an ambient capability pointer plus closures, and its own quorum example is a data race and a deadlock. Proposal A has the right bans (no closures, no `select`, linear `Join`, typed `Cancelled`) and then unsounds them with an ambient bundle, auto-dropped joins, and a scheduler key mixed with user entropy. Proposal B is the only shape that can support bit-for-bit `--seed 42`: sealed `cap` parameters, exclusive delegation, a static `fork bound`, no blocking channels, no cancellation edges, separate RNG streams, logged choices. B still fails attenuation, host-grant aliasing, abort-versus-linear cleanup, and the host-model holes below. v0.1 should take B's concurrency skeleton and the rules in §5. Anything weaker will not replay.

## 1. Capability escape and attenuation

Second-class means: not a value. It cannot appear in a struct, enum, array, tuple-like record, return slot, channel, closure environment, `defer` payload, generic type argument, or comparison. A lexical `with` is not that discipline unless the parent is linearly seized and every use site names the narrowed token.

### A — ambient bundle, shadowing contradiction, spawn bypass

A calls capabilities second-class (`proposal-a-verification-first.md:637`) and then implements them as a trait name plus a register-sized bundle (`:643`). That is an ambient authority pointer, not a linear token.

- **Attenuation does not seize the parent.** `with Net = Net.only(DB_HOST)` (`:639`) constructs a filter. It does not `take` the parent. `Arena.over(take buf)` (`:475`, `:639`) seizes storage; `Net.only` does not. The outer bundle still exists. Any code that captured the entry bundle keeps full `Net`. One instance per trait per scope (`:641`) only hides the outer name. It does not revoke it.
- **Spawn reads the wrong instance.** `:637` says a capability cannot be passed to `spawn` except through the child's `with` clause. `:661` says the child's set must be a subset of the caller's, and that capabilities cannot be passed. Those sentences contradict. The child is a function item, so the only interpretation of "subset" is "copy the caller's bundle in." Nothing says the copy is the attenuated binding rather than the function-entry bundle. This program is legal under the text and is an escape if the runtime copies the entry bundle:

```bl
fn parent() with Net, Task {
    with Net = Net.only(DB_HOST) {
        with s = Task.scope() {
            let h = s.spawn(dial_metadata) // dial_metadata: with Net
            try s.join(take h)
        }
    }
}
```

- **Handler values are ordinary expressions.** `WithBind = Ident "=" ExprNS` (`:327`). `SimClock.at(0)` is a value. Nothing seals the carrier. If `SimClock` has inherent methods, `let c = SimClock.at(0); c.now_ns()` bypasses `with` entirely. Second-class is a property of the name `Clock`, not of the object.
- **The shadowing ban forbids the attenuation syntax.** Predeclared names cannot be shadowed (`:72`, `:137` lists `Clock`). `with Clock = …` rebinds `Clock`. Either every attenuated block is a compile error, or the most dangerous names in the language are exempt from the no-shadowing rule. A does not say which.
- **Two children, one `Net`.** `replicate_pair` (`:648–655`) spawns two jobs under `with Net, Task`. Either this violates "one instance per trait" or both children alias one mutable `inout self` clock/net object (`:626–628`). A's framing encodes a capability as a single abstract state `Journal₀ → Journal₁` (`:530`). That relation is false as soon as two tasks hold it.
- **`defer` is an untyped capture.** `defer Alloc.free(take b)` (`:478`) closes over a capability and a linear block. A never checks that the deferred expression's capabilities outlive the defer, or that the expression is re-checked at block exit rather than registration. A defer registered inside `with Alloc = Arena…` and attached to an outer block (A does not define which block `defer` belongs to beyond "scope exit", `:106`) runs after the arena is reset.
- **Bearer tokens.** Banning storage of the capability does not ban `Clock` methods from returning a `u64` cookie that another API treats as authority. `@capability trait` (`:642`) can mint first-class rights. No rule forbids it.
- **`@trusted` / `std.sys` (`:67`, `:802`) is an FFI backdoor** out of the capability set. One syscall that calls `gettimeofday`, `getrandom`, or `connect` is an untracked effect.

### B — no escape, and almost no attenuation either

B's `cap` parameter (`:126`, `:178`) is the right sort. The host alone mints it. `make` cannot. It is not a return type (signatures return `ty` only, `:77`). Struct fields cannot be `cap` (`:71`). Function pointers are banned (`:27`), so there is no closure to capture one. Trait methods cannot take caps (`:218`). That closes the escape A and C leave open.

The holes that remain:

- **User code cannot attenuate.** "Only the entry host can mint" (`:178`) means a library that receives `cap net: Net` must hand over the whole grant or nothing. There is no `Net.only` that `take`s the parent and returns a narrower cap. Least privilege is a manifest comment, not a type.
- **Exclusive use is stated only for `fork`.** "Do not delegate the same capability root twice" sits under the fork bullet (`:192`), not under ordinary calls. `f(cap grant, cap grant)` is not rejected by any rule written down. Sequential `f(cap grant); g(cap grant)` is fine. Simultaneous aliasing is the bug.
- **The host may alias under the type system.** "The host must not represent one exclusive resource as two independent grants" (`:192`) is an obligation on a trusted program the compiler does not see. Two `Disk` grants pointing at the same directory are well-typed and race. `InitAlloc` (`:137`) has the same shape: seal is only "no `InitAlloc` in the transitive signature." A second grant that aliases the backing region is still usable after seal.
- **Metadata is readable (`grant.ledger_id`, `:178`, ledger example).** "Immutable" is prose. `edit`/`set` are not explicitly forbidden on cap fields. A callee that can write `ceiling` inverts attenuation.
- **Caps cannot ride in error payloads** (they are not `ty`). That is safe only because fork borrows the cap for the job's duration (`:192`) and returns it at `join` even on `fail`. B should say that borrow is not a move into the job frame. It does not. If an implementer moves the cap in, a failing job has no legal way to return it (`:135`: no destructor, cleanup must be explicit or be in the error payload).

### C — the escape is in the grammar

C says "second-class lexical capabilities" (`:535`) and then:

- Function types carry `UsesClause` and are ordinary types (`:209`). A struct field can be `fn() uses [Net]`. That is a storable capability reference. It contradicts §4.1.
- `PostfixTail ::= '.' 'spawn' Block` (`:290`) and `s.spawn { … }` (`:559–564`) are closures. The comment says they cannot capture mutable locals (`:560`). It does not mention `__cap_ctx` (`:538`), which is a pointer to a stack table. The closure captures that pointer or it cannot call `send_packet`.
- **`with` does not cover `scope`.** This is well-typed under C's grammar and is use-after-revoke or full-authority restore, depending on whether the table is restored in place:

```bl
scope s {
    with Net = Net.only(hosts: ["10.0.0.12:5432"], bytes_max: 65_536) {
        s.spawn { try sync_replica(batch) }  // captures __cap_ctx
    } // attenuated frame popped; task still live
}
```

- **Synchronous closures are still captures.** `nodes.update(h, |inout n| { … })` (`:396`) and `catch |e|` (`:274`, `:561`) are environments. "Cannot outlive the lexical frame" (`:364`) is a comment. The grammar has no region. `Pool.update` is not forbidden from storing the closure.
- **`Shared[T]` and `Chan[T, N]` are generic.** Nothing stops `T` from being a function type with `uses`, or a struct of bearer cookies. "Deeply immutable" (`:573`) is not "unprivileged."
- Attenuation (`:541–544`) is an expression binding, same unsealed-carrier bug as A. `Alloc.FromArena(scratch)` (`:542`) aliases `scratch`, which the parent still holds and `defer scratch.free()`s (`:406–407`). Children of a spawn inside that `with` can outlive the free.

## 2. Structured concurrency and cancellation

### A — cancel drops linear results, and bounded channels deadlock

What A gets right: jobs are function items (`:661`), views do not cross, `Join` is linear (`:398`, `:663`), `Cancelled` is a named error that "cannot be swallowed silently" (`:665`), `Tx`/`Rx` are `@unique` (`:666`), there is no `select` (`:667`).

What breaks:

- **Scope exit drops linear payloads.** On `try`/`fail`/`return`, the scope cancels in reverse spawn order and "discharges the outstanding `Join` obligations" (`:664`). Discharge means the join result is destroyed without `s.join`. If the child already finished and returned a `linear` file handle or `Grant`, that value is implicitly dropped. That contradicts `@linear` (`:398`). The example (`:652–653`) uses `try s.join` on the first handle, so the second join is on this path whenever the first fails.
- **Cancel is not a CFG edge.** Linearity is checked on source paths (`:398`). `Cancelled` is injected at suspension points (`:665`). Unless those edges are inserted into MIR before the linear checker and weakest-precondition pass, every proof about "consumed on every path" is false. A never says they are inserted.
- **No cancel poll in `bound forever`.** Cancel is cooperative and only at `join` / `send` / `recv` / `sleep` / I/O (`:665`). A child in `while c bound forever` (`:61`) that never hits one of those points never observes cancel. The parent's scope exit waits forever. The loop bound does not fire while the task is parked, and `forever` is the documented way to write an event loop.
- **Cleanup can block.** Reverse-order cancel of a sibling blocked on `send` requires `errdefer` to put a linear token back. If that `errdefer` also `send`s, and the receiver is the sibling being cancelled, teardown deadlocks. A has no non-blocking `try_send` and no poison operation.
- **All-blocked-on-send is a user-level deadlock.** `Task.chan[Msg, 64]` (`:666`) with `send` that waits: parent in `join`, every child in `send`, nobody in `recv`. No deadlock rule. No detector. `bl test --max-events` (`:702`) does not say the run fails. Contrast B `:198`. A hung sim is a pass until a wall-clock CI timeout, and a wall-clock timeout is not a `.simtrace`.
- **Task count is unbounded.** Spawn is not `fork bound N`. A loop of `s.spawn` has a dynamic trip count. Stack depth is computed for the acyclic call graph (`:493` area, `:4.7`), not as the sum of concurrently live child frames. Channels have comptime capacity (`:42`). Tasks do not.
- **No `select` plus blocking `recv` is a fake win.** The merger task (`:667`) that must wait on two channels has to block on one. That is a stuck task that ignores the other channel and ignores cancel until that `recv` returns. The missing tie-break did not go away. It moved into user code, where DST cannot see it as a single schedule point.
- **Partial commit.** Cancel between two `send`s delivers the first message. There is no cross-task atomicity. `ensures fail` is per function (`:513`).

### B — the only closed concurrency story, with an abort hole

`fork bound N` (`:84`, `:183–194`): static job list, `N ≤ 64`, frames and ready slots allocated before any child starts, no transitive fork, no parent code between launch and join, no detached children, no implicit cancel, no first-error policy, no blocking channels, host ops are `Pending` polls. Workspace is the sum of live child frames (`:194`). A failed sibling runs to completion and returns a result the join block must consume (`:193`). Linear resources stay on a real CFG edge. This is the v0.1 model.

Remaining breaks:

- **A trap is not an edge.** Overflow and failed asserts abort the process with no unwind (`:133`). One job's overflow kills the other job while it holds a linear resource. The linear checker does not run on abort. In sim, a trap must be a job-local failed outcome, not process death, or DST cannot observe the sibling and production leaks the underlying host resource.
- **`Pending` until `bound` aborts.** A poll loop that never sees `Ready` hits `BoundExceeded` and aborts rather than `fail` (`:133`, `:193`). Liveness bugs become defects. The loop bound and the sim event budget (`:198`) are different counters. A tight poll burns the sim budget and reports `simulation_budget` even when the protocol is idle-correct. That is a false failure, and it trains people to raise the budget until the bug stops reproducing.
- **No compensation story.** Because siblings are not cancelled, a job that already completed a host op cannot be undone by a sibling's `fail`. B is honest that this is the parent's problem (`:193`). It is also unprovable in the per-function VC pipeline (`:155`): fork interleavings are not obligations.
- **v0.1 cannot express a pipeline except by "next-round fork"** (`:193`). That is acceptable. Smuggling channels back in to avoid it reopens A's deadlock.

### C — the example is the bug

`broadcast_quorum` (`:550–567`):

- **Aliased channel.** `acks` is created in the parent, `acks.send` runs in every child, and the parent calls `acks.count()` after the scope. The channel was not `take`n. `:573` says tasks communicate only by moving owned values or sharing immutable `Shared[T]`. The example does neither. `Chan` is shared mutable state. On a production scheduler that is a data race; in a single-threaded sim it is an implicit atomic whose interleaving is unspecified.
- **Scope/channel deadlock.** The parent cannot `recv` until the scope barrier (`:566`). Children `send` and block when the buffer is full. `requires peers.len <= 16` (`:552`) is not a theorem that the number of `send`s is `≤ N` of `Chan[u32, 16]`. Seventeen peers, or two sends each, and the ready set is empty. C has no `simulation_deadlock` outcome.
- **Cancel is swallowed by construction.** `:572` injects implicit `Cancel` at `send`. The example handles it with `catch |e| { 0 }` and `catch |e| {}` (`:561–562`). `:531` forbids dropping `T ! E` and then offers `catch` as the swallow hatch. A's "cannot be swallowed silently" rule is absent. Lost acks are a quorum bug written in the proposal's own showcase.
- **Implicit `Cancel` is non-modular.** A function verified without `Task` gains a new error edge when called under `uses [Task]`. Its `ensures` does not mention `Cancel`. Either `Clock.sleep` is always fallible, in which case `Cancel` exists with no canceller and is ignorable, or its signature changes with the caller's ambient `uses`, which cannot be checked from `.blmeta` alone.
- **Unbounded fan-out.** `for i in 0..peers.len { s.spawn … }` (`:556–564`). The `16` is a precondition on one function, not a language bound. No frame sum. No ban on nested `scope`.
- **Last-drop of `Shared[T]`.** `copy msg` (`:558`) aliases. If `Shared` is a refcount, the task that drops the last reference runs the destructor. Which task that is depends on the schedule. That is implicit `Drop`, which A bans (`:65`) and C does not, and it is a hidden schedule point.
- **`bound forever`** (`:108`, `:244`) has the same non-preemption hole as A.

## 3. DST leaks

"All nondeterminism is capability-gated" (A `:672`, C `:577`) is false in every proposal. B (`:196–198`) is the only one that names streams, schedule points, and the budget-is-failure rule. It is not yet a closure.

| # | Source | A | B | C | Why `--seed 42` diverges |
|---|---|---|---|---|---|
| 1 | Per-process keyed hash (SipHash-style seed) | `@derive(Hash)` (`:770`) with no seed rule | No `Hash` derive | `@derive(Hash)` (`:645`, `:652`) | Bucket iteration and HashDos seeds change every process. "Insertion-ordered maps" (A `:674`) and "collection iteration order is fixed" (C `:577`) are slogans until keyed hashes and bucket walks are illegal. |
| 2 | Pointer / ASLR order | "Unobservable addresses" (`:674`), but the bundle is a pointer (`:643`) | Banned as values (`:131`); debug ABI still passes "opaque read-only addresses" (`:222`) | `__cap_ctx` pointer (`:538`); addresses never banned | Two fresh processes (the only honest `--check`) disagree if any map, log, or generic dictionary orders by address. A's in-process double run (`:706`) can miss this: both runs share the address space. |
| 3 | Scheduler / user RNG coupling | Sort key is `(virtual_time, task_seq, rng_tiebreak)` (`:710`). Which RNG is not said | Separate SplitMix64 streams `(seed, test ID, spawn ordinal, capability ordinal)`; scheduler stream is distinct (`:196`) | `SimRng.new(seed: 0xC0FFEE)` inside the test (`:581`) | A: one extra `Rng.below` changes who runs. C: `--seeds 10000` does not vary a hardcoded seed. Fault RNGs in `SimJournal.flaky(200_000)` (A `:681`) and `ChaosNet.new(drop_pct: 5)` (C `:583`) name no stream. |
| 4 | Tie-break at equal virtual time | `rng_tiebreak` mixed into the key (`:710`) | Seeded choice among a list sorted by spawn ordinal, choice logged (`:196`, `:198`) | Virtual-time wheel, no total order (`:577` area) | Two `sleep(d)` completions. Consensus split votes flip. C does not record eligible alternatives. Seed-only replay cannot reconstruct them. |
| 5 | `f32`/`f64` payload and libm | IEEE-754, no FMA, no fast-math (`:674`). `f32`/`f64` are primitives. Transcendentals, NaN payloads, `−0`, MXCSR/FTZ/DAZ unmentioned | No float prelude (`:44`). "No floating-point nondeterminism in this core" (`:196`) | Strict IEEE, no FMA (`:113`). Same holes as A | `sin`/`log` differ across libm versions. NaN payloads are not unique. Auto-vectorized reductions reassociate even "strict" floats. A pure function that calls `f64.sin` breaks "no `with` means deterministic" (A `:41`, `:636`) and breaks spec-as-exec. |
| 6 | Parallel float reduction | Join order is source order only if the parent joins sequentially (`:652–653`) | `a + b` in declaration order (`:186`) — safe only because there are no floats | Channel merge order is the schedule (`:562`) | Same seed, different association, different bits. |
| 7 | FFI / `@trusted` / io_uring | `std.sys` and `@trusted` (`:67`, `:802`) | User FFI banned (`:27`). Host ops must have a model (`:178`) | "Identical machine signatures" for io_uring and the sim (`:538`) | Kernel completion order, worker threads, `getrandom`, and vDSO time are outside the seed. C's identical-signature claim is false. |
| 8 | Wall clock, panic PCs, `Log` | `Log` is a capability (`:137`). Traps "abort with a structured report" (`:620`) with no schema. `--check` hashes the event log (`:706`) | No `Log` cap. Abort still unspecified (`:133`) | `Log` cap (`:537`). `abort("reason")` (`:531`) | A timestamp, pointer, or PC in the report changes the hash on every run and across ASLR. |
| 9 | `readdir`, inode, mtime, ephemeral port, DNS, TCP segmentation | `SimDisk` / `SimNet` named (`:672`), semantics not | Packet drop/dup/delay/deliver; buffered vs synced disk; crash drops unsynced writes (`:196`). No directory order, no ports, no segmentation | `ChaosNet` percentages (`:583`). No byte-vs-message rule | Filesystem order and the host port allocator are not a function of the seed. A memcpy of a packet is not a message boundary. |
| 10 | Padding bytes | `@repr(C)` allowed (`:802`). Encode derive (`:770`) does not say field-wise | "Padding is unobservable" (`:137`). Array equality is not byte equality (`:151`) | `@repr` not banned. `Codec` derive (`:645`) unspecified | Hashing or writing a struct image leaks unzeroed padding. Stable across a run, unstable across allocators. |
| 11 | Production vs sim threads | Single-threaded claim (`:710`) | Schedule points listed: launch, host op, completion (`:196`). One thread | Sim is one thread; production is io_uring (`:538`) | A race C's sim cannot represent is a production race. Relaxed atomics on `acks.count` are not SC. |
| 12 | Contract and quantifier evaluation | Specs execute in sim (`:709`). Bounded quantifiers execute (`:518`) | Specs do not run as user events | Not said | If a quantifier iteration consumes the event budget or the user RNG, editing `ensures` changes the schedule. |
| 13 | Solver portfolio | Z3 ∥ CVC5 (`:578`). First `sat` wins | Budget failure is not success (`:157`). No portfolio race described | Portfolio race (`:423`) while claiming no Mariposa seed instability (`:456`) | Not the program trace, but `bl verify --json` is not reproducible. A wall-clock race between solvers changes the witness. |
| 14 | Swarm isolation | `--jobs 16 --swarm` (`:702`) with no isolation rule | Stream keyed by test ID (`:196`) | `--swarm` (`:588` area) | Parallel sims that share a port space, a global log, or a seed counter flake. |
| 15 | Shrinking | "Shrinking on the trace" (`:704`), algorithm unspecified | Deletes logged choices and reruns the oracle. Rejects "smaller seed means smaller bug" (`:198`) | `--shrink` delta-debug (`:588` area), seed vs trace ambiguous | Re-seeding is not replay. |
| 16 | Budget exhaustion | `--max-events` (`:702`), exit status unspecified | `simulation_budget`, not success (`:198`) | Not said | A livelocked poll is a green test under A and C. |
| 17 | Deadlock | Parked `send` (`:666`), no outcome | No blocking wait (`:193`), so the empty-ready case is a stuck poll until bound | Parent barrier vs `send` (`:566`) | Empty ready set and no enabled timer must be `simulation_deadlock`, a failed trace. Wall-clock kill produces no trace. |
| 18 | Inner `with` overrides the harness | Harness binds signature caps (`:699`); body rebuilds `SimJournal` / `SimClock` (`:680–682`) | Program does not name sim types. The harness swaps grants (`:196`) | Test constructs `ChaosNet` itself (`:581–584`) | A and C tests are not the production wiring. Their fault RNG is not `--seed`. |
| 19 | Codegen | Release specializes handlers (`:643`) | Release clones must preserve semantics (`:224`) | Release monomorphizes (`:7.2`) | `--sim` on a debug build and replay of a release build differ on float contraction and on whether checks are schedule points. The build hash must cover codegen flags, not just source. B records a build hash (`:198`). A records one on replay (`:704`) and does not say it covers flags. |
| 20 | Cooperative blind spot | Faults "at the capability layer" (`:710`), schedule points not listed | Explicit and short (`:196`) | Not listed | A TOCTOU between two host calls is visible only if both are schedule points. A straight-line burst of `now_ns` that does not yield stalls virtual time. B is the specification to copy. |

`select` tie-break, specifically: A bans the keyword (`:667`) and leaves the tie-break to `rng_tiebreak` (`:710`) plus whatever order the merger polls in. C has no `select` and has many waiters on one `Chan`, which is an unspecifed `select`. B has no channels, so the only ready-set is the job set, and it is logged (`:198`). v0.1 does not get a `select`. The scheduler ready set is the only multi-wait, and its total order is specified in §5.

## 4. What is static, what is only DST

**Static, and only if the rules in §5 hold.**

- Place exclusivity and the absence of shared mutable aliases. A `:490` and B `:131` can claim this. C `:573` cannot: the quorum example aliases `acks`.
- Linear consumption on every ordinary edge, including `fail` and `try`. True for B's jobs because there is no injected edge (`:135`, `:193`). True for A and C only after cancel edges, if any, exist in MIR. False for A's auto-discharged `Join` (`:664`). False across process abort (`B:133`, `A:620`, `C:531`).
- Effect purity: no `with` / no `cap` means no host op. A's claim (`:636`) is false while `@trusted` (`:67`) and float transcendentals exist. B's claim is false only if the host manifest aliases grants (`:192`).
- Termination of sequential code: bounded loops, no user recursion. Not termination of a task parked on `send`. Not termination of `bound forever` (`A:61`, `C:108`).
- A static bound on concurrent work: B's `fork bound` plus summed frames (`:191`, `:194`) only.
- Sequential framing of `inout` state and of a capability used by exactly one resuming thread. A's `Journal₀ → Journal₁` (`:530`) is sound only under that restriction. It is not a rely-guarantee and it does not survive `replicate_pair`.

**Not static. DST can falsify one trace. It cannot certify the property.** B is the only proposal that says this (`:198`).

- Deadlock and livelock.
- Fairness and equal-timer tie-breaks.
- Exactly-once delivery, partial send plus failure, torn disk writes, crash after buffered write (B's model at `:196` is necessary and still not a proof).
- Linearizability and quorum agreement. C's `assert cluster.linearizable_history()` (`:586`) is a dynamic oracle. It is not a theorem. A's contracts-as-oracles in sim (`:709`) are the same kind of check, and they are the right use of `ensures`. They do not replace an inductive protocol proof.
- Host-model fidelity. B `:155`: capability ops in the VC are the trusted contract, never a particular simulated return. If the model is richer than production, DST reports fiction. If it is poorer, DST misses the bug. Nothing in A, B, or C requires a conformance run of model against a real host.
- Byzantine behavior beyond the fault vocabulary actually implemented. "faults=all" (A `:702`) with an unimplemented fault is a green run.

**Verifier versus sim, a separate determinism bug.** A `:578` and C `:423` race two SMT solvers and take the first `sat`. That witness is wall-clock nondeterministic. Do not pretend execution DST and proof artifacts are one system. Execution replay must not depend on which solver won.

## 5. Verdict and binding requirements

Adopt B's concurrency and DST skeleton. Do not adopt A's ambient bundle, A's cancel-and-discharge, or any of C's concurrency syntax (`scope`, `spawn` blocks, `uses` tables, `Shared`, blocking `Chan`, implicit `Cancel`, `catch |e| {}`).

### NON-NEGOTIABLE CONCURRENCY, CAPABILITY & DST RULES (BiggerLang v0.1)

1. **Caps are a sealed sort.** Only the runtime mints them, from an explicit grant manifest. They are not structs, not trait objects, not predeclared names, not function types. Syntax is a named `cap` parameter and a `cap` argument. They cannot be stored, returned, copied, compared, hashed, logged, sent, or captured. `defer` is a compiler edge on that block's exits, not a closure, and may mention only caps that block owns.
2. **Attenuation seizes.** A std operation `take`s the parent cap and lends a strictly narrower child for a lexical region. The parent name is dead inside the region. The child cannot escape the region. Spawn/fork receives the child by an explicit `cap` argument. There is no ambient bundle and no `__cap_ctx` for user code to capture. Inherent methods on `SimClock` / `SimNet` are forbidden.
3. **Reference count of a cap root is one.** Passing the same root to two simultaneous parameters, or to two jobs, is a type error. The parent does not run while a job holds the root. Distinct host grants must carry distinct runtime identities, and the sim must reject a manifest that aliases two grants onto one resource. `InitAlloc` is unusable after seal, including through an alias.
4. **No closures, no function values, no function pointers, no `spawn` blocks.** Jobs are function items. Arguments are scalars, explicit `copy`, or `take`. No views, no caps except rule 2's explicit delegation, no borrows.
5. **Structured concurrency is `fork bound N` … `join`.** `N` is comptime, `1 ≤ N ≤ 64`, the job list is static, jobs do not fork, frames and result slots are allocated before the first child runs, and the sum of live child frames must fit the manifest. No spawn in a loop. No detached task. No parent code between launch and join.
6. **No cancellation in v0.1.** Every job runs to a normal result. The join block consumes every fallible result. There is no implicit `Cancel`, no scope-exit drop of a join payload, and no auto-discharge of a linear value. `catch`, `errdefer` on a foreign task, and "swallow `Cancelled`" do not exist.
7. **No blocking channels and no `select`.** Jobs communicate through join results and through non-blocking host polls that return `Pending` or a typed error. A later channel design, if any, starts from non-blocking `try_send` / `try_recv`, comptime capacity, linear uncopyable ends, and a type rule that a sender inside a `fork` cannot wait on a receiver that is not in that `fork`.
8. **Traps are job-local in sim and defects in production.** Overflow, bounds, and assert failures do not unwind and do not run user cleanup. In `--sim` they fail that job's result and still join the siblings, and the trace records the trap. They are not a pass.
9. **Schedule points are exactly:** job start, host-capability entry and return, job end. Pure code, contract checks, and quantifier evaluation are not schedule points and do not draw from any RNG. The scheduler is one thread. Production v0.1 uses that same interpreter. No io_uring backend, no thread pool, no relaxed atomics in the runtime.
10. **Total order.** Ready jobs are ordered by `(virtual_time, spawn_ordinal)`. Spawn ordinal is declaration order, which is unique because the job list is static. Equal times do not draw an RNG. Virtual time jumps to the next enabled timer and never reads the host clock. A separate chaos mode may draw from the scheduler stream, and every such draw is logged. The default `--seed` run does not need that draw to be deterministic.
11. **RNG streams are split and versioned.** SplitMix64 (or a named successor) keyed by `(seed, test ID, spawn ordinal, capability ordinal, stream kind)`, where `stream kind` separates scheduler, fault injection, and user `Rng`. User `Rng` is not the tie-break. Sim objects are not constructed in test source. The harness replaces grants. A test that passes a literal seed to `SimRng.new` is illegal.
12. **`--seed 42` is bit-for-bit.** The trace records build hash (source, codegen flags, model version), grant manifest, event budget, and the ordered list of `(site, eligible ids, choice)`. Replay checks eligibility and then applies the choice. Shrinking deletes choices and reruns the oracle. A smaller seed is not a smaller bug. `--check` is two fresh processes plus one replay, not two runs in one address space.
13. **Empty ready set with no enabled timer is `simulation_deadlock`, a failure.** Exceeding the event budget is `simulation_budget`, a failure. Neither is success and neither is a proof of deadlock-freedom.
14. **Floats are banned in v0.1.** No `f32`/`f64`, no libm, no float keys, no float reductions. Money and consensus state are integers. If floats return later: they are a capability (not pure), NaN payloads and `−0` are canonical, MXCSR is pinned at startup, contraction and auto-vectorized reductions are forbidden, and the libm hash is in the build hash.
15. **No observable entropy in data structures.** No per-process hash seed. No bucket-order iteration. Maps iterate by insertion index or by a total key order. Addresses are not values and are not hash inputs. Padding is zeroed or unreadable. Serialization is field-wise, never `memcpy` of a `@repr(C)` image. `@repr(C)` is not in v0.1.
16. **The host model is the only host.** No user FFI. `@trusted` is not callable under `--sim` unless it is the model. Every model op is bounded. Disk distinguishes buffered and synced state; crash drops unsynced writes. Directories iterate in a sim-defined order. Ports, DNS, and timestamps come from the sim, not the OS. Network faults are message-level with explicit bounds on drop, duplicate, delay, and reorder. Byte-stream segmentation is out of v0.1.
17. **Static guarantees stop at the sequential CFG.** The verifier proves exclusivity, linear use on ordinary edges, cap non-aliasing, purity, loop bounds, and frame sums. Capability ops are uninterpreted relations given by the provider contract, not by one simulated return. The verifier does not quantify over interleavings and must not claim it did. Protocol invariants, crash atomicity, and linearizability are sim oracles or explicit Tier-2 proofs, never an implicit consequence of `fork`.
18. **Logs and traps are pure functions of `(build hash, virtual time, spawn ordinal, source span, payload)`.** No wall time, no PC, no pointer, no thread id. `Log` is a capability whose sim implementation appends to the trace and draws no extra randomness.