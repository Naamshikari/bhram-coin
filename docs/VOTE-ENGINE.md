# The vote engine (crate bhram-vote)

Stage 1 of docs/CHRONOFOLD-VOTE.md as code. It decides which online payment is final, and nothing else. The code uses the rule names of that document. It is **not wired into the node yet**, and nobody outside has reviewed it.

Pure: no clock, disk, network, randomness, threads or floats, no dependency but bhram-core. Times come in as unix milliseconds. Clippy denies `unwrap`, `expect`, `panic`, indexing and unchecked arithmetic in the crate (tests excepted).

## Parts

| Type | Who has it | What it does |
|---|---|---|
| `records::Records` | every node, equal everywhere | records, marks, member lists, rules, the week. Changed by blocks only |
| `member::Member` | one per vote key | his book: echoes, streams, reports |
| `counter::Counter` | whoever counts: members, wallets, block makers | adds up votes, makes counts and evidence |
| `streams::Streams` | inside the two above | packets of one epoch |
| `count::payee_accepts` | payee | P1 to P3 |
| `wallet::Purse` | wallet | W1 and P4 |

## What the node does

**Before anything reaches the vote.** The node checks a payment by the rules in force: signature or proof, inputs exist, inputs = outputs + fee, fee for state. Then `Slip::checked(id, Payment { rules, last, spends, parents }, owners, by_backup)`. `id` is the id the owner signed. `parents` are the payments whose outputs are spent and that `Records::is_spent_by` does not know. A voted payment cannot be refused later, so everything that could refuse it belongs here.

**Member.** Every call changes only memory. After one or more calls:

```rust
let step = member.take();
log.append(step.write())?;   // LogEntry: Encode + Decode
log.sync()?;                 // an error here: stop this member at once
for ballot in step.written() {
    let vote = ballot.sign(&genesis, &vote_key)?;      // TrueVote
    send(vote.msg_since(&last_sent), ballot.packets);  // or vote.msg(), the whole vote
}
```

This is the only way out for a vote, so "write this before you send that" cannot be forgotten.

- `slip(records, slip, parents_final, pack)`: a payment came. `parents_final` is true when he holds a valid count of every open parent (`Counter::is_final`). `pack` is true when it came from a wallet. A refused slip that may become good is kept and tried again by itself.
- `packets(records, vote, packets)`: new packets of the member who signed `vote`; his vote names the root of his stream and so stands in for a packet signature. Returns ids whose slips are missing. `StreamError::Missing` says from which packet on to ask; others answer from `streams(epoch).packets(..)`.
- `vote(records, now)`: makes a ballot. How often is up to the node; there is no pause inside.
- `turn(records, now, counter.front(records))`: with every new record and about once a second. Makes the report and goes to the next epoch. Send `report(records)` again now and then until its record is there: a lost report can hold up the record. After a crash `restore` hands it out again by itself.
- What moves him on: his own ten minutes, `front`, or a record of his epoch or later. Nothing else. `front` needs votes with more than a third of the bonds, so crooks alone cannot push him.
- A ballot never takes back an earlier one. How far each vote went is in the log, `restore` goes back to it, and a log with a hole makes him give up the key instead of voting.
- `retry(records)` after `Records::book`, and when a parent becomes final send its child to `slip` again.
- `hears_himself(vote)`: give him his own votes that come back from others. If they say more than his book, the disk was an old copy and he gives up the key.
- Start: `Member::new` for a key that never signed, else `Member::restore(key, log, disk, records)`. `Disk::Newest` only if the node knows that it is so (it stopped here, or a chip counter agrees); otherwise `Disk::Restored`, which gives up the key (M4). A new key goes in with `NewKey::sign` / `NewKey::verify` -> `Change::Key`.
- Log entries of epochs before `step.forget_before()` may be deleted.
- A vote key must exist in one place. It is never in a backup.

**Votes on the wire.** A vote does not list what it leaves out: each stream has one bit per place, 1 = not echoed (docs/TRAFFIC.md). `VoteMsg` carries the bits as runs, whole or as changes since an earlier vote of the same member. `msg.verify(genesis, keys, before)` needs that earlier vote; if it is not there, ask for the whole one. Bits only go from 1 to 0.

**Counter.** It works from votes that jump far ahead. `add(records, vote, packets)` returns the payments that just got a quorum. `is_final`, `count`, `weights`, openings through `streams(epoch)`. `AddError::Stream(Missing)`: ask the packer or the voter for the packets and add the vote again with them (a crooked packer may have sent two different streams; both stay readable). `AddError::Backwards` means that the vote takes back an earlier echo: try `evidence`, which finds G1 to G3 of S6. `Evidence::verify` is for the block that takes the bond. After each record `forget(records)`. A member needs no counter to vote; it is needed for `front` and for parents.

**Payee.** `Count::from_bytes` (cap the message size in the network layer) -> `count.open(slip_lookup, records, keys)` (weight and paths first, then signatures) -> `payee_accepts(records, &opened, now)` -> `purse.paid(slip, epoch, bytes)`, write. One count can carry many payments and has each vote once: `counter.count(records, &slips, epoch)`. After accepting, send only the payment's id to several members. With every record: `purse.settle(records)`, then put what `purse.to_show(records)` names into a block: normally nothing, because the reports are the count. **Whoever is told by a record that his payment is in a quarrel and does not show his count within four days can lose it.**

Somebody without the records gets `records.prove(record, note)`: with the record's id it shows what one of the last three records says about a note, also that it says nothing.

**Block maker, once per epoch.** Reports from `counter.reports(epoch)`, each through `streams.resolve(vote)`. Counts of the open parents named in the ballots go along. Then `records.plan(reports, counts, judged, orders)`:
- it changes nothing and gives a `Closing`; every voter runs the same `plan` and compares `closing.id()`;
- an error names what to change: leave out a report (`Report`, `Rivals`), get data (`Missing`), add the count of a parent (`ParentOpen`), drop a count (`Count`);
- when the block is final: `records.apply(closing)` -> `Record` (`marks`, `spent`, `freed`, `broken`). `Closing` has an encoding, for nodes that follow without the reports;
- `judged(id)` is the rules' answer. It has to be a function of the chain: an input exists when a record up to this one made it, spent or not;
- while the crooked are below a third, a quorum of honest reports with the counts of their open parents always gives a record: every other error names one report or one count to leave out. `ListError` comes from `orders`, which the ledger has to check before. `apply` fails only with `Stale`: the plan was made on other records, so plan again;
- counts can go into any block: `records.book(&opened)`.
- `orders`: member changes and rules (from epoch `number + 2`), and `Bars` (owners in recovery, emergency lock; they only forbid).
- `broken` is not empty only if more than a third of the bonds is crooked.

**Bonds.** A member who leaves by record `r` still weighs in `r+1` and echoes in `r+2` (M6). His money stays punishable until record `r+2` and seven days more; the ledger keeps that, not this crate. The weights of the start are also the ledger's.

## Bounds against floods

| What | Bound |
|---|---|
| Notes and parents per payment | 64 each |
| Payments per packet / per stream (one packer, one epoch) | 256 / 1,048,576. A counter also keeps one second stream per voter and packer. **A crook with a seat can fill these with ids that mean nothing, about 100 MB each; the network layer has to slow him down** |
| Exceptions | one bit per place in a stream, never full. A stream nobody can echo is one run |
| Slips that wait at a member | 65,536, at most 4 for one note, so filling it takes many real notes. A slip that can be echoed never needs this room |
| Log of one epoch | echoes: payments that passed the rules, so their fees; packets: at most 1,048,576 ids (about 33 MB) per packer, so the network layer has to slow down a packer whose ids have no slips |
| Epochs a counter keeps | newest record to newest + 2, only votes of seats |
| Rivals held per note | one per reporter in each of two records; later ones are not held |
| Life of a payment | 7 days (default 24 hours) |

The number of payments that pass the rules is bounded by their fees, not here.

## Tests

`cargo test -p bhram-vote`: `rules` (one or more per rule), `planted` (the checker's planted faults as stories on this code), `random` (whole networks of real members, counters and records in random order with crooks, crashes, lost disks and member changes; a judge looks after every step, and the same judge has to find the fault when an assumption is broken), `signed` (real keys), byte fuzzing of every decoder, `vectors` (runs of the model proved in Lean, replayed on this code; file crates/bhram-vote/vectors/lean.txt).

## Cost

`Records` is cheap to copy: copies share all marks that did not change. A record changes one path per mark. `root()` reads no marks. The id of a record is a hash over the root of all marks and the rest.

## What is not here

- **Clocks:** the week is safe for clocks less than 12 hours wrong (A4). Nothing here checks a clock.
- **Counting by sample** for more than about 1,000 members (section 4). Counts carry the votes one by one.
- Fetching data, choosing packers, sending to counters: the node.
- Eras (old marks leave memory after two eras): the marks of spent notes stay for ever for now.
- The feature `sim` gives votes without signatures, for the simulator. A node must never turn it on.
