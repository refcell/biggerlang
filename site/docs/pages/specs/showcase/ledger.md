---
title: Ledger transfer
description: A bounded ledger that separates authorization, journaling, and balance mutation, with a proof of conservation.
---

# Ledger transfer

A `Grant` authorizes one attempt to transfer an amount between two accounts. It does not reserve funds. `execute` consumes the grant, validates the **current** balances, and asks the journal to append before touching the ledger. The success contract promises conservation; the implicit failure contract promises no ledger change at all.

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

## Why the sum is conserved

`total` is a ghost function over mathematical integers. It projects **only** `balance`. At genesis the repeated zero literal gives a zero total. The bounded loop writes `id`, so the disjoint-field frame preserves both the sum and the fact that each balance is zero. The final point update replaces one zero with `seed`; the precondition proves that this write also preserves the account invariant. Result-slot construction avoids copying a second 16 KiB account array.

`validate` establishes valid, distinct indices before its postconditions read either balance. It checks destination room by subtraction: the account invariant makes `BALANCE_MAX - balance` defined, even when adding the proposed amount first would overflow. `apply` uses the resulting facts to prove both element writes safe. All summands other than the source are unchanged by the debit; all other than the destination are unchanged by the credit. The two changes to `total` are exactly `-amount` and `+amount`.

## Authority is not a balance proof

The cap modes identify every effect. `authorize` can ask `Auth` for approval but cannot write a journal. `execute` can read `Clock` and call `Journal` but cannot mint a replacement approval by calling `Auth`. `Grant` is linear data, not a capability: `take` transfers ownership, and the defining package consumes it by destructuring it before any possible failure.

Between approval and execution another transfer may have spent the funds. Revalidation is therefore necessary even with an authentic grant. The enum spread lets `try` propagate validation failures without changing their tag identity. After the journal accepts, only the private `apply` remains; it has no failure result. This ordering gives `l == old(l)` on every ordinary failure. That frame concerns `l`, not a rollback of clock reads or journal effects. A failed attempt consumes the grant just as a successful one does.
