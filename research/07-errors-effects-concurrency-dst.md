# Research 07: Errors, Effects, Concurrency & DST

**Thesis.** BiggerLang's safety story is one mechanism applied four times: *make the obligation visible in the type, check it in the compiler, make it cheap to write*. `T ! E` makes failure visible, `with Cap` makes world-access visible, `scope` makes task lifetime visible — and because the nondeterministic surface is exactly the capability set, the deterministic simulator is a **library**, not a runtime feature. No exceptions, no ignored errors, no function coloring, no orphan tasks, no `Send`/`Sync` boilerplate, and `bl test --sim --seed 42` in v0.1.

## 1. Errors: Zig's shape + Rust's payloads

| System | Mechanism | What it gets wrong |
| --- | --- | --- |
| Zig | `E!T`, inferred sets, `try`, `errdefer`, exhaustive `switch` | Errors are **tag-only** (u16 id): no payload, no context, no way to say *which* key was missing |
| Rust | `Result<T,E>`, `?`, rich enums, `thiserror` | Two type params; `?` performs **implicit, invisible** `From` conversion; `#[must_use]` is opt-in |
| Go | `(T, error)` | Ignorable, untyped, non-exhaustive, `if err != nil` noise |
| Swift/Java/Kotlin | `throws` / unchecked exceptions | Invisible at call site; unwinds through `defer`; unchecked paths unchecked |

Take Zig's *shape* (one postfix sigil, inferred set, exhaustive matching) and Rust's *payloads* (errors are ADTs). Sets are just enums whose variants are unit — one mechanism, two spellings:

```bl
enum DbError { NotFound(key: []u8), Timeout(ms: u32), Corrupt(sector: u64) }

fn load(id: Id) -> Row ! DbError          // named set
fn load(id: Id) -> Row ! {NotFound, Timeout, Corrupt}   // structural, identical type
fn load(id: Id) -> Row !                  // inferred from body, like Zig
```

Rules that make this stricter than both parents:

- **`?` propagates only by widening a set** (`{A,B} ⊆ {A,B,C}`) — structural subtyping over canonicalised sorted tags, checked at compile time. Widening is *visible*, because it is the declared return type; there is **no user-defined `From` hook**, so no silent conversion. Convert explicitly: `x : Small ! SmallErr; ... return x.map_err(Into.Big)`. Target error set is a superset check on a bitset ⇒ O(1), decidable, linear across a module.
- **Exhaustive error matching, no `_` escape**: `catch |e| switch (e) { ... }` must cover every tag. Adding a variant breaks every unhandled call site — the property Go lacks and Rust gets only by discipline.
- **Zero ignored errors, by construction**: a `T ! E` value cannot be dropped. `let _ =` and bare expression statements on a fallible value are compile errors; the only dismissals are `catch |e| ...` (which must consume `e` or explicitly `discard e`) and `unreachable` (checked in sim/debug).
- **`defer` runs on every path, `errdefer` only on the error path** — Zig's pairing discipline. A `?` counts as a return, so `errdefer` correctly fires.
- **No panics**: `abort(msg)` is capability-free and non-returning, reserved for proved-unreachable; `assert`/`unreachable` are checked in debug+sim and erased in release.
- **Token cost**: `-> Result<Vec<Row>, DbError>` (28 chars) vs `-> []Row ! DbError` (18). Over 10⁴ signatures and an agent's context window, that is a budget line, not aesthetics.

## 2. Capabilities: `with` instead of colors

Function coloring (Nystrom, 2015) means `async` is viral: every caller must change, generic code duplicates or boxes, and the *scheduler* becomes part of the type system. Zig deleted `async` rather than fix it; Go hides it in goroutines and pays a runtime. Koka/Effekt solved it with effect rows; Effekt's deeper contribution is **effects as capabilities** — second-class, lexically scoped, non-storable.

```bl
fn checksum(b: []u8) -> u64                          // no `with` ⇒ pure, total, deterministic
fn backoff(attempt: u8) -> ms with Clock, Rng        // nondeterministic surface declared
fn fetch(c: Client, u: Url) -> Bytes ! NetErr with Net
fn persist(r: Row) -> ok ! DiskErr with Disk, Alloc
```

**Purity is the absence of the row.** A function with no `with` and no `unsafe` is *guaranteed* deterministic, allocation-free, I/O-free, clock-free, RNG-free, and authority-free. That is checkable by reading one line — the property humans and coding agents actually need — and it is simultaneously the testability boundary, the security boundary, and the precondition for pillar 4 (`ensures` on a pure function is a theorem, not a claim about a machine).

Mechanism, borrowed and pruned:

- **Second-class capabilities (Effekt)**: a `Clock` value cannot be stored in a struct field, returned, or captured by a closure that outlives its binder. Therefore no capability escapes its scope and there is no ambient authority: `os.getenv` does not exist without `with Env`; there is no global `rand()`, no `System.currentTimeMillis()`.
- **Attenuation is construction**: `net.only(hosts: ["db:5432"], budget: 64KiB)` narrows `with Net`; `allocr.arena(1<<20)` narrows `Alloc` to a byte budget; `rng.split()` yields independent substreams (the prerequisite for reproducible parallel DST); `clock.frozen(t)` yields a constant clock.
- **Row inference inside a module, declaration at the boundary** — exactly the error-set rule. Inference keeps bodies short; the declared row *is* the package summary, so cross-module compilation never infers and the Go-speed pillar holds. Named rows keep generics first-order: `with Persist` where `Persist = {Disk, Clock}`, plus `with Persist - Clock` for attenuation. Named, first-order, no row variables in user-visible types ⇒ decidable and cheap.
- **Duplicate capabilities are distinct effects**: `with Clock, Clock` is two clocks; a single `with Clock` is one. Handlers bind them, so a subtree can run on simulated time while its parent runs on real time.
- **One handler form: the `with`-scope** (Effekt's lexical capability, deep by default). Multi-shot `resume` exists only inside `std.eff` (generators, parsers) behind `unsafe`; user code sees ordinary calls. This avoids OCaml-5-style continuation reasoning leaking into every signature.
- **Coloring disappears because scheduling is a capability**: `scope`/`spawn` need `with Task`; blocking I/O needs `with Blocking`. A function that never spawns or blocks is color-agnostic, and the *same source* runs on the simulator's single thread, a work-stealing pool, or an io_uring loop.
- **Cost is the real risk**: effect polymorphism forces monomorphisation (bloat, slow compiles) or a runtime capability record (one indirection at every I/O site). Resolution: pass a single register-sized `Caps` bundle by default, and `comptime`-specialise only where a handler is statically known and hot (which is exactly the simulator). Cap specialisation depth to keep compilation linear.

## 3. Structured concurrency

Trio (2018) established the invariant — *a child cannot outlive its parent's block* — and Swift `TaskGroup`/`async let`, Kotlin `coroutineScope`, and Java 21 `StructuredTaskScope` reified it. Go has none of it: leaked goroutines are idiomatic and cancellation is a manually threaded `context`.

```bl
fn replicate(shards: []Shard, out: Chan<Ack, 8>) -> u32 ! NetErr, Cancel with Net, Task {
    var ok: u32 = 0
    scope s {
        for sh in shards {
            let a = s.spawn { sh.send_all()? }     // child body: no shared refs, only moves
            ok += a.join()                         // handle is bound to `s`
        }
    }                                              // implicit join; unwinds deterministically
    ok
}
```

1. **No orphans, ever.** `scope` cannot return, `?`-propagate, `break`, or be cancelled until every child is *finished*: cancellation is awaited and drained, not signalled. A spawn handle's type carries the scope's region, so it cannot be moved into a value that escapes the block — and value semantics makes that check free (no references, so escape = a move of a scope-bound type).
2. **Cancellation is a typed error, not an exception.** Every suspension point (`recv`, `send`, `sleep`, `io`, `join`) admits `Cancel` whenever `with Task` is in scope. It propagates through `?`, is matchable, runs `defer`/`errdefer`, and cannot be silently swallowed — killing the `catch { }`-eats-cancellation bug class that plagues Swift and Trio.
3. **Deterministic cancellation and finalisation order**: children cancelled in *reverse spawn order*, `defer`s LIFO, scope returns after the last child drains. Deterministic drop order ⇒ deterministic logs ⇒ bisectable failures.
4. **Bounded channels by type**: `Chan<T, N>`, `N` comptime. `send` is a suspension point (backpressure); `try_send` returns `Full`. Unbounded queues are the second-most-common distributed-systems resource bug, so they are not in `std`. `select` resolves ties by **declaration order**, with `select fair` opting into seeded randomness.
5. **Race freedom without `Send`/`Sync`**: there are no shared mutable references (value semantics, alias-free — pillar 1), so the only cross-task transfer is a move: `ch.send(take v)`; after `take`, reading `v` is a compile error. Immutable sharing is explicit and single-marker: `Shared<T>` (refcounted, immutable cell) requires `T: Share`, auto-derived *structurally* (deeply immutable: no `Alloc`, no interior mutability). One marker instead of Rust's two, because there is no `&`/`&mut` split to reason about — which deletes the `PhantomData`/`unsafe impl`/`!Send` future tax wholesale, and is the same rule that makes SMT framing automatic.
6. **Deadlock and livelock are bugs, not hangs**: wait-for graph cycle detection at `scope` exit in debug/sim, reported with the seed and the blocked stack per task; the simulator's event budget turns non-termination into a `Divergence` failure.

## 4. Native DST

Because `Clock, Rng, Net, Disk, Alloc, Task, Env, Proc` are the *only* ways to touch nondeterminism, `std.sim` is a set of ordinary capability implementations. `bl test --sim` links them and runs the whole program on one OS thread: the determinism is inherited from the type system, not bolted on by a hypervisor (Antithesis) or by intercepting syscalls (madsim).

**Determinism closure** — everything must be capability-gated *or* specified by the language, otherwise the sim lies:

- Capabilities: time → `Clock`; entropy → `Rng`; scheduling → `Task`; network → `Net`; filesystem → `Disk`; address space → `Alloc`; env/args → `Env`; exit → `Proc`.
- Language-fixed, so no capability is needed: collection iteration order (default maps are insertion-ordered; a randomised hash map requires `with Rng` for its seed), stable sort by default, strict IEEE-754 (no fast-math, no FMA contraction), and **unobservable addresses** (no pointer hashing or ordering outside `unsafe`) — the classic replay-breakers, closed by fiat.

**Simulator core**

- **Single-threaded deterministic scheduler**: one run queue keyed `(virtual_time, task_seq, rng_tiebreak)`; preemption only at suspension points. Data races remain impossible under the same rules the static checker uses, so the simulator's assumptions and the compiler's are identical.
- **Virtual time** jumps to the earliest timer: a 24-hour `sleep` costs one queue pop. 10⁶ simulated seconds per wall-minute is routine (FoundationDB and TigerBeetle report millions of simulated machine-hours).
- **Seeded fault injection at the capability layer**: `Net` drops/duplicates/reorders/partitions/delays; `Disk` tears writes at sector granularity, returns stale blocks, reports `ENOSPC`, and injects `crash()` at the worst point with a crash-consistency model that asserts recovery from *every* prefix of unsynced writes; `Alloc` starts returning `OOM` after a budget; `Clock` skews, steps backwards, and takes leap seconds.
- **Swarm testing**: each seed also randomises the capability *configuration* (which faults exist), since uniform per-fault probabilities miss rare combinations (Groce et al.).
- **Replay by choice trace, not just seed.** The PRNG stream is recorded as `(event_index, choice)` pairs. Replay re-runs against the trace; **shrinking operates on the trace** (delta debugging), which is what makes minimised counterexamples possible — seed-only replay (FDB, VOPR, madsim) gives reproducibility but not minimisation.
- **Determinism assertion**: `--check` runs twice and compares hashes of the event log; divergence is reported as a *runtime* determinism bug, not a test failure.
- **Oracles are free**: `requires`/`ensures`/`invariant` compile to assertions in sim builds (zero cost in release) and fire at *every step*, alongside linearizability checks, reference-model state equality, and no-leaked-task invariants. A violated clause produces the same structured counterexample format as the SMT backend — one diagnostic shape for agents.
- **Artifact**: a `.simtrace` (seed + trace + build hash + config) that replays on any machine.

```sh
bl test                                  # fast unit tests
bl test --sim --seed 42                  # exact replay of a failure
bl test --sim --seeds 10000 --jobs 16    # fleet, each seed independent thanks to rng.split()
bl test --sim --swarm --faults=all --max-events=10_000_000
bl test --replay crash.simtrace
```

**DST and SMT are complements, and the split is principled:**

| | Contracts / SMT (pillar 4) | `std.sim` DST |
| --- | --- | --- |
| Quantifier | ∀ states, inductive, unbounded | ∃ trace, concrete, bounded |
| Finds | invariant/refinement/arithmetic bugs | protocol, crash-consistency, timing, liveness |
| Blind to | temporal properties, environment chaos | whatever the seed did not reach; cannot prove absence |
| Cost | solver time + specs to write | linear in events; the implementation *is* the model |
| Artifact | counterexample state | replayable trace |

The composition: model-check the protocol (TLA⁺/Apalache-class) for ∀-invariants, then use DST to validate that the *implementation refines the model* under chaos; contracts make the DST oracle nearly free; and each DST failure either exposes a real bug or a model/DST-fidelity gap — the two disagreements worth investigating.

## 5. Consolidation

| Construct | Replaces | Guarantee bought |
| --- | --- | --- |
| `T ! E`, `!` inference, `?` | `Result<T,E>`, `throws`, `(T, error)` | exhaustive, non-ignorable, payload-carrying failure |
| `with Alloc, Clock, Rng, Net` | `async`/`await`, DI containers, mocks, ambient globals | no coloring, injectable env, attenuated authority, provable purity |
| `scope` + `Chan<T,N>` + `take` | goroutines+`context`, `Task{}`, `Send`/`Sync` bounds | no orphans, no races, bounded memory, deterministic cancellation |
| `bl test --sim` | bespoke simulators, hypervisors, replay harnesses | one-command chaos + exact replay + free minimisation |

## 6. Risks and open questions

- **Effect polymorphism vs. compile speed**: named, first-order capability sets (`with Persist - Clock`) are decidable; row *variables* would not be. Cost is annotation friction for higher-order code (`fn(f) where f: fn() with Alloc`).
- **Capability bounds on traits** (`trait Store with Disk`): needed, but must not become a mini type-class solver — restrict to declared named sets, checked structurally.
- **`Cancel` in every error set** could widen sets unhelpfully; proposal is an implicit trailing variant (like an `anyerror` tail) present iff `with Task`, always matchable, never required in `!{}` lists — but this needs care against exhaustiveness.
- **Scope error policy**: first-error-by-spawn-index (deterministic, simple) vs. Trio's `ExceptionGroup`; likely `scope` = first error, `scope collect` = `[]E`.
- **`Chan<T, N>` needs dynamic capacity** for worker pools; requires a bounded `Pool<T>` built on `Alloc` with a declared arena size, not a `dyn` capacity.
- **Fidelity is the whole ballgame**: a `Disk` that models bytes but not fsync barriers, or a `Net` without partial reads/MTU effects, produces a simulator that passes and a production that fails.
- **Closure soundness is a standing obligation**: any new std API that reads the world without a capability silently breaks DST. Needs a compiler/audit lint (`bl audit`) over `world`-marked std modules and a counted inventory of `unsafe` escapes.
- **Optimiser hazards**: FP contraction, fast-math, and address layout are classic replay-breakers — must be rejected project-wide, not merely discouraged.