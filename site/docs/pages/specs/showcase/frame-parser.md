---
title: Bounded frame parser
description: Decode a byte stream into bounded spans, preserve a usable prefix on failure, and return payloads without storing references.
---

# Bounded frame parser

Each frame starts with a kind byte, a two-byte big-endian payload length, and an eight-bit additive checksum. The parser records offsets rather than copying payloads or storing borrowed slices. Three limits do different jobs: four bytes make the header readable, 1,024 bytes bound a payload, and 256 slots bound the output.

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

## Prove availability before forming an offset

`parse_frame` starts with `at <= src.len`, so subtracting `at` is safe. Four remaining bytes justify every header access and `at + HEADER_LEN`. The second remaining-length check justifies `lo + len`; computing the end first would itself require an overflow proof. The successful checks establish `lo <= hi <= src.len` and the length bound on the new `Span`.

`be16` widens both bytes before packing. The low byte is below 256 and shifting the high byte loses no bits. Only with those facts may the verifier rewrite the bitwise expression as `hi*256 + lo`, at most 65,535. The checksum has a different arithmetic contract: `@wrap_add` deliberately discards carry. Ordinary `+` would require every intermediate sum to fit in a byte.

## Commit only complete frames

`out.count` is the number of usable entries, not the array capacity. On each iteration the invariant bounds it from above, and the `.TooMany` guard rules out equality before indexing. The new frame ends within `src`; the point write leaves the earlier prefix intact. Advancing to `f.next` strictly reduces the executable measure `src.len - at`, even for an empty payload, because the header itself consumes four bytes.

The failure clauses mention the **current** `out`. They replace the default promise `out == old(out)`, which would already be false after resetting a previously nonempty output. A bad frame is never appended; on error the caller may use entries below the returned count. No contract promises anything about the unused suffix.

## Borrow the bytes, not the metadata

A deep read of `frames.items[k].body` supplies the `Span` invariant. It bounds the length but does not relate the span to an arbitrary input slice. The second `requires` supplies exactly that missing upper bound. `from src` then ties the result to the storage of `src`: the borrower cannot mutate that root while the returned slice is live. It does not certify that the caller supplied the original bytes. No capability is needed to decode memory already passed as an argument.
