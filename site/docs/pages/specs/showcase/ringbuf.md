---
title: Bounded ring buffer
description: A fixed-capacity FIFO with checked slot arithmetic, ordered postconditions, and unchanged state on failure.
---

# Bounded ring buffer

`RingBuf` stores elements in a fixed array and exposes them in FIFO order. Its capacity is a refined const parameter. The lower bound makes slot zero valid even for the smallest ring; the upper bound makes the arithmetic in `slot` safe without wrapping addition.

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

## From physical slots to logical order

Both `head` and `i` are strictly below `N`, so their sum is at most `2*N - 2`. Even at the largest permitted capacity this fits in `u32`. Subtracting `N` once, and only when the sum reaches `N`, gives a physical slot in `[0, N)`. For a fixed head, distinct logical indices in that range map to distinct slots. The write in `push` therefore leaves every previously queued element alone.

The first success clause of `push` establishes a positive new count. Only then is `self.at(self.count - 1)` well-formed. The last clause checks the old prefix at every logical index, not that the entire backing array stayed equal. In these contracts equality on `T` is logical identity; the buffer needs no executable `Eq` bound.

`pop` first saves the logical front. Advancing the head inline matters: in a one-slot buffer the next head is zero, but a call to `slot(1)` would violate `i < N`. The remaining logical sequence is the old sequence starting at index one.

## Bound the work; fail before the write

The TigerStyle choices are visible in the representation: capacity is explicit, storage does not grow, and each queue operation does bounded work without an allocator or any other capability. `Cap` here is a numeric refinement, **not** an effect capability. The general by-value size limit still applies to each concrete instantiation.

`inout self` grants exclusive access for the operation. On failure the implicit contract is `self == old(self)`: mentioning only the **entry** count in `ensures err` keeps that frame. The full and empty guards both exit before mutation. In the test, the known counts exclude `.Full` on the two pushes and `.Empty` on the pop. Each `expect` has its own obligation; its reason string explains the call but does not prove it.
