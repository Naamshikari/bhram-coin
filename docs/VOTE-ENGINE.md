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
| `keeper::Keeper` | every member | P4: stores counts of payees who are offline |
| `eras` | inside `Records` | marks by week, E1 to E4 |

## What the node does

**Before anything reaches the vote.** The node checks a payment by the rules in force: signature or proof, inputs exist, inputs = outputs + fee, fee for state. Then `Slip::checked(id, Payment { rules, last, spends, until, proof_later, parents }, owners, by_backup)`. `until` has one claim for each note (E3 below), and the id covers it; the node checks each with `records.claim_holds(spend, until, born, proof)`. 0 claims nothing and is enough in eras 0 and 1. `proof_later` is set by the rules for the whole kind of payment (S7). `id` is the id the owner signed. `parents` are the payments whose outputs are spent and that `Records::is_spent_by` does not know. A voted payment cannot be refused later, so everything that could refuse it belongs here.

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
- Who starts new and has a seat in the running epoch opens that one first, however far the others are. Else late starters could keep its record from ever being made.
- What moves him on: his own ten minutes, `front`, or a record of his epoch or later. Nothing else. `front` needs votes with more than a third of the bonds, so crooks alone cannot push him.
- A ballot never takes back an earlier one. How far each vote went is in the log, `restore` goes back to it, and a log with a hole makes him give up the key instead of voting.
- `retry(records)` after `Records::book`, and when a parent becomes final send its child to `slip` again.
- `hears_himself(vote)`: give him his own votes that come back from others. If they say more than his book, the disk was an old copy and he gives up the key.
- Start: `Member::new` for a key that never signed, else `Member::restore(key, log, disk, records)`. `Disk::Newest` only if the node knows that it is so (it stopped here, or a chip counter agrees); otherwise `Disk::Restored`, which gives up the key (M4). A new key goes in with `NewKey::sign` / `NewKey::verify` -> `Change::Key`.
- Log entries of epochs before `step.forget_before()` may be deleted.
- A vote key must exist in one place. It is never in a backup.

**Votes on the wire.** A vote does not list what it leaves out: each stream has one bit per place, 1 = not echoed (docs/TRAFFIC.md). `VoteMsg` carries the bits as pieces (runs, or a raw chunk of 256 bytes where many runs would be longer), whole or as changes since an earlier vote of the same member. `msg.verify(genesis, keys, before)` needs that earlier vote; if it is not there, ask for the whole one. Bits only go from 1 to 0. The longest whole vote a member can be forced into is `VoteMsg::MAX_BYTES`, about 200 MB with 200 streams that are all full of gaps; the network layer has to pass a whole vote of an honest member in parts, not refuse it.

**Counter.** It works from votes that jump far ahead. `add(records, vote, packets, has_slip)` returns the payments that just got a quorum. `has_slip(id)`: does the node have a valid slip of it? Tell slips that come later with `delivered(id)` (S7.5). `StreamError::NoRoom` is no fault of the vote: get the slips, then add it again. `is_final`, `count`, `weights`, openings through `streams(epoch)`. `AddError::Stream(Missing)`: ask the packer or the voter for the packets and add the vote again with them (a crooked packer may have sent two different streams; both stay readable). `AddError::Backwards` means that the vote takes back an earlier echo: try `evidence`, which finds G1 to G3 of S6. `Evidence::verify` is for the block that takes the bond. After each record `forget(records)`. A member needs no counter to vote; it is needed for `front` and for parents.

**Payee.** `Count::from_bytes` (cap the message size in the network layer) -> `count.open(slip_lookup, records, keys)` (weight and paths first, then signatures) -> `payee_accepts(records, &opened, now)` -> `purse.paid(slip, epoch, bytes)`, write. One count can carry many payments and has each vote once: `counter.count(records, &slips, epoch)`. After accepting, hand the count to at least three members who keep it, see below. With every record: `purse.settle(records)`, then put what `purse.to_show(records)` names into a block: normally nothing, because the reports are the count. **Whoever is told by a record that his payment is in a quarrel and does not show his count within four days can lose it.**

**Keepers (P4).** A payee may be offline for the week only when others hold his count. `purse.to_keep()` names each count that fewer than three members have stored, and who has. Send the payment's id first; a member who lacks votes asks for the count. The payee picks the members himself and never takes a hint from the payer.
- Member: `keeper.keep(records, sender, &count, &opened)` -> write `KeepStep` -> answer "kept" for `written()`. Payee: `purse.kept(id, member)`. `NothingNew` for a payment that is here already is also "kept"; `Full`: ask another member.
- A keeper sends a count to nobody. With every record: `keeper.settle(records)`, then put `keeper.to_show(records)` into a block. That is the same rule as for the payee: a quarrel, or three records without *spent*.
- He forgets a count when the payment is booked, or its note is spent or free again, or its last epoch is over and no record names it.
- Limits: 8 MB for each sender, 512 MB in all, and only valid counts, so filling it takes final payments with their fees, and the room is free again with the next record.
- **What it does not give:** one honest keeper is enough, but three can all be crooked. If a third of the members are crooks and he picks at random, that is one time in 27. For large sums or a long absence the wallet should ask more than three. Keepers can only help; none of them can take the money.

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
| Payments per packet / per stream (one packer, one epoch) | 256 / 1,048,576, of which 4,096 without a slip. A counter also keeps one second stream per voter and packer, with room for 256 |
| Exceptions | one bit per place in a stream, never full. A stream nobody can echo is one run |
| Slips that wait at a member | 65,536, at most 4 for one note, so filling it takes many real notes. A slip that can be echoed never needs this room |
| Log of one epoch | echoes: payments that passed the rules, so their fees; packets: ids of these payments, and at most 4,096 ids per packer without a slip (S7.5) |
| Packets in one stream | 30,000 (one every 20 ms for ten minutes) |
| Counts at a keeper | 8 MB per sender, 512 MB in all |
| Epochs a counter keeps | newest record to newest + 2, only votes of seats |
| Rivals held per note | one per reporter in each of two records; later ones are not held |
| Life of a payment | 7 days (default 24 hours) |

The number of payments that pass the rules is bounded by their fees, not here.

## Tests

`cargo test -p bhram-vote`: `rules` (one or more per rule), `planted` (the checker's planted faults as stories on this code), `random` (whole networks of real members, counters and records in random order with crooks, crashes, lost disks and member changes, also over many eras of five records; a judge looks after every step, and the same judge has to find the fault when an assumption is broken), `signed` (real keys), `eras`, `proofs` (S7), byte fuzzing of every decoder, `vectors` (runs of the model proved in Lean, replayed on this code; file crates/bhram-vote/vectors/lean.txt).

## The week, note by note (in place of section 6's "together")

Section 6 counts one week for all notes that hang together and starts it again when the quarrel changes. A payer with one crooked member can add a fresh note with every epoch, so that week never starts, and the honest payees in it wait for ever (test `a_chain_of_new_notes_moves_no_week`). The rule is now:

- **Q1.** A held note is **stuck** in record `r` when no payment held for it can be echoed on the word of `r`: it is held for two or more, or for one that ran out or whose owner is barred (payments by the backup key are not barred).
- **Q2.** Each note has its own clock. `h` is the first record of the unbroken row of records in which the note is stuck. Its week is counted from the time in record `h+2` and lasts seven days and 900 records. Nothing else moves it: not another note, not another payment, not a change in who holds it.
- **Q3.** When its week is over, this note alone is freed (*nothing, version + 1*). Each payment that was held for it has lost a note and is struck from its other notes (S3); they keep their version. A note that was stuck only because of such a payment is not stuck any more, and its last payment can go on.

**Why no payment is final after its note is freed.** Let `p` spend note `n`, stuck in all records from `h` on, until it is freed. A count of epoch `e` stands on record `e-1` (C1) or `e-2` (C3), and that record has to permit `p` for each of its notes. No record from `h` on permits anything for `n`: with two holders each is a rival of the other, a payment that ran out has no epoch left, a barred one is refused, and a payment that is not held is refused because others are. So `e <= h+1`. That is all the proof of Theorem 3 asks of the quarrel: the count was accepted by about record `h+1`, record `h+2` is not older than that but for a clock error, a week later the freeing comes. It never asks that the *other* notes are quiet. Who was paid sees the quarrel, for `n` is a note of his payment.

**Why striking is safe.** After the freeing `p` needs a version of `n` that is gone, so it can neither be booked nor taken by a payee (P3: its votes are a week old). What was wrong for `p` before is not needed on its other notes.

**Why nobody waits for ever.** From record `h+1` on nothing new can be held for `n`: only strikes change it. Either it stays stuck, and is free a week after `h+2`; or one payment is left, which is permitted there and becomes final or runs out, and then the note is stuck once more and for the last time. So each payment is settled at the latest one week and two records after the later of `h` and its own last epoch, whatever others sign.

This text is argued here and tested, not yet checked in Lean.

## Eras: how marks of spent notes leave memory

Era `j` is the records `j*N .. (j+1)*N - 1`, with `N` = 1,008 (seven days). Each era has its own tree of marks.
- **E1.** A mark that record `r` changes is written into the tree of era(`r`). At the first record of an era every *held* note is copied into the new tree. When an era ends, its tree never changes again and its root is kept for ever (32 bytes a week).
- **E2.** Record `r` looks into the trees of era(`r`) and era(`r`)-1, the newer one first. (Memory has one tree more, for what was begun at the end of an era.) It says nothing about any other note: *not known*, not *new*.
- **E3.** Each spent note in a payment carries a number `until`, covered by the payment's id. It claims: *in the eras before `until` the newest mark of this note is (nothing, this version), or there is none and the version is 0.* For a note made in era `b` the claim `until <= b` with version 0 needs no proof. Any other claim needs a path in the closed tree of each era from `until`-1 down to the one that has the mark, or down to `b` (era 0 if `b` is not to be told). Closed roots never change, so a true claim stays true and a false one never gets a proof.
- **E4.** Record `r` *permits* the spending of a note it does not know only if `until >= era(r) - 1`, so that claim and trees together cover every era; it then counts as (nothing, version). If it knows the note, the claim does not matter. Whether a payment is held or booked is decided by the record that permitted it, never by the newest one: at the turn of an era the newest may ask for a longer claim, and a payment that is final already would be lost (found by the Lean worker, `Eras.next_record_may_refuse`). For that the block looks into all three trees and asks for `until >= era - 2`: every mark of these three eras is known, and the claim covers the older ones.

**Why nothing old becomes valid again.** Let a note be spent, or freed to a higher version, by record `s` in era `k`, and let `P` be another slip or count for it in the old version. *(1)* For records `r >= s` in era `k` or `k+1` the mark is in one of the two trees (E2), and *spent* never changes, a version never falls; so `P` is not permitted. *(2)* For `r` in era `k+2` or later, E4 needs `until > k`. The newest mark in the eras before `until` is then the one of era `k` or a later one, and it is *spent* or has a higher version: the claim of `P` is false, no proof exists (A2), and no honest member lets `P` in. *(3)* A held note is never forgotten (E1), so the week runs across eras. Nothing here uses clocks.

**The cost.** A wallet that is opened once in two weeks gets the paths of its own notes from any member while the tree is still in memory; later only an archive has them. About 0.8 kB per note and era. Losing all archives strands sleeping notes and lets nobody steal. A wallet that pays itself starts again at zero.

## Proofs that come after the vote (S7) and ids without slips

- **S7.1** A payment whose kind has a proof that members do not wait for is *open* from the record that first names it until a block books its proof, or until it is struck or freed. For an open payment one bond answers: of all packers in whose streams the reports of that record show it, the one with the lowest place (then the lowest key).
- **S7.2** An honest packer packs such a payment only with the proof in hand. Then he can always end it by handing the proof in, whoever is named.
- **S7.3** A bond may have `floor(room * bond / all bonds)` open payments. Above it members take no more packets from him.
- **S7.4** A report can say of an open payment that is due (`grace` records old): *asked for, no proof here*. Saying nothing means nothing. If the reports in the record that say so are a quorum of `L_e`, the record names bond and payment as **late**, once. The ledger takes the fixed price. The payment stays open.
- **S7.5** A packer may have at most 4,096 ids at a member for which no valid slip has come. Whoever has more than 256 of them when the epoch ends has room for only 256 in the next one. Each member decides that for himself; it changes only whose packets he takes, never what he echoes. A stream that a voter brings has room for 256.

S7.3 and S7.5 are not needed for safety. **Exact number for the network layer:** what a crooked packer can make a member keep for nothing is 4,096 ids (131,072 bytes) in the first epoch and 256 ids (8,192 bytes) in each later one, until an epoch in which he delivered.

## Cost

`Records` is cheap to copy: copies share all marks that did not change. A record changes one path per mark. `root()` reads no marks. The id of a record is a hash over the root of all marks and the rest.

## What is not here

- **Clocks:** the week is safe for clocks less than 12 hours wrong (A4). Nothing here checks a clock.
- **Lists of more than 100 members.** They need counting by sample (section 4). `MemberList::new` refuses them with `TooMany`.
- Fetching data, choosing packers, sending to counters: the node.
- The feature `sim` gives votes without signatures, for the simulator. A node must never turn it on.
