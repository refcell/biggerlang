#!/usr/bin/env node
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'

const tokenizer = new URL('../site/node_modules/gpt-tokenizer/', import.meta.url)
const showcase = new URL('../site/docs/pages/specs/showcase/', import.meta.url)
const version = '2.9.0'
const vocabularies = {
  o200k_base: '4ea0a0dcd6a43eccfac6eadde9ff20dafaa2000a57b129aae03448ffec1803a3',
  cl100k_base: 'ace43b297425626cc5a1df5ef25f01939a9dd738fa13c986347eb1248701490c',
}

const programs = {
  ringbuf: 'Ring buffer',
  ledger: 'Ledger',
  'frame-parser': 'Frame parser',
}
const variants = {
  bl: 'BiggerLang full',
  core: 'BiggerLang core',
  rust: 'Rust',
  verus: 'Rust + Verus draft',
  zig: 'Zig',
  go: 'Go',
}

function checkTokenizer() {
  const installed = JSON.parse(readFileSync(new URL('package.json', tokenizer), 'utf8')).version
  if (installed !== version) throw new Error(`Expected gpt-tokenizer@${version}, found ${installed}`)
  for (const [encoding, expected] of Object.entries(vocabularies)) {
    const ranks = readFileSync(new URL(`esm/bpeRanks/${encoding}.js`, tokenizer))
    if (createHash('sha256').update(ranks).digest('hex') !== expected) {
      throw new Error(`BPE rank file hash mismatch for ${encoding}`)
    }
  }
}

function canonicalSource(program) {
  const markdown = readFileSync(new URL(`${program}.md`, showcase), 'utf8')
  if (markdown.includes('\r')) throw new Error(`Check out ${program}.md with LF line endings`)
  const blocks = [...markdown.matchAll(/^```bl\n([\s\S]*?)^```[ \t]*$/gm)]
  if (blocks.length !== 1) throw new Error(`Expected one canonical bl fence in ${program}.md`)
  return blocks[0][1]
}

// This projection is for this canonically formatted corpus, not a general BL parser.
function executableCore(source) {
  return source
    .replace(/^pub ghost fn [^\n]*\n[\s\S]*?^}\n\n/gm, '')
    .replace(/^(pub type \w+ = \w+) where [^\n]*;$/gm, '$1;')
    .replace(/^( +)(?:requires|ensures|invariant)\b[^\n]*\n(?:\1 +(?:&&|\|\|)[^\n]*\n)*/gm, '')
}

function sourceFiles(program, variant) {
  if (variant === 'bl' || variant === 'core') {
    const source = canonicalSource(program)
    return [variant === 'bl' ? source : executableCore(source)]
  }
  return baselines[program][variant]
}

function measure(files, encodeO200k, encodeCl100k) {
  const counts = [0, 0, 0, 0]
  for (const source of files) {
    counts[0] += encodeO200k(source).length
    counts[1] += encodeCl100k(source).length
    counts[2] += source.split('\n').filter(line => line.trim()).length
    counts[3] += Buffer.byteLength(source, 'utf8')
  }
  return counts
}

function gcd(a, b) {
  while (b !== 0) [a, b] = [b, a % b]
  return a
}

function pctDelta(full, baseline) {
  const numerator = 100 * (full - baseline)
  if (!numerator) return '0%'
  const divisor = gcd(Math.abs(numerator), baseline)
  const exact = baseline === divisor ? `${numerator / divisor}` : `${numerator / divisor}/${baseline / divisor}`
  const magnitude = Math.floor((Math.abs(numerator) * 200 + baseline) / (2 * baseline)) / 100
  const sign = numerator > 0 ? '+' : ''
  const rounded = `${numerator < 0 ? '-' : sign}${magnitude.toFixed(2)}`
  return `${rounded}% (${sign}${exact}%)`
}

function table(head, rows) {
  const row = cells => `| ${cells.join(' | ')} |`
  console.log([row(head), row(head.map((_, n) => n === 0 ? '---' : '---:')), ...rows.map(row)].join('\n'))
}

async function main(args) {
  if (args[0] === '--source') {
    const [, program, variant, file = '1'] = args
    if (args.length > 4 || !Object.hasOwn(programs, program) || !Object.hasOwn(variants, variant) || !/^[1-9]\d*$/.test(file)) {
      throw new Error('Usage: node scripts/token_bench.mjs --source <ringbuf|ledger|frame-parser> <bl|core|rust|verus|zig|go> [file number]')
    }
    const source = sourceFiles(program, variant)[Number(file) - 1]
    if (source === undefined) throw new Error(`No file ${file} for ${program}/${variant}`)
    process.stdout.write(source)
    return
  }
  if (args.length) throw new Error(`Unknown argument: ${args[0]}`)
  checkTokenizer()
  const [{ encode: encodeO200k }, { encode: encodeCl100k }] = await Promise.all([
    import('../site/node_modules/gpt-tokenizer/esm/encoding/o200k_base.js'),
    import('../site/node_modules/gpt-tokenizer/esm/encoding/cl100k_base.js'),
  ])
  const keys = Object.keys(variants)
  const rows = Object.entries(programs).map(([program, label]) => [
    label,
    keys.map(variant => measure(sourceFiles(program, variant), encodeO200k, encodeCl100k)),
  ])
  const totals = keys.map((_, col) => rows.reduce((sum, [, counts]) => sum.map((n, i) => n + counts[col][i]), [0, 0, 0, 0]))
  rows.push(['**Total**', totals])

  console.log(`gpt-tokenizer@${version} • SHA-256 of published ESM BPE rank files:`)
  for (const [encoding, hash] of Object.entries(vocabularies)) console.log(`${encoding}: ${hash}`)
  console.log('\nCounts per cell: o200k_base / cl100k_base / non-blank LOC / UTF-8 bytes\n')
  table(['Program', ...Object.values(variants)], rows.map(([label, counts]) => [label, ...counts.map(cell => cell.join(' / '))]))
  for (const [i, encoding] of Object.keys(vocabularies).entries()) {
    console.log(`\n${encoding}: BiggerLang full relative to each alternative (rounded, then exact)\n`)
    table(['Program', ...Object.values(variants).slice(1)], rows.map(([label, [full, ...others]]) => [label, ...others.map(cell => pctDelta(full[i], cell[i]))]))
  }
}

// Count complete source files, including imports, whitespace and the original final LF.
// The Go ring test is a separate file because Go requires a _test.go suffix.
const baselines = {
  "ringbuf": {
    rust: [String.raw`#[derive(Debug)]
pub enum RingErr {
    Full,
    Empty,
}

pub struct RingBuf<T, const N: usize> {
    items: [T; N],
    head: usize,
    count: usize,
}

impl<T: Copy, const N: usize> RingBuf<T, N> {
    pub fn new(fill: T) -> Self {
        assert!((1..=1_048_576).contains(&N));
        Self {
            items: [fill; N],
            head: 0,
            count: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    fn slot(&self, i: usize) -> usize {
        let j = self.head + i;
        if j >= N { j - N } else { j }
    }

    pub fn at(&self, i: usize) -> T {
        assert!(i < self.count);
        self.items[self.slot(i)]
    }

    pub fn push(&mut self, v: T) -> Result<(), RingErr> {
        if self.count == N {
            return Err(RingErr::Full);
        }
        let s = self.slot(self.count);
        self.items[s] = v;
        self.count += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Result<T, RingErr> {
        if self.count == 0 {
            return Err(RingErr::Empty);
        }
        let v = self.at(0);
        self.head = if self.head + 1 == N { 0 } else { self.head + 1 };
        self.count -= 1;
        Ok(v)
    }
}

#[test]
fn ring_fifo() {
    let mut r = RingBuf::<u32, 4>::new(0);
    r.push(10).expect("empty ring has room");
    r.push(20).expect("one of four used");
    let a = r.pop().expect("two queued");
    assert_eq!(a, 10);
    assert_eq!(r.len(), 1);
}
`],
    verus: [String.raw`use vstd::array::*;
use vstd::prelude::*;

verus! {

#[derive(Debug)]
pub enum RingErr {
    Full,
    Empty,
}

pub struct RingBuf<T, const N: usize> {
    items: [T; N],
    head: usize,
    count: usize,
}

impl<T: Copy, const N: usize> RingBuf<T, N> {
    pub closed spec fn valid(&self) -> bool {
        0 < N <= 1_048_576 && self.head < N && self.count <= N
    }

    spec fn index(&self, i: int) -> int {
        let j = self.head + i;
        if j >= N { j - N } else { j }
    }

    pub closed spec fn item(&self, i: int) -> T {
        self.items@[self.index(i)]
    }

    pub closed spec fn count(&self) -> int { self.count as int }

    pub fn new(fill: T) -> (r: Self)
        requires 0 < N <= 1_048_576,
        ensures r.valid(), r.count() == 0,
    {
        Self { items: [fill; N], head: 0, count: 0 }
    }

    pub fn len(&self) -> (n: usize)
        ensures n == self.count(),
    {
        self.count
    }

    fn slot(&self, i: usize) -> (s: usize)
        requires self.valid(), i < N,
        ensures s < N, s == self.index(i as int),
    {
        let j = self.head + i;
        if j >= N { j - N } else { j }
    }

    pub fn at(&self, i: usize) -> (v: T)
        requires self.valid(), i < self.count(),
        ensures v == self.item(i as int),
    {
        self.items[self.slot(i)]
    }

    pub fn push(&mut self, v: T) -> (r: Result<(), RingErr>)
        requires old(self).valid(),
        ensures
            self.valid(),
            match r {
                Ok(()) => old(self).count() < N && self.count() == old(self).count() + 1
                    && self.item(self.count() - 1) == v
                    && forall|i: int| 0 <= i < old(self).count()
                        ==> #[trigger] self.item(i) == old(self).item(i),
                Err(e) => e == RingErr::Full && old(self).count() == N && *self == *old(self),
            },
    {
        if self.count == N {
            return Err(RingErr::Full);
        }
        let ghost before = *self;
        let s = self.slot(self.count);
        self.items.set(s, v);
        self.count += 1;
        assert forall|i: int| 0 <= i < before.count
            implies #[trigger] self.item(i) == before.item(i) by {
            assert(0 <= self.index(i) < N && self.index(i) != s);
        }
        Ok(())
    }

    pub fn pop(&mut self) -> (r: Result<T, RingErr>)
        requires old(self).valid(),
        ensures
            self.valid(),
            match r {
                Ok(v) => old(self).count() > 0 && self.count() == old(self).count() - 1
                    && v == old(self).item(0)
                    && forall|i: int| 0 <= i < self.count()
                        ==> #[trigger] self.item(i) == old(self).item(i + 1),
                Err(e) => e == RingErr::Empty && old(self).count() == 0 && *self == *old(self),
            },
    {
        if self.count == 0 {
            return Err(RingErr::Empty);
        }
        let ghost before = *self;
        let v = self.at(0);
        self.head = if self.head + 1 == N { 0 } else { self.head + 1 };
        self.count -= 1;
        assert forall|i: int| 0 <= i < self.count
            implies #[trigger] self.item(i) == before.item(i + 1) by {
            assert(self.index(i) == before.index(i + 1));
        }
        Ok(v)
    }
}

#[test]
fn ring_fifo() {
    let mut r = RingBuf::<u32, 4>::new(0);
    r.push(10).unwrap();
    r.push(20).unwrap();
    let a = r.pop().unwrap();
    assert!(a == 10);
    assert!(r.len() == 1);
}

}
`],
    zig: [String.raw`const std = @import("std");

pub const RingErr = error{ Full, Empty };

pub fn RingBuf(comptime T: type, comptime n: usize) type {
    if (n == 0 or n > 1_048_576) @compileError("invalid ring capacity");
    return struct {
        const Self = @This();
        items: [n]T,
        head: usize,
        count: usize,

        pub fn init(fill: T) Self {
            return .{ .items = @splat(fill), .head = 0, .count = 0 };
        }

        pub fn len(self: *const Self) usize {
            return self.count;
        }

        fn slot(self: *const Self, i: usize) usize {
            const j = self.head + i;
            return if (j >= n) j - n else j;
        }

        pub fn at(self: *const Self, i: usize) T {
            std.debug.assert(i < self.count);
            return self.items[self.slot(i)];
        }

        pub fn push(self: *Self, v: T) RingErr!void {
            if (self.count == n) return error.Full;
            const s = self.slot(self.count);
            self.items[s] = v;
            self.count += 1;
        }

        pub fn pop(self: *Self) RingErr!T {
            if (self.count == 0) return error.Empty;
            const v = self.at(0);
            self.head = if (self.head + 1 == n) 0 else self.head + 1;
            self.count -= 1;
            return v;
        }
    };
}

test "ring fifo" {
    var r = RingBuf(u32, 4).init(0);
    try r.push(10);
    try r.push(20);
    const a = try r.pop();
    try std.testing.expectEqual(@as(u32, 10), a);
    try std.testing.expectEqual(@as(usize, 1), r.len());
}
`],
    go: [String.raw`package ringbuf

type RingErr string

func (e RingErr) Error() string { return string(e) }

const (
	Full  RingErr = "ring full"
	Empty RingErr = "ring empty"
)

type RingBuf[T any] struct {
	items       []T
	head, count int
}

func New[T any](items []T, fill T) *RingBuf[T] {
	if len(items) == 0 || len(items) > 1_048_576 {
		panic("invalid ring capacity")
	}
	for i := range items {
		items[i] = fill
	}
	return &RingBuf[T]{items: items}
}

func (r *RingBuf[T]) Len() int { return r.count }

func (r *RingBuf[T]) slot(i int) int {
	j := r.head + i
	if j >= len(r.items) {
		j -= len(r.items)
	}
	return j
}

func (r *RingBuf[T]) At(i int) T {
	if i < 0 || i >= r.count {
		panic("index outside queue")
	}
	return r.items[r.slot(i)]
}

func (r *RingBuf[T]) Push(v T) error {
	if r.count == len(r.items) {
		return Full
	}
	r.items[r.slot(r.count)] = v
	r.count++
	return nil
}

func (r *RingBuf[T]) Pop() (T, error) {
	if r.count == 0 {
		var zero T
		return zero, Empty
	}
	v := r.At(0)
	r.head++
	if r.head == len(r.items) {
		r.head = 0
	}
	r.count--
	return v, nil
}
`, String.raw`package ringbuf

import "testing"

func TestRingFIFO(t *testing.T) {
	var items [4]uint32
	r := New(items[:], 0)
	if err := r.Push(10); err != nil {
		t.Fatal("empty ring has room:", err)
	}
	if err := r.Push(20); err != nil {
		t.Fatal("one of four used:", err)
	}
	a, err := r.Pop()
	if err != nil {
		t.Fatal("two queued:", err)
	}
	if a != 10 || r.Len() != 1 {
		t.Fatalf("pop = %d, len = %d; want 10, 1", a, r.Len())
	}
}
`],
  },
  "ledger": {
    rust: [String.raw`pub const ACCOUNTS_MAX: usize = 1024;
pub const BALANCE_MAX: u64 = 1_000_000_000_000;

#[derive(Debug)]
pub enum TransferErr {
    NoSuchAccount,
    SameAccount,
    Insufficient,
    Overflow,
    Denied,
}

#[derive(Debug)]
pub enum ExecErr {
    Transfer(TransferErr),
    JournalFull,
}

pub trait Auth {
    fn approves(&mut self, src: usize, dst: usize, amount: u64) -> bool;
}

pub trait Journal {
    fn append(&mut self, src: usize, dst: usize, amount: u64, at: u64) -> bool;
}

pub trait Clock {
    fn now(&mut self) -> u64;
}

struct Account {
    id: u32,
    balance: u64,
}

pub struct Ledger {
    accounts: [Account; ACCOUNTS_MAX],
}

pub struct Grant {
    src: usize,
    dst: usize,
    amount: u64,
}

pub fn genesis(seed: u64) -> Ledger {
    assert!(seed <= BALANCE_MAX);
    let mut accounts = std::array::from_fn(|i| Account {
        id: i as u32,
        balance: 0,
    });
    accounts[0].balance = seed;
    Ledger { accounts }
}

fn validate(l: &Ledger, src: usize, dst: usize, amount: u64) -> Result<(), TransferErr> {
    if src >= ACCOUNTS_MAX || dst >= ACCOUNTS_MAX {
        return Err(TransferErr::NoSuchAccount);
    }
    if src == dst {
        return Err(TransferErr::SameAccount);
    }
    if l.accounts[src].balance < amount {
        return Err(TransferErr::Insufficient);
    }
    if BALANCE_MAX - l.accounts[dst].balance < amount {
        return Err(TransferErr::Overflow);
    }
    Ok(())
}

fn apply(l: &mut Ledger, src: usize, dst: usize, amount: u64) {
    l.accounts[src].balance -= amount;
    l.accounts[dst].balance += amount;
}

pub fn authorize(
    l: &Ledger,
    auth: &mut impl Auth,
    src: usize,
    dst: usize,
    amount: u64,
) -> Result<Grant, TransferErr> {
    validate(l, src, dst, amount)?;
    if !auth.approves(src, dst, amount) {
        return Err(TransferErr::Denied);
    }
    Ok(Grant { src, dst, amount })
}

pub fn execute(
    l: &mut Ledger,
    g: Grant,
    journal: &mut impl Journal,
    clock: &mut impl Clock,
) -> Result<(), ExecErr> {
    let Grant { src, dst, amount } = g;
    validate(l, src, dst, amount).map_err(ExecErr::Transfer)?;
    if !journal.append(src, dst, amount, clock.now()) {
        return Err(ExecErr::JournalFull);
    }
    apply(l, src, dst, amount);
    Ok(())
}
`],
    verus: [String.raw`use vstd::array::*;
use vstd::prelude::*;

verus! {

pub const ACCOUNTS_MAX: usize = 1024;
pub const BALANCE_MAX: u64 = 1_000_000_000_000;

#[derive(Debug)]
pub enum TransferErr {
    NoSuchAccount,
    SameAccount,
    Insufficient,
    Overflow,
    Denied,
}

#[derive(Debug)]
pub enum ExecErr {
    Transfer(TransferErr),
    JournalFull,
}

pub trait Auth {
    fn approves(&mut self, src: usize, dst: usize, amount: u64) -> bool;
}

pub trait Journal {
    fn append(&mut self, src: usize, dst: usize, amount: u64, at: u64) -> bool;
}

pub trait Clock {
    fn now(&mut self) -> u64;
}

#[derive(Clone, Copy)]
struct Account {
    id: u32,
    balance: u64,
}

pub struct Ledger {
    accounts: [Account; ACCOUNTS_MAX],
}

impl Ledger {
    pub closed spec fn valid(&self) -> bool {
        forall|i: int| 0 <= i < ACCOUNTS_MAX ==> #[trigger] self.balance(i) <= BALANCE_MAX
    }

    pub closed spec fn balance(&self, i: int) -> int {
        self.accounts@[i].balance as int
    }

    pub closed spec fn total(&self) -> int {
        sum(self.accounts@)
    }
}

pub struct Grant {
    src: usize,
    dst: usize,
    amount: u64,
}

spec fn sum(a: Seq<Account>) -> int
    decreases a.len(),
{
    if a.len() == 0 { 0 } else { a[0].balance + sum(a.drop_first()) }
}

proof fn sum_zero(a: Seq<Account>)
    requires forall|i: int| 0 <= i < a.len() ==> a[i].balance == 0,
    ensures sum(a) == 0,
    decreases a.len(),
{
    if a.len() > 0 {
        sum_zero(a.drop_first());
    }
}

proof fn sum_update(a: Seq<Account>, i: int, b: Account)
    requires 0 <= i < a.len(),
    ensures sum(a.update(i, b)) == sum(a) + b.balance - a[i].balance,
    decreases a.len(),
{
    if i == 0 {
        assert(a.update(i, b).drop_first() =~= a.drop_first());
    } else {
        assert(a.update(i, b).drop_first() =~= a.drop_first().update(i - 1, b));
        sum_update(a.drop_first(), i - 1, b);
    }
}

pub fn genesis(seed: u64) -> (l: Ledger)
    requires seed <= BALANCE_MAX,
    ensures l.valid(), l.total() == seed,
{
    let mut accounts = [Account { id: 0, balance: 0 }; ACCOUNTS_MAX];
    let mut i = 0usize;
    while i < ACCOUNTS_MAX
        invariant
            i <= ACCOUNTS_MAX,
            forall|k: int| 0 <= k < ACCOUNTS_MAX ==> accounts@[k].balance == 0,
        decreases ACCOUNTS_MAX - i,
    {
        accounts.set(i, Account { id: i as u32, balance: 0 });
        i += 1;
    }
    let first = Account { id: 0, balance: seed };
    proof {
        sum_zero(accounts@);
        sum_update(accounts@, 0, first);
    }
    accounts.set(0, first);
    Ledger { accounts }
}

spec fn can_apply(l: &Ledger, src: usize, dst: usize, amount: u64) -> bool {
    src < ACCOUNTS_MAX && dst < ACCOUNTS_MAX && src != dst
        && l.balance(src as int) >= amount && l.balance(dst as int) + amount <= BALANCE_MAX
}

fn validate(l: &Ledger, src: usize, dst: usize, amount: u64) -> (r: Result<(), TransferErr>)
    requires l.valid(),
    ensures r.is_ok() ==> can_apply(l, src, dst, amount),
{
    if src >= ACCOUNTS_MAX || dst >= ACCOUNTS_MAX {
        return Err(TransferErr::NoSuchAccount);
    }
    if src == dst {
        return Err(TransferErr::SameAccount);
    }
    if l.accounts[src].balance < amount {
        return Err(TransferErr::Insufficient);
    }
    assert(l.accounts@[dst as int].balance <= BALANCE_MAX);
    if BALANCE_MAX - l.accounts[dst].balance < amount {
        return Err(TransferErr::Overflow);
    }
    Ok(())
}

fn apply(l: &mut Ledger, src: usize, dst: usize, amount: u64)
    requires old(l).valid(), can_apply(old(l), src, dst, amount),
    ensures l.valid(), l.total() == old(l).total(),
{
    let a = l.accounts[src];
    let b = l.accounts[dst];
    let debit = Account { balance: a.balance - amount, ..a };
    let credit = Account { balance: b.balance + amount, ..b };
    proof { sum_update(l.accounts@, src as int, debit); }
    l.accounts.set(src, debit);
    proof { sum_update(l.accounts@, dst as int, credit); }
    l.accounts.set(dst, credit);
}

pub fn authorize<A: Auth>(
    l: &Ledger, auth: &mut A, src: usize, dst: usize, amount: u64,
) -> (r: Result<Grant, TransferErr>)
    requires l.valid(),
{
    match validate(l, src, dst, amount) {
        Ok(()) => {},
        Err(e) => return Err(e),
    }
    if !auth.approves(src, dst, amount) {
        return Err(TransferErr::Denied);
    }
    Ok(Grant { src, dst, amount })
}

pub fn execute<J: Journal, C: Clock>(
    l: &mut Ledger, g: Grant, journal: &mut J, clock: &mut C,
) -> (r: Result<(), ExecErr>)
    requires old(l).valid(),
    ensures
        l.valid(),
        r.is_ok() ==> l.total() == old(l).total(),
        r.is_err() ==> *l == *old(l),
{
    let Grant { src, dst, amount } = g;
    match validate(l, src, dst, amount) {
        Ok(()) => {},
        Err(e) => return Err(ExecErr::Transfer(e)),
    }
    if !journal.append(src, dst, amount, clock.now()) {
        return Err(ExecErr::JournalFull);
    }
    apply(l, src, dst, amount);
    Ok(())
}

}
`],
    zig: [String.raw`const std = @import("std");

pub const accounts_max = 1024;
pub const balance_max: u64 = 1_000_000_000_000;

pub const TransferErr = error{ NoSuchAccount, SameAccount, Insufficient, Overflow, Denied };
pub const ExecErr = TransferErr || error{JournalFull};

const Account = struct {
    id: u32,
    balance: u64,
};

pub const Ledger = struct {
    accounts: [accounts_max]Account,
};

pub const Grant = struct {
    src: usize,
    dst: usize,
    amount: u64,
};

pub fn genesis(seed: u64) Ledger {
    std.debug.assert(seed <= balance_max);
    var accounts: [accounts_max]Account = undefined;
    for (&accounts, 0..) |*account, i| {
        account.* = .{ .id = @intCast(i), .balance = 0 };
    }
    accounts[0].balance = seed;
    return .{ .accounts = accounts };
}

fn validate(l: *const Ledger, src: usize, dst: usize, amount: u64) TransferErr!void {
    if (src >= accounts_max or dst >= accounts_max) return error.NoSuchAccount;
    if (src == dst) return error.SameAccount;
    if (l.accounts[src].balance < amount) return error.Insufficient;
    if (balance_max - l.accounts[dst].balance < amount) return error.Overflow;
}

fn apply(l: *Ledger, src: usize, dst: usize, amount: u64) void {
    l.accounts[src].balance -= amount;
    l.accounts[dst].balance += amount;
}

pub fn authorize(l: *const Ledger, auth: anytype, src: usize, dst: usize, amount: u64) TransferErr!Grant {
    try validate(l, src, dst, amount);
    if (!auth.approves(src, dst, amount)) return error.Denied;
    return .{ .src = src, .dst = dst, .amount = amount };
}

pub fn execute(l: *Ledger, g: *?Grant, journal: anytype, clock: anytype) ExecErr!void {
    const grant = g.*.?;
    g.* = null;
    const src = grant.src;
    const dst = grant.dst;
    const amount = grant.amount;
    try validate(l, src, dst, amount);
    if (!journal.append(src, dst, amount, clock.now())) return error.JournalFull;
    apply(l, src, dst, amount);
}
`],
    go: [String.raw`package ledger

const (
	AccountsMax        = 1024
	BalanceMax  uint64 = 1_000_000_000_000
)

type TransferErr string

func (e TransferErr) Error() string { return string(e) }

const (
	NoSuchAccount TransferErr = "no such account"
	SameAccount   TransferErr = "same account"
	Insufficient  TransferErr = "insufficient funds"
	Overflow      TransferErr = "balance overflow"
	Denied        TransferErr = "transfer denied"
	JournalFull   TransferErr = "journal full"
)

type Auth interface {
	Approves(src, dst uint, amount uint64) bool
}

type Journal interface {
	Append(src, dst uint, amount, at uint64) bool
}

type Clock interface {
	Now() uint64
}

type account struct {
	id      uint32
	balance uint64
}

type Ledger struct {
	accounts [AccountsMax]account
}

type Grant struct {
	ticket *transfer
}

type transfer struct {
	src, dst uint
	amount   uint64
	spent    bool
}

func Genesis(seed uint64) Ledger {
	if seed > BalanceMax {
		panic("seed exceeds balance limit")
	}
	var l Ledger
	for i := range l.accounts {
		l.accounts[i].id = uint32(i)
	}
	l.accounts[0].balance = seed
	return l
}

func validate(l *Ledger, src, dst uint, amount uint64) error {
	if src >= AccountsMax || dst >= AccountsMax {
		return NoSuchAccount
	}
	if src == dst {
		return SameAccount
	}
	if l.accounts[src].balance < amount {
		return Insufficient
	}
	if BalanceMax-l.accounts[dst].balance < amount {
		return Overflow
	}
	return nil
}

func apply(l *Ledger, src, dst uint, amount uint64) {
	l.accounts[src].balance -= amount
	l.accounts[dst].balance += amount
}

func Authorize(l *Ledger, auth Auth, src, dst uint, amount uint64) (Grant, error) {
	if err := validate(l, src, dst, amount); err != nil {
		return Grant{}, err
	}
	if !auth.Approves(src, dst, amount) {
		return Grant{}, Denied
	}
	return Grant{ticket: &transfer{src: src, dst: dst, amount: amount}}, nil
}

func Execute(l *Ledger, g Grant, journal Journal, clock Clock) error {
	t := g.ticket
	if t == nil || t.spent {
		panic("execute requires an unused grant")
	}
	t.spent = true
	if err := validate(l, t.src, t.dst, t.amount); err != nil {
		return err
	}
	if !journal.Append(t.src, t.dst, t.amount, clock.Now()) {
		return JournalFull
	}
	apply(l, t.src, t.dst, t.amount)
	return nil
}
`],
  },
  "frame-parser": {
    rust: [String.raw`pub const HEADER_LEN: usize = 4;
pub const PAYLOAD_MAX: usize = 1024;
pub const FRAMES_MAX: usize = 256;

#[derive(Debug)]
pub enum FrameErr {
    Short,
    TooLong,
    BadSum,
}

#[derive(Debug)]
pub enum StreamErr {
    Frame(FrameErr),
    TooMany,
}

#[derive(Clone, Copy)]
struct Span {
    lo: usize,
    hi: usize,
}

#[derive(Clone, Copy)]
struct Frame {
    kind: u8,
    body: Span,
    next: usize,
}

pub struct Frames {
    items: [Frame; FRAMES_MAX],
    count: usize,
}

pub fn frames_new() -> Frames {
    let z = Frame {
        kind: 0,
        body: Span { lo: 0, hi: 0 },
        next: 0,
    };
    Frames {
        items: [z; FRAMES_MAX],
        count: 0,
    }
}

fn checksum(src: &[u8], lo: usize, hi: usize) -> u8 {
    src[lo..hi].iter().copied().fold(0, u8::wrapping_add)
}

fn be16(hi: u8, lo: u8) -> usize {
    usize::from(u16::from_be_bytes([hi, lo]))
}

fn parse_frame(src: &[u8], at: usize) -> Result<Frame, FrameErr> {
    if src.len() - at < HEADER_LEN {
        return Err(FrameErr::Short);
    }
    let len = be16(src[at + 1], src[at + 2]);
    if len > PAYLOAD_MAX {
        return Err(FrameErr::TooLong);
    }
    let lo = at + HEADER_LEN;
    if src.len() - lo < len {
        return Err(FrameErr::Short);
    }
    let hi = lo + len;
    if checksum(src, lo, hi) != src[at + 3] {
        return Err(FrameErr::BadSum);
    }
    Ok(Frame {
        kind: src[at],
        body: Span { lo, hi },
        next: hi,
    })
}

pub fn parse_all(src: &[u8], out: &mut Frames) -> Result<(), StreamErr> {
    out.count = 0;
    let mut at = 0;
    while at < src.len() {
        if out.count == FRAMES_MAX {
            return Err(StreamErr::TooMany);
        }
        let f = parse_frame(src, at).map_err(StreamErr::Frame)?;
        at = f.next;
        out.items[out.count] = f;
        out.count += 1;
    }
    Ok(())
}

pub fn payload_bytes<'a>(frames: &Frames, src: &'a [u8], k: usize) -> &'a [u8] {
    assert!(k < frames.count);
    let b = frames.items[k].body;
    &src[b.lo..b.hi]
}
`],
    verus: [String.raw`use vstd::array::*;
use vstd::prelude::*;
use vstd::slice::slice_subrange;

verus! {

pub const HEADER_LEN: usize = 4;
pub const PAYLOAD_MAX: usize = 1024;
pub const FRAMES_MAX: usize = 256;

#[derive(Debug)]
pub enum FrameErr {
    Short,
    TooLong,
    BadSum,
}

#[derive(Debug)]
pub enum StreamErr {
    Frame(FrameErr),
    TooMany,
}

#[derive(Clone, Copy)]
struct Span {
    lo: usize,
    hi: usize,
}

impl Span {
    spec fn valid(self) -> bool {
        self.lo <= self.hi && self.hi - self.lo <= PAYLOAD_MAX
    }
}

#[derive(Clone, Copy)]
struct Frame {
    kind: u8,
    body: Span,
    next: usize,
}

pub struct Frames {
    items: [Frame; FRAMES_MAX],
    count: usize,
}

impl Frames {
    pub closed spec fn count(&self) -> int { self.count as int }

    pub closed spec fn valid(&self) -> bool {
        self.count <= FRAMES_MAX && forall|i: int| 0 <= i < FRAMES_MAX
            ==> #[trigger] self.items@[i].body.valid()
    }

    pub closed spec fn end(&self, i: int) -> int { self.items@[i].body.hi as int }

    pub closed spec fn fits(&self, len: int) -> bool {
        forall|i: int| 0 <= i < self.count() ==> #[trigger] self.end(i) <= len
    }
}

pub fn frames_new() -> (out: Frames)
    ensures out.valid(), out.count() == 0,
{
    let z = Frame { kind: 0, body: Span { lo: 0, hi: 0 }, next: 0 };
    Frames { items: [z; FRAMES_MAX], count: 0 }
}

fn checksum(src: &[u8], lo: usize, hi: usize) -> u8
    requires lo <= hi <= src.len(),
{
    let mut acc = 0u8;
    let mut i = lo;
    while i < hi
        invariant lo <= i <= hi <= src.len(),
        decreases hi - i,
    {
        acc = acc.wrapping_add(src[i]);
        i += 1;
    }
    acc
}

fn be16(hi: u8, lo: u8) -> (n: usize)
    ensures n <= 65_535,
{
    hi as usize * 256 + lo as usize
}

fn parse_frame(src: &[u8], at: usize) -> (r: Result<Frame, FrameErr>)
    requires at <= src.len(),
    ensures match r {
        Ok(f) => f.body.valid() && at < f.next <= src.len() && f.body.hi == f.next,
        Err(_) => true,
    },
{
    if src.len() - at < HEADER_LEN {
        return Err(FrameErr::Short);
    }
    let len = be16(src[at + 1], src[at + 2]);
    if len > PAYLOAD_MAX {
        return Err(FrameErr::TooLong);
    }
    let lo = at + HEADER_LEN;
    if src.len() - lo < len {
        return Err(FrameErr::Short);
    }
    let hi = lo + len;
    if checksum(src, lo, hi) != src[at + 3] {
        return Err(FrameErr::BadSum);
    }
    Ok(Frame { kind: src[at], body: Span { lo, hi }, next: hi })
}

pub fn parse_all(src: &[u8], out: &mut Frames) -> (r: Result<(), StreamErr>)
    requires old(out).valid(),
    ensures out.valid(), out.fits(src@.len() as int),
{
    out.count = 0;
    let mut at = 0usize;
    while at < src.len()
        invariant
            at <= src.len(),
            out.valid(), out.fits(src@.len() as int),
        decreases src.len() - at,
    {
        if out.count == FRAMES_MAX {
            return Err(StreamErr::TooMany);
        }
        let f = match parse_frame(src, at) {
            Ok(f) => f,
            Err(e) => return Err(StreamErr::Frame(e)),
        };
        at = f.next;
        out.items.set(out.count, f);
        out.count += 1;
    }
    Ok(())
}

pub fn payload_bytes<'a>(frames: &Frames, src: &'a [u8], k: usize) -> (r: &'a [u8])
    requires frames.valid(), k < frames.count(), frames.end(k as int) <= src@.len(),
    ensures r@.len() <= PAYLOAD_MAX,
{
    let b = frames.items[k].body;
    assert(b.valid());
    slice_subrange(src, b.lo, b.hi)
}

}
`],
    zig: [String.raw`const std = @import("std");

pub const header_len = 4;
pub const payload_max = 1024;
pub const frames_max = 256;

pub const FrameErr = error{ Short, TooLong, BadSum };
pub const StreamErr = FrameErr || error{TooMany};

const Span = struct {
    lo: usize,
    hi: usize,
};

const Frame = struct {
    kind: u8,
    body: Span,
    next: usize,
};

pub const Frames = struct {
    items: [frames_max]Frame,
    count: usize,
};

pub fn framesNew() Frames {
    const z: Frame = .{ .kind = 0, .body = .{ .lo = 0, .hi = 0 }, .next = 0 };
    return .{ .items = @splat(z), .count = 0 };
}

fn checksum(src: []const u8, lo: usize, hi: usize) u8 {
    var acc: u8 = 0;
    for (src[lo..hi]) |b| acc +%= b;
    return acc;
}

fn be16(hi: u8, lo: u8) usize {
    return (@as(usize, hi) << 8) | lo;
}

fn parseFrame(src: []const u8, at: usize) FrameErr!Frame {
    if (src.len - at < header_len) return error.Short;
    const len = be16(src[at + 1], src[at + 2]);
    if (len > payload_max) return error.TooLong;
    const lo = at + header_len;
    if (src.len - lo < len) return error.Short;
    const hi = lo + len;
    if (checksum(src, lo, hi) != src[at + 3]) return error.BadSum;
    return .{ .kind = src[at], .body = .{ .lo = lo, .hi = hi }, .next = hi };
}

pub fn parseAll(src: []const u8, out: *Frames) StreamErr!void {
    out.count = 0;
    var at: usize = 0;
    while (at < src.len) {
        if (out.count == frames_max) return error.TooMany;
        const f = try parseFrame(src, at);
        at = f.next;
        out.items[out.count] = f;
        out.count += 1;
    }
}

pub fn payloadBytes(frames: *const Frames, src: []const u8, k: usize) []const u8 {
    std.debug.assert(k < frames.count);
    const b = frames.items[k].body;
    return src[b.lo..b.hi];
}
`],
    go: [String.raw`package frameparser

const (
	HeaderLen  = 4
	PayloadMax = 1024
	FramesMax  = 256
)

type FrameErr string

func (e FrameErr) Error() string { return string(e) }

const (
	Short   FrameErr = "short frame"
	TooLong FrameErr = "payload too long"
	BadSum  FrameErr = "bad checksum"
	TooMany FrameErr = "too many frames"
)

type span struct {
	lo, hi int
}

type frame struct {
	kind byte
	body span
	next int
}

type Frames struct {
	items [FramesMax]frame
	count int
}

func FramesNew() Frames { return Frames{} }

func checksum(src []byte, lo, hi int) byte {
	var acc byte
	for _, b := range src[lo:hi] {
		acc += b
	}
	return acc
}

func be16(hi, lo byte) int { return int(hi)<<8 | int(lo) }

func parseFrame(src []byte, at int) (frame, error) {
	if len(src)-at < HeaderLen {
		return frame{}, Short
	}
	n := be16(src[at+1], src[at+2])
	if n > PayloadMax {
		return frame{}, TooLong
	}
	lo := at + HeaderLen
	if len(src)-lo < n {
		return frame{}, Short
	}
	hi := lo + n
	if checksum(src, lo, hi) != src[at+3] {
		return frame{}, BadSum
	}
	return frame{kind: src[at], body: span{lo, hi}, next: hi}, nil
}

func ParseAll(src []byte, out *Frames) error {
	out.count = 0
	for at := 0; at < len(src); {
		if out.count == FramesMax {
			return TooMany
		}
		f, err := parseFrame(src, at)
		if err != nil {
			return err
		}
		at = f.next
		out.items[out.count] = f
		out.count++
	}
	return nil
}

func PayloadBytes(frames *Frames, src []byte, k int) []byte {
	if k < 0 || k >= frames.count {
		panic("index outside parsed prefix")
	}
	b := frames.items[k].body
	if b.hi > len(src) {
		panic("span exceeds input length")
	}
	return src[b.lo:b.hi:b.hi]
}
`],
  },
}

await main(process.argv.slice(2))
