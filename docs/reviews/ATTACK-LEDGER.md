# Attack on the ledger: make or steal money

22 Dec 2026, branch `audit`, code at 629a731. Read line by line: `bhram-core`,
`bhram-ledger`, `bhram-script`, `bhram-programs`, `bhram-vm`. Where a path ended
in the node (`pool.rs`, `shared.rs`, `node.rs`) it was followed to its end there.
Not read: the inside of the private, offline, zones and island modules.

**Reading, not running.** No test below was run. All of them pass the type
check (`cargo check --tests`) in a copy of the tree, except the node test of L3
and the test of L12, for which the shared build directory never came free. What was measured is said to be
measured; all other times and costs are calculated from the code.

## What became of them (branch ledgerfix)

| # | Repair |
|---|---|
| L1 | `table.rs` is a hash tree with one short way for each change; notes that stay are paid for by their bytes, in the ledger and in programs. The recount at each epoch still walks all records. |
| L2 | New engine. Owner, 22 Dec: during the start the starters alone hold a quorum. |
| L3 | Free notices and proofs go before every payment, one of a sort and validator at a time. |
| L4 | 10 claims a block, 1 % of the cap in all. |
| L5 | New engine. Owner, 22 Dec: vote pay that nobody claims is never issued, so leaving somebody out earns nothing. |
| L6 | A signature that nobody asked for refuses the transaction. |
| L7 | A false element is `BadSignature`, for which nodes punish the sender. |
| L8 | New engine: the wait to leave counts from the last vote that used the money. |
| L9 | The number of a first leader chain is the minute the network starts. |
| L10 | Gone with the tree of L1. |
| L11 | Secrets are exactly 32 bytes; the tools refuse to make a hash of any other. A wallet cannot check the other chain of a swap. |
| L12 | At most 7 starters, with validator keys. |

The tests are in the crates (`bhram-ledger/tests/attack.rs` and beside the
rules). Below stands the report as it was written, with the first drafts of the
tests.

## Result

**No way to create a coin and no way to take somebody else's note, bond or
stake was found.** What was found stops the network, or shifts rewards, for
very little money. Three of these need an answer before a public start.

| # | Finding | Severity | Costs the attacker |
|---|---|---|---|
| L1 | State is almost free, and every block re-hashes whole buckets of it | critical | about 31 BHRAM: seconds of hashing per block, for good |
| L2 | During the start one silent newcomer stops the chain for good | critical | 100 to 350 BHRAM, free from the test faucet |
| L3 | Full blocks keep validator notices out until nobody can lead | high | 0.026 BHRAM a block |
| L4 | Free faucet claims fill blocks and use up the whole supply (test build) | high, test build only | nothing |
| L5 | A leader leaves votes out and is paid more | medium | nothing |
| L6 | Anybody can add signatures to anybody's transaction | medium | nothing |
| L7 | False chain elements: 65,536 hashes at every node, no penalty | medium | one bonded validator |
| L8 | A drawn seat outlives the bond that won it | medium | nothing |
| L9 | A restarted network repeats its leaders' values | medium | nothing |
| L10 | A crowded corner cannot be proved to a wallet | low | about 4 BHRAM, an hour or more of signing |
| L11 | A hashlock can be made that only its maker can profit from | low | nothing |
| L12 | Genesis accepts 8 to 100 starters; the document says 1 to 7 | low | trusted author |

Tests: L1b, L4b, L7 and L10 go inside the named source file, because they need
private fields. The others are new files. All are expected to **fail** today.

---

## L1. State is almost free, and every block re-hashes it

**Path.** `Tx::check_shape` asks for `fee >= MIN_FEE_MICRO` (0.001 BHRAM) and
nothing by size. `Ledger::apply_tx` adds nothing. An output needs 1 micro-BHRAM.
Notes stay until spent. `Table::root` then re-hashes, for every bucket with one
change, **all** entries of that bucket (`entries(&self.map, b)`), and there are
4,096 buckets for ever. Work per block is therefore proportional to all notes,
not to the notes that changed. `Ledger::audit` walks all of them again every epoch.

**Input.** A transfer with one input and 64 plain outputs of 1 micro-BHRAM:
10,070 bytes, fee 0.001 BHRAM. 416 of them fill a block: 26,600 new notes for
0.42 BHRAM.

**Effect.** An entry costs about four SHA3 blocks. Measured here (openssl, load
12): 217 MB/s, so 0.3 microseconds a block and about 1.25 microseconds an entry.

| Notes | Fees and value | Blocks to make them | Hashing in a block that touches every bucket | in a block of 400 payments (about a quarter of the buckets) |
|---|---|---|---|---|
| 2 million | 31 + 2 BHRAM | 75 | 2.5 s | 0.6 s |
| 10 million | 156 + 10 BHRAM | 376 | 12.5 s | 3 s |

Once for the proposer and once for every validator, in every block from then
on. The target is 1.5 s. Nobody can remove the notes but their owner.

For bytes instead of count: 64 outputs with a budget lock and 16 payees are
41 KB of state for 0.001 BHRAM, so 1 GB for about 25 BHRAM. The programs module
asks 100 micro-BHRAM a byte for the same thing (`STORAGE_PER_BYTE`), 4,100 times
as much. It undercuts itself too: an asset note that stays is paid with
`COST_PER_NOTE` or `Op::Pay`, 30 micro-BHRAM, instead of 27,300.

**Root fix.** Both halves; one alone does not do it.
1. `table.rs`: below the bucket a binary tree by the remaining key bits (a
   compressed sparse Merkle tree) with stored inner hashes. A change then costs
   log n hashes. Proof formats of `EntryProof` and `GroupProof` change; L10 goes
   away with it.
2. One price for a byte that stays, used by ledger and programs alike: fee at
   least `MIN_FEE + STORAGE_PER_BYTE * max(0, new record bytes - removed record
   bytes)`, plus a small price for each byte of the transaction itself (L3).
   Spending notes together then stays cheap. **The price is the owner's to
   set**: at today's `STORAGE_PER_BYTE` and `RECORD_BYTES` a payment that leaves
   one note more than it took would cost about 0.03 BHRAM.

```rust
// crates/bhram-ledger/tests/attack_ledger.rs  (head for L1, L2, L4, L5, L6, L8, L9)
mod common;
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use common::*;

const EPOCH: u64 = 10 * HEARTBEAT_MS;

fn leader(c: &Chain) -> OwnerCommit {
    let h = c.ledger.height() + 1;
    c.ledger.validators_at(h).unwrap().proposer(&c.net(), h, 0).id
}

#[test]
fn state_that_stays_is_paid_by_its_size() {
    let mut c = Chain::new(1, EPOCH);
    let a = key(3, 0);
    c.fund(&a, 1);
    let mut payees: Vec<_> = (0..16u8).map(|i| OwnerCommit([i + 1; 32])).collect();
    payees.sort();
    let lock = Lock::Allowance(Allowance {
        spender: a.commit(),
        limit: amt(1),
        period_ms: Lock::MIN_PERIOD_MS,
        start_ms: 1,
        expires_at_ms: Some(2),
        payees,
        revocable: true,
        period: 0,
        spent: Amount::ZERO,
    });
    let n = c.ledger.notes_of(&a.commit())[0].clone();
    let junk = TxOut { value: amt(1), owner: a.commit(), lock: Some(lock) };
    let mut outputs = vec![junk; 63];
    outputs.push(TxOut {
        value: amt(n.value.micro() - 63 - MIN_FEE_MICRO),
        owner: a.commit(),
        lock: None,
    });
    let inputs = vec![TxIn { note: n.id, unlock: Unlock::Key }];
    let fee = amt(MIN_FEE_MICRO);
    let mut tx = Tx::new(c.net(), Payload::Transfer, inputs, outputs, fee, 0);
    tx.sign(&a).unwrap();
    let kept: usize = tx.output_notes().iter().map(|n| n.to_bytes().len()).sum();
    assert!(kept > 40_000, "{kept} bytes for ever");
    assert!(c.ledger.check_tx(&tx).is_err(), "{kept} bytes of state for 0.001 BHRAM");
}
```
```rust
// crates/bhram-ledger/src/table.rs, in `mod tests`
#[test]
fn one_change_costs_the_same_in_a_large_table() {
    let key = |i: u64| Hash32(tagged_hash("t", &[&i.to_le_bytes()]));
    let time = |n: u64| {
        let mut t = Table::<Hash32, u64>::new();
        (0..n).for_each(|i| t.insert(key(i), i));
        t.root();
        let at = std::time::Instant::now();
        for i in 0..200 {
            t.insert(key(i), i + 1);
            t.root();
        }
        at.elapsed()
    };
    let (small, large) = (time(4_096), time(2_000_000));
    assert!(large < small * 4, "{small:?} with 4,096 records, {large:?} with 2 million");
}
```
```rust
// crates/bhram-programs/tests/attack_programs.rs
mod common;
use bhram_core::*;
use bhram_programs::*;
use bhram_vm::fees::{RECORD_BYTES, STORAGE_PER_BYTE};
use common::*;

#[test]
fn a_note_that_stays_costs_what_its_record_costs() {
    let w = World::new(600_000);
    let to = OwnerCommit([1; 32]);
    let run = |n: usize| Run {
        version: RUN_VERSION,
        owner: to,
        deposit: Amount::ZERO,
        notes: vec![],
        steps: vec![Step::Send { asset: Hash32([2; 32]), units: 1, to }; n],
        guarantees: vec![],
        before_ms: 0,
    };
    let one = price(w.store(), &run(2)).unwrap().fee - price(w.store(), &run(1)).unwrap().fee;
    let record = AssetNote { tag: (), asset: Hash32([2; 32]), units: 1, owner: to };
    let bytes = record.to_bytes().len() as u64 + RECORD_BYTES;
    assert!(one >= bytes * STORAGE_PER_BYTE, "{one} micro-BHRAM for {bytes} bytes for ever");
}
```

## L2. One silent newcomer stops the chain during the start

**Path.** `Ledger::weights`: each starter weighs
`max(ceil(others / n), 100 BHRAM, largest starter bond)`. A quorum is
`floor(2 * total / 3) + 1`. The starters lose it as soon as the newcomers weigh
**half** as much as they do. The comment above the function says "as much as they
weigh at least", which is twice too much. Epochs turn only with blocks, so a silent
member is never made dormant and there is no way back.

**Input.** `Bond` with a fresh key, wait two epochs for the seat, switch the
machine off.

| Starters (no own bonds) | They weigh | Newcomer bonds | Total | Quorum |
|---|---|---|---|---|
| 1 or 2 | 100 or 200 | 100 (the minimum) | 200 or 300 | 134 or 201 |
| 3 | 300 | 150 | 450 | 301 |
| 7 | 700 | 350 | 1,050 | 701 |

**Effect.** No block ever again: all payments of everybody stop until people
step in. The faucet gives 1,000 test coins to an address, so on the test network
this is free. The start lasts until 1,000,000 BHRAM are minted: 27 days at the full
rate, about 190 days with one validator. That a third can stop a BFT chain is
known and written down; that a third costs 350 BHRAM for that long is not.

**Root fix.** While the start lasts, starters together must hold a quorum
alone: `each = max(floor(2 * others / n) + 1, START_BOND, most)`. Checked for
every n from 1 to 7: the sum is never below the quorum. It turns round the
present rule that neither side can go on without the other, and the test
`starters_and_newcomers_need_each_other`, so **it needs the owner's yes**.
Until then the starters can protect themselves: one starter that bonds X lifts
every starter to X, and the attack then costs n * X / 2. The joined voting
design should be asked the same question.

```rust
#[test]
fn a_silent_newcomer_cannot_stop_the_start() {
    for (starters, coins) in [(1u8, 100u64), (3, 150), (7, 350)] {
        let mut c = Chain::new(starters, EPOCH);
        let (w, v) = (key(4, 0), key(5, 0));
        c.fund(&w, coins.div_ceil(100) + 1);
        let tx = c.bond(&w, &v, bhram(coins));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v.clone());
        c.until_seated(&v);
        let set = c.ledger.validators_at(c.ledger.height() + 1).unwrap();
        let old: u64 = (0..starters).map(|i| set.get(&key(1, i).commit()).unwrap().weight).sum();
        assert!(old >= set.quorum(), "{starters} starters: {old} of {}", set.quorum());
    }
}
```

## L3. Full blocks keep validator notices out until nobody can lead

**Path.** `RegisterChain`, `ChainCatchUp`, `EmergencyVote` and `CanaryClaim`
carry no fee by rule. `Pool::add` gives rate `u64::MAX` only to `Evidence` and free
module proofs; these four get rate 0, the last place. `Pool::candidates` stops
at 4 MB. A full pool refuses rate 0 outright (`Refusal::Full`). The proposer's own
renewal goes through the same pool (`leader_chains` in `node.rs`).

**Input.** Transfers of 158 KB: 64 outputs with a full budget lock and 16
signers, fee 0.001 BHRAM, rate 6. 26 fill a block: 0.026 BHRAM.

**Effect.** Any payer comes before every notice.
- *The chain ends.* A leader chain covers 2^20 heights and a new one may be sent
  when half are left. Whoever keeps blocks full for those 524,288 blocks (nine
  days, about 13,600 BHRAM) lets every chain run out. `choose_validators` then
  keeps the old set, but `mix_in` refuses every block without a chain. The way
  back is itself a `RegisterChain` in a block. Stopped for good.
- *No emergency lock.* Votes and canary claims do not get in for 0.026 BHRAM a
  block, about 1,500 BHRAM a day, in the hour they exist for.

**Root fix.** In `pool.rs` the four kinds go with the proofs, before every
payment. The ledger already caps them (4 a block for the two chain kinds together, 16 for
votes and claims together), so they take at most about 110 KB. Better still, `build_block` puts them first itself, so no node's
pool order matters. With the price per byte of L1 the filler also stops being cheap.

```rust
// crates/bhram-node/src/pool.rs, in `mod tests`
#[test]
fn full_blocks_do_not_keep_validator_notices_out() {
    let mut p = Pool::default();
    for i in 0..40u8 {
        let mut t = tx(i, 1_000);
        // As large as a payment of the smallest fee can be.
        let lock = Lock::MultiKey { threshold: 1, members: vec![OwnerCommit([1; 32]); 160] };
        let out = TxOut { value: Amount::ZERO, owner: OwnerCommit([1; 32]), lock: Some(lock) };
        t.outputs = vec![out; 32];
        assert_eq!(p.add(t, false), Ok(Added::New));
    }
    let v = OwnerCommit([2; 32]);
    for payload in [
        Payload::RegisterChain {
            validator: v,
            chain: LeaderChain { number: 1, first_height: 9, end: Hash32([3; 32]) },
        },
        Payload::ChainCatchUp { validator: v, height: 9, value: Hash32([3; 32]) },
        Payload::EmergencyVote { validator: v, at_ms: 9 },
    ] {
        let t = Tx::new(GenesisHash::ZERO, payload, vec![], vec![], Amount::ZERO, 0);
        p.add(t.clone(), false).unwrap();
        let next = p.candidates(params::MAX_BLOCK_BYTES);
        assert!(next.iter().any(|x| x.hash() == t.hash()), "{:?} never gets a place", t.kind());
    }
}
```

## L4. Free faucet claims (test build only)

**Path.** `draw_faucet` limits amounts, not how many claims: 100 a claim, 1,000
an address, 1,000 a block. An amount of 1 micro-BHRAM is valid. No fee, no
input. New addresses are free (`KeyPair::device` makes them quickly).

**Input and effect.**
- *(a) Blocks filled for nothing.* Claims of 1 micro-BHRAM, 7.5 KB each: 550 fill
  a block, or 35 when padded with strangers' signatures (L6). Paid transactions
  still go first, but every other byte is waste: up to 4 MB a block, and two
  records that stay for each claim. This also makes L1 free.
- *(b) The supply is used up.* Full claims from new addresses are 1,000 BHRAM a
  block. `issued` then reaches the 369,000,000 cap after 369,000 blocks, 6.4 days
  at 1.5 s. `epoch_pool` pays from what is not issued yet, so the emission falls to
  0 for good, and because `minted` stands still the start never ends.

**Root fix.** A claim is exactly `PER_DRAW`; at most 10 a block follows from
that. A total for the faucet's life well below the cap (for example 1 %) in
`Totals`. Better: count test coins in a bucket of their own, outside the cap that
the emission uses. The size of the total is the owner's choice.

```rust
#[test]
fn free_claims_do_not_fill_a_block() {
    let c = Chain::new(1, EPOCH);
    let who: Vec<_> = (0..64u8)
        .map(|i| KeyPair::device(&[i + 1; 32], KeyRole::Wallet).unwrap())
        .collect();
    let claims: Vec<Tx> = who.iter().map(|k| c.faucet_n(k, amt(1), 0)).collect();
    let (b, _) = c.build(MIN_BLOCK_MS, &claims);
    let taken = b.map_or(0, |b| b.txs.len());
    assert!(taken <= 10, "{taken} free transactions in one block");
}
```
```rust
// crates/bhram-ledger/src/transactions.rs, in `mod tests`
#[cfg(feature = "testnet")]
#[test]
fn test_coins_cannot_use_up_the_supply() {
    let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    let chain = LeaderChain { number: 1, first_height: 1, end: Hash32([9; 32]) };
    let mut l = Ledger::genesis(&Genesis {
        time_ms: 1_800_000_000_000,
        epoch_ms: 3_600_000,
        validators: vec![GenesisValidator { keys: k.public().clone(), chain, owner: k.commit() }],
        modules: vec![],
        zone: None,
        outside: 0,
    })
    .unwrap();
    // As if the faucet had already given out half of all there can be.
    l.totals.issued = SUPPLY_CAP_MICRO / 2;
    l.totals.burned = SUPPLY_CAP_MICRO / 2;
    let w = KeyPair::device(&[2; 32], KeyRole::Wallet).unwrap();
    let amount = Amount::from_micro(faucet::PER_DRAW).unwrap();
    let p = Payload::Faucet { to: w.commit(), amount, nonce: 0 };
    let mut t = Tx::new(l.genesis_hash, p, vec![], vec![], Amount::ZERO, 0);
    t.sign(&w).unwrap();
    assert!(l.check_tx(&t).is_err(), "every test coin is taken from the emission");
}
```

## L5. A leader leaves votes out and is paid more

**Path.** 80 % of the emission and 40 % of the fees are split by `signed`, one
count for each parent commit a validator stands in (`open_block`, `pay_epoch`).
The leader of the next block chooses that commit. `check_signers` asks for a
quorum and for nothing about who is missing.

**Input.** A valid block whose parent commit holds a quorum that includes the
leader and leaves honest votes out.

**Effect.** Calculated for one epoch, fixed pool:
- Seven equal validators, one cheats in its own blocks and drops two votes each
  time: it gets 14.9 % instead of 14.3 %.
- One validator with 70 % of the weight is a quorum alone and leads 70 % of the
  blocks. It shows only itself. Of seven validators it gets 1 / (1 + 6 * 0.3) =
  36 % instead of 14 %; the six others lose a quarter of their pay.
- If all leaders do it to one validator for 24 epochs, it loses its seat too.

**Root fix.** A block may also carry late precommits for the last few heights
(for example 16), signatures beside it as for the parent; `signed` counts each
height once. Then one honest leader within 16 blocks restores a vote that was left
out. Pay that rises with the weight a leader shows would be simpler, but
changes the rule "per validator", so it needs the owner's yes. The joined voting
design changes this place; the question goes with it.

```rust
#[test]
fn a_leader_gains_nothing_by_leaving_votes_out() {
    let mut c = Chain::new(4, 40 * HEARTBEAT_MS);
    let (cheat, victim) = (key(1, 0).commit(), key(1, 3).commit());
    while c.ledger.epoch() == 0 {
        let b = c.build(HEARTBEAT_MS, &[]).0.unwrap();
        c.last_receipt = Some(c.try_block(&b).unwrap());
        // Everybody voted. The next leader decides whose votes it shows.
        c.silent = if leader(&c) == cheat { vec![victim] } else { vec![] };
        let commit = c.commit_for(&b);
        c.blocks.push((b, commit));
    }
    let e = c.last_receipt.unwrap().epoch.unwrap();
    let got = |i: u8| -> u64 {
        let mine = e.payouts.iter().filter(|p| p.note.owner == key(2, i).commit());
        mine.map(|p| p.note.value.micro()).sum()
    };
    let (a, b) = (got(0), got(3));
    assert!(a <= b + 1, "the cheat was paid {a}, the honest one {b}");
}
```
The test shows the fault. With the fix it must also let an honest leader bring
the late votes, through whatever field the fix adds.

## L6. Anybody can add signatures to anybody's transaction

**Path.** Signers are outside `Tx::hash`. `check_signatures` verifies every
listed signer and that the needed ones are there; neither it nor `check_spends`
refuses one that nothing needs. The pool knows a transaction by its id and keeps
the first copy.

**Input.** Take a payment from the network, call `sign` with 15 throw-away
keys, pass it on. Same id, valid, 110 KB longer.

**Effect.** At every node the fat copy reaches first: its rate falls from about 130 to 8,
so it waits behind all others and is thrown out first when the pool is full; the
true copy counts as known; the sender cannot replace it (`Refusal::Conflict`). In
a block it wastes 110 KB at the victim's fee. Money cannot be taken: no rule in the
five crates gives anything to an unnamed signer (programs count only `lend`,
which is inside the id).

**Root fix.** `check_spends` knows who is needed. After it, and after the
module has run, every signer must have been asked for: by a note, by
`required_signers`, by `signed_by`. Simpler and the same for everybody: the
transaction states the sorted list of its signers' commitments inside the signed
part, and `check_signatures` asks for exactly these. 32 bytes a signer. A program
or module then also knows the final list before any signature is made.

```rust
#[test]
fn a_stranger_cannot_add_its_signature() {
    let mut c = Chain::new(1, EPOCH);
    let (a, b) = (key(3, 0), key(3, 1));
    c.fund(&a, 1);
    let tx = c.pay(&a, &b, 5);
    let mut fat = tx.clone();
    for i in 0..15u8 {
        fat.sign(&KeyPair::device(&[i + 1; 32], KeyRole::Wallet).unwrap()).unwrap();
    }
    assert_eq!(fat.hash(), tx.hash());
    assert!(fat.to_bytes().len() > 10 * tx.to_bytes().len());
    assert!(c.ledger.check_tx(&fat).is_err(), "same id, {} bytes", fat.to_bytes().len());
}
```
(With the signer list in the id, `fat.hash()` differs, so change the first
assertion with the fix.)

## L7. False chain elements cost everybody 65,536 hashes

**Path.** `ChainCatchUp` with a random `value`: all prechecks pass, the
signature is good, then `LeaderChain::verify` hashes up to 65,536 times and
fails with `Error::LeaderChain`. In `Shared::take` that is `Taken::Refused`, and
`node.rs` reports a peer only for `Broken` or for a refused proof. The id is not
remembered, and each random value is a new id anyway.

**Input.** One bonded validator that has not led for 16,384 heights or more,
sending such messages straight to each node. For 65,536 hashes 65,536 heights
must have passed.

**Effect.** docs/KEYS.md measured 277 ms for one full check under load; perhaps
30 ms on a quiet machine. A few dozen 5 KB messages a second take a whole core at
every node, without a fee or a penalty. Blocks are safe: at most four a block.

**Root fix.** A false element can only be made by its sender, and being behind
does not change the answer (an older known point gives the same result). So it
is a forgery: return `CoreError::BadSignature`, which the node already punishes. The
node should also check at most one catch-up of the same validator at a time.

```rust
// crates/bhram-ledger/src/transactions.rs, in `mod tests`. The existing test
// there that expects "not an element of it" changes with the fix.
#[test]
fn a_false_element_is_a_forgery_not_a_refusal() {
    let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
    let secret = k.leader_chain(1, 1);
    let mut l = Ledger::genesis(&Genesis {
        time_ms: 1_800_000_000_000,
        epoch_ms: 3_600_000,
        validators: vec![GenesisValidator {
            keys: k.public().clone(),
            chain: *secret.public(),
            owner: k.commit(),
        }],
        modules: vec![],
        zone: None,
        outside: 0,
    })
    .unwrap();
    let height = u64::from(CHAIN_MAX_GAP);
    l.height = height + 1;
    // 65,536 hashes at every node, as often as the sender likes.
    let value = Hash32([5; 32]);
    let p = Payload::ChainCatchUp { validator: k.commit(), height, value };
    let mut t = Tx::new(l.genesis_hash, p, vec![], vec![], Amount::ZERO, 0);
    t.sign(&k).unwrap();
    // The node punishes the sender for `Error::Core` and nothing else.
    assert!(matches!(l.check_tx(&t), Err(Error::Core(_))), "{:?}", l.check_tx(&t));
}
```

## L8. A drawn seat outlives the bond that won it

**Path.** Above 100 validators `seats` returns `self.drawn` unchanged for the
rest of the day for everybody still in `due`. Whoever takes out all but the
minimum bond stays in `due` and keeps every seat it won. The money may leave 7 days
and 3 epochs after it was asked for (`unbonding_ms`), not after the last vote it
stands for. That last vote can be almost a day later, and evidence for it counts
7 days from then.

**Input.** Win k seats with a large bond, `Unbond` all but the minimum right
after the draw, vote twice near the end of the day. Keep the second vote back
until the release is paid.

**Effect.** With one-hour epochs there are up to about 20 hours in which the
proof is still accepted but finds only the minimum bond. The sentence in
docs/LEDGER.md that no such moment exists is wrong above 100 validators. Below
that it holds: a weight ends at the next epoch boundary, and four epochs are waited.

**Root fix.** The wait counts from the last height the money stood behind a
vote: `ready` = that height's epoch and time plus the wait. Simplest: with seats
drawn, add `DRAW_MS` to `unbonding_ms`. The joined voting design drops the draw;
then this goes with it.

```rust
#[test]
fn a_seat_does_not_outlive_the_bond_that_won_it() {
    const HOUR: u64 = 3600 * 1000;
    const N: u8 = 105;
    // As in tests/lottery.rs.
    let mut c = Chain::new(1, HOUR);
    let rich = key(6, 0);
    c.fund(&rich, 1);
    let owners: Vec<_> = (0..N).map(|i| key(4, i)).collect();
    for group in owners.chunks(50) {
        let pays: Vec<_> = group.iter().map(|k| (k.commit(), 3 * MIN_FEE_MICRO)).collect();
        let tx = c.act(&rich, Payload::Transfer, &pays, &[]);
        c.block(MIN_BLOCK_MS, &[tx]);
    }
    for (i, w) in owners.iter().enumerate() {
        let ten: Vec<Tx> = (0..10).map(|k| c.faucet_n(w, bhram(100), k)).collect();
        c.block(MIN_BLOCK_MS, &ten);
        let v = key(5, i as u8);
        let tx = c.bond(w, &v, bhram(1000));
        c.block(MIN_BLOCK_MS, &[tx]);
        c.signers.push(v);
    }
    c.until_chains_begin();
    let set = |c: &Chain| c.ledger.validators_at(c.ledger.height() + 1).unwrap();
    while set(&c).total() != seats::SEATS {
        c.block(HOUR, &[]);
    }
    // One who sits takes out all but the minimum, right after the draw.
    let i = (0..N).find(|i| set(&c).get(&key(5, *i).commit()).is_some()).unwrap();
    let (w, v) = (&owners[i as usize], key(5, i));
    let p = Payload::Unbond { validator: v.commit(), amount: bhram(900) };
    let tx = c.act(w, p, &[], &[]);
    let id = Hash32(tx.hash().0);
    c.block(MIN_BLOCK_MS, &[tx]);
    let day = c.ledger.time_ms() / DRAW_MS;
    while (c.ledger.time_ms() + 2 * HOUR) / DRAW_MS == day {
        c.block(HOUR, &[]);
    }
    assert!(c.seated(&v), "still the whole seat");
    let height = c.ledger.height();
    let paid = bhram(900).micro() - MIN_FEE_MICRO;
    let out = vec![(w.commit(), paid)];
    let leave = c.signed(Payload::Withdraw { id }, vec![], out, MIN_FEE_MICRO, &[w.as_ref()]);
    while c.ledger.check_tx(&leave).is_err() {
        c.block(HOUR, &[]);
    }
    c.block(MIN_BLOCK_MS, &[leave]);
    let burned = c.ledger.supply().burned;
    // The proof still counts, and finds a tenth of what won the seat.
    let proof = c.double(&v, height);
    c.block(MIN_BLOCK_MS, &[proof]);
    assert_eq!(c.ledger.supply().burned - burned, bhram(1000).micro());
}
```
With the fix, `leave` succeeds only after the proof has expired. The end of the
test then becomes: while the proof is accepted, `leave` is refused.

## L9. A restarted network repeats its leaders' values

**Path.** `ChainSecret::new` derives a chain from the seed, its number and its
first height; `chain_key` adds the validator. The network is only in through
`NETWORK_ID`, a constant. `bhram-node keys card` always uses `leader_chain(0, 1)`.
The ledger keeps main and zone chains apart by number (`ZONE_CHAIN_NUMBERS`) for
exactly this reason, but not two main networks.

**Input.** The test network is started again with a new genesis file and the
same validator keys, `NETWORK_ID` unchanged.

**Effect.** Every value a founder will show at heights the old chain reached is
already public. `mix` then follows from public data for as long as only founders
lead: leaders of all coming epochs can be calculated, and who joins can choose its
bond, key and moment to suit a draw. No signature can be forged with it.

**Root fix.** The network's start goes into the chain. The card takes the
start time of the network and uses it as the chain number (minutes since 1970 stay
below the zone numbers for 4,000 years); `Genesis::validate` asks for exactly
that number. No format changes. A changed `NETWORK_ID` for every restart also helps,
but rests on somebody remembering it.

```rust
#[test]
fn a_restarted_network_does_not_repeat_its_randomness() {
    let mut old = Chain::new(1, EPOCH);
    let mut new = Chain::new(1, EPOCH);
    new.genesis.time_ms += DAY_MS;
    new.ledger = Ledger::genesis(&new.genesis).unwrap();
    assert_ne!(old.net(), new.net());
    old.beat();
    new.beat();
    let shown = |c: &Chain| c.blocks[0].0.header.reveal;
    assert_ne!(shown(&old), shown(&new), "every later value is public already");
}
```
(With the fix the helper `Chain::new` must take the number from the start time.)

## L10. A crowded corner cannot be proved to a wallet

**Path.** `RecoveryProof` lists every record in the corner of an address (its
first 12 bits). Decoding allows 4,096 (`MAX_CORNER`). `Recovery::normal` can be any
32 bytes, so an attacker gets an owner in the wanted corner with about 4,096 hashes
and one backup key. It sends that owner a note for the fee first.

**Input.** 4,097 such recoveries: 0.001 BHRAM each, one backup signature each (a
second or more), 150 MB of transactions.

**Effect.** For every wallet in that corner the node's answer no longer decodes.
A light wallet cannot be told whether a recovery against it waits. It must then
trust the node, which is what the proof exists to avoid. No money moves; the
seven-day warning can be hidden from a victim whose backup key was already stolen.

**Root fix.** The sparse tree of L1 proves absence with one path, whatever else
is in the corner.

```rust
// crates/bhram-ledger/src/recovery.rs, new `mod tests`
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Genesis, GenesisValidator};
    use bhram_core::{KeyPair, KeyRole, LeaderChain};

    #[test]
    fn a_crowded_corner_can_still_be_proved() {
        let k = KeyPair::from_seed(&[1; 32], KeyRole::Validator).unwrap();
        let chain = LeaderChain { number: 1, first_height: 1, end: Hash32([9; 32]) };
        let mut l = Ledger::genesis(&Genesis {
            time_ms: 1_800_000_000_000,
            epoch_ms: 3_600_000,
            validators: vec![GenesisValidator { keys: k.public().clone(), chain, owner: k.commit() }],
            modules: vec![],
            zone: None,
            outside: 0,
        })
        .unwrap();
        for i in 0..4_097u32 {
            let mut who = [7u8; 32];
            who[28..].copy_from_slice(&i.to_le_bytes());
            l.recover(OwnerCommit(who), k.commit()).unwrap();
        }
        l.root = l.compute_root();
        let victim = OwnerCommit([7; 32]);
        let bytes = l.prove_recovery(&victim).unwrap().to_bytes();
        let proof = RecoveryProof::from_bytes(&bytes).expect("a wallet can read it");
        assert_eq!(proof.verify(&l.root), Ok(None));
    }
}
```

## L11. A hashlock that only its maker can profit from

**Path.** `Lock::check` accepts any hash. A claim must show 1 to 64 bytes
(`check_shape`). The lock says nothing about the length of the secret.

**Input.** A swap with another chain that allows longer secrets. The attacker
picks a secret of 65 bytes, locks BHRAM for the victim under its hash, the victim
locks coins on the other chain under the same hash.

**Effect.** The attacker claims over there and shows the secret. The victim can
never claim here, and the attacker takes its BHRAM back after the refund time.
Known from other chains. The victim could ask for the same limit over there, if it knew.

**Root fix.** Secrets are exactly 32 bytes, as elsewhere, and the lock carries the
length as a field, so the wallet can show and check it on both sides. No code can stop
a victim that does not check the other chain: the wallet must.

```rust
// crates/bhram-core/tests/attack_core.rs
use bhram_core::hash::sha3_256;
use bhram_core::*;

#[test]
fn a_secret_too_long_to_claim_is_seen_in_the_lock() {
    let w = KeyPair::device(&[1; 32], KeyRole::Wallet).unwrap();
    // The other chain of the swap accepts 65 bytes, this one does not.
    let preimage = vec![7u8; 65];
    let refund_to = OwnerCommit([2; 32]);
    let lock = Lock::Hashlock { hash: sha3_256(&preimage), refund_to, refund_at_ms: 9 };
    let good = lock.check(&w.commit()).is_ok();
    let inputs = vec![TxIn { note: NoteId([3; 32]), unlock: Unlock::Claim { preimage } }];
    let one = Amount::from_micro(1).unwrap();
    let outputs = vec![TxOut { value: one, owner: w.commit(), lock: None }];
    let fee = Amount::from_micro(params::MIN_FEE_MICRO).unwrap();
    let mut tx = Tx::new(GenesisHash::ZERO, Payload::Transfer, inputs, outputs, fee, 0);
    tx.sign(&w).unwrap();
    assert!(!good || tx.check(&GenesisHash::ZERO).is_ok(), "locked for good, claimable never");
}
```
(With a length field the lock is built with it, and `tx.check` or the gate
refuses a secret of another length.)

## L12. Genesis accepts more starters than the document says

`Genesis::validate` allows 1 to 100 validators; docs/LEDGER.md and `params.rs` say
one to seven vote without a bond. A main network file with 50 is accepted, and all
50 keep the privilege. A key of the wallet kind is accepted as well, and such a
validator can never vote. Who writes the file is trusted, so this is a guard
against a mistake. Fix: at most 7 unless it is a zone (7 to 15), and
`v.keys.role() == Validator`.

```rust
#[test]
fn a_genesis_file_names_at_most_seven_starters() {
    let mut g = Chain::new(1, EPOCH).genesis;
    let first = g.validators[0].clone();
    g.validators = (0..8u8)
        .map(|i| GenesisValidator { keys: key(1, i).public().clone(), ..first.clone() })
        .collect();
    assert!(g.validate().is_err());
    g.validators.truncate(1);
    g.validators[0].keys = key(3, 0).public().clone();
    assert!(g.validate().is_err(), "a wallet key cannot vote");
}
```

---

## Tried, and failed

**Coins from nothing**
- Every kind through the one balance rule in `apply_tx`: `freed` only from
  `withdraw` and a module's release, `kept` only a module's deposit. The faucet
  leaves early but has no inputs, outputs or fee, and counts itself as issued.
- Rounding of fees, the n/7 part and `split`: shares add up exactly, the rest
  is burned or never issued. The carry cannot be claimed twice.
- Pay turned into a starter's bond: the same amount leaves the notes and enters `bonded`.
- Overflow: `Amount` is capped on every way in; totals use checked sums; `u128` where
  products meet. A module's supply cap 2^62 leaves room for a mint on top.
- A canary reward and an epoch note with an id that exists: the ids have different tags.
- Nested module payments (`send_to`): a module at work is out of the map and
  cannot be paid; a refusal restores the copy, and `take` gives back to its own bucket.
- Programs: the same asset under two names, BHRAM as an open asset and burned, mint and
  burn in one call, closing with coins inside, a coin moved in a loop or on one side of an `if`,
  a coin into itself, two contracts in one run, deposits paid back to somebody else.
  Three separate counts would have to fail together.
- A program record that is stored but no longer decodes (it would stop every epoch): limits
  of write and read compared for each record type; none found.

**Somebody else's money**
- A note spent without its owner: unnamed signers open nothing; module, bond, stake and
  withdraw paths all ask `heir`.
- Recovery: circles, chains over 32, a second recovery of one wallet, the old keys after it,
  a target that never signed, moving money with the backup key before the wait, the backup key of
  a recovered wallet under the lock. A cancelled recovery leaves its depth behind; only the
  new owner's own signature can raise it, so nobody can use that against another.
- Budgets: two in one transaction, remainder to another lock, payees with a lock, a
  period in the past, fee as payout.
- One recovered member counting twice in a shared note: true, but only if both members
  themselves named that person.
- One signature for another purpose, chain or key pair: purpose, network, both keys and the genesis
  hash are signed. Leader chain steps cannot equal a tagged hash (7th byte).
- Encoding: list lengths, options, booleans, unknown numbers, trailing bytes: one form each.
  A Merkle node as a leaf, another leaf count, the `sections` number in a wallet proof: the
  tags and the count are in the root.
- A program call signed for one code and run by another, after an upgrade: the package is in the call.

**Twice**
- One note twice in a transaction, in a block, through a module and the ledger; one release or
  faucet claim twice; a withdrawal without inputs repeated.

**Bonds and proofs**
- Leaving before the proof arrives (up to 100 validators), a new key to escape an old vote, more
  key changes than are remembered, votes from another network or zone, votes for a height not
  reached, the same block with another `pol_round`, slashing somebody innocent: none worked.
- Punished and paid in the same epoch: the banned get nothing.
- The emergency lock: rounding of two thirds, votes from two epochs added up, votes of the
  banned, a vote put off, one canary claimed twice or by who copied it.

**Order and time**
- Two epochs paid for one, or epochs counted for time without blocks: one pool for each boundary
  that has a block.
- A leader choosing its draw by its own time stamp: the parent's time decides.
- Buying all block space for an epoch to be the only one who answers the duty question: at most
  about 311 BHRAM an hour to win; outbidding the fee rate of the answers costs about 1,000.

**For later, no finding**
- Keys of program map entries and asset notes keep 160 bits of the hash. Two of one's own keys
  that collide cost about 2^80 work, below the strength claimed elsewhere, and gave no gain that I
  found. Comparing the stored `instance`, `map` and `key` on every read would close it.
- BHRAM paid to the address of a shared note without its lock is lost: nothing in an address
  says that it needs one. A wallet should warn.
- `ParentCommit` order is checked when a block is decoded, not in `Block::check_shape`. All ways
  into the ledger decode first today.

## What would help most

L1 and L3 fall with one price for bytes and one better tree; L2 is one line and a decision;
L4 is a few lines. L5, L6 and L8 should be put to the joined voting design before it is
built, since it touches the same places.
