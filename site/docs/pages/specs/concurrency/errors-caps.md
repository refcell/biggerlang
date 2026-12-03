---
title: Errors, Capabilities & Concurrency
description: Explicit failure, sealed authority, structured jobs, bounded channels, and host-driven execution.
---

# Errors, Capabilities & Concurrency

BiggerLang makes failure, authority, and concurrency visible in function types and lexical scopes. There are no exceptions, ambient effects, detached tasks, blocking channels, or cancellation.

## Error unions

`T ! E` is a must-use result with success type `T` and error type `E`. `E` must be an enum; error unions do not nest. `Result[T, E]` is the expression-form spelling of `T ! E`, just as `Option[T]` spells `?T`. In `?T ! E`, the option binds first: the type is `(?T) ! E`.

Inside a function returning `T ! E`, tail expressions and `return` supply a `T`, while `fail e;` supplies an `e: E`. An unexamined error union cannot be used as a `void` expression statement; ignoring one is T040.

```bl
pub enum FrameErr {
    Short,
    BadSum(u16),
}

pub enum StreamErr {
    ..FrameErr,
    TooMany,
}

fn read_frame() -> u8 ! FrameErr {
    fail .BadSum(7);
}

fn read_stream() -> u8 ! StreamErr {
    let frame = try read_frame();
    frame
}
```

### Enum spread and tag identity

`..FrameErr` includes every variant of `FrameErr` in `StreamErr`. A tag's identity is exactly `(name, payload_type)`. Duplicate variant names are R032, including duplicates introduced by spreads.

`try` may widen an error only when every source tag exists in the target with the same identity. Matching names are insufficient when payload types differ. An invalid widening is T080; there is no implicit error conversion.

### Ordered propagation

Multiple `try` operations in one expression execute strictly left to right. In the following call, `second()` never runs if `first()` fails.

```bl
fn first() -> u8 ! StreamErr {
    1
}

fn second() -> u8 ! StreamErr {
    2
}

fn pair(a: u8, b: u8) -> u16 {
    u16(a) + u16(b)
}

fn combine() -> u16 ! StreamErr {
    pair(try first(), try second())
}
```

The same propagation rule applies on every failure exit: `defer` bodies run in LIFO order, while `errdefer` bodies run only on failure. Neither form may jump out of its body.

### Checked expectations

`.expect("why")` is available on both `?T` and `T ! E`. It creates V011: the verifier must prove that the value is present or successful. If that VC is unproved, the call traps at runtime. The reason string is part of the auditable contract, not a license for an unchecked assumption.

```bl fragment
let frame = read_stream().expect("the fixture contains one valid frame");
```

`bl audit` lists every `expect`, its reason string, and its proof status. Use it to review every place where verification is expected to exclude a trap.

```bl invalid
fn ignored() -> void {
    read_stream();
}
```

## Sealed capabilities

Capabilities are second-class authority values. A bundle exposes sub-capabilities as fields:

```bl
pub cap App {
    net: std.net.Net,
    clock: std.time.Clock,
}

fn use_two(cap net: std.net.Net, cap clock: std.time.Clock) {
}

fn lend_disjoint(cap app: App) {
    use_two(cap app.net, cap app.clock);
}
```

Caps are sealed. They cannot be constructed, copied, compared, or stored outside cap fields. They are passed only in `cap` mode, and a cap argument must be a path. A cap can be returned only as `-> cap`; that result must be consumed by `with cap`.

A function without cap parameters has no access to I/O, clocks, randomness, allocation, or any other ambient effect.

### Path-sensitive exclusivity

Exclusivity follows paths rather than aggregate names:

- `cap app.net` and `cap app.clock` are disjoint and may be lent simultaneously, including to sibling jobs.
- `cap app` overlaps `cap app.net` and every other path below `app`.
- Any overlapping pair of loans is O020.

```bl invalid
use_two(cap app, cap app.net);
```

At deployment, `bl.toml [grants]` binds leaf capabilities. The host rejects a manifest whose leaf grants are not pairwise disjoint with S001. Bundle-level declarations do not weaken this leaf-grant requirement.

### Lexical attenuation

Attenuation narrows authority for exactly one lexical block:

```bl fragment
with cap one = app.net.only(host) {
    let event = one.poll();
    let now = app.clock.now();
}
```

The binding seizes `app.net` and every overlapping path for the whole block. Neither the parent nor an overlapping projection can be used until the block ends. Disjoint paths such as `app.clock` remain usable. Multiple `with` bindings are established left to right.

## Structured concurrency

A scope launches a statically declared set of named functions:

```bl fragment
scope cap tasks {
    spawn producer = produce(inout channel.tx);
    spawn consumer = consume(inout channel.rx);
} join {
    total = u64(producer) + u64(consumer);
}
```

The rules are deliberately closed:

- A scope contains 1–64 spawns. `tasks` must be a held `Tasks` cap and is seized for the entire scope.
- There is no cancellation. The parent remains suspended until `join`.
- Spawn names are visible only in `join`, and `join` must consume every linear result.
- Views and `from` results never cross a spawn boundary; attempting either is O010.
- All spawn arguments form one loan set. An `inout` loan conflicts with every overlapping `in`, `inout`, or `from` loan.
- Sibling jobs may split `inout r.f1` and `inout r.f2` only when `r`'s type declares no invariant. Otherwise the split is O004.

The invariant restriction prevents one job from observing or leaving a temporarily broken aggregate invariant in another job.

Under `--sim`, a trap is job-local: siblings run to completion, the host model reclaims every simulated resource of the scope, and the run ends with `simulation_trap(job_ordinal, span)`. The `join` block is never entered. A native-build trap aborts the process.

## Non-blocking SPSC channels

`Spsc[T, const N]` is the only channel abstraction. It is bounded, single-producer/single-consumer, and non-blocking.

- `Spsc[T, N].open(cap alloc) -> Chan[T, N] ! AllocErr` allocates a channel.
- `Chan` is linear and exposes `pub tx: Tx[T, N]` and `pub rx: Rx[T, N]`.
- `Chan` declares no invariant, so its two ends may be split across sibling jobs.
- `tx.try_send(v) -> bool` reports success without waiting.
- `rx.try_recv() -> ?T` returns immediately with an optional item.
- There is no `select`, blocking send, or blocking receive.
- K012 requires non-linear `T`, allowing buffered items to be dropped when the channel closes. For a linear element, K012 takes precedence over the generic K010 diagnostic.

The ends are loaned `inout` to jobs; the parent closes the channel only after `join`.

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

## Host-driven bounded steps

Services do not own an infinite event loop. A service exposes bounded work through a step function:

```bl
pub fn step(inout s: State, cap io: App) -> Progress ! StepErr {
    for i in 0..STEP_EVENTS_MAX {
        let .Some(ev) = io.net.poll() else { return .Idle; };
        try s.handle(ev);
    }
    .Busy
}
```

There is no `forever`. The host or simulator owns the outer loop, pacing, and shutdown, so execution remains bounded and replaceable by deterministic simulation.
