# Zones, second design: everybody computes, nobody can steal

22 Dec 2026, branch `zonesnew`. Replaces the zones of docs/LEDGER.md (until today) and answers finding C1 of docs/reviews/DESIGN-CHECK-1.md: five of seven witnesses could sign one false history and take the whole reserve. Program: `crates/bhram-zones`. No outsider has reviewed this.
[D] derived here, [A] assumed, not measured, [O] opinion.

## 1. In five sentences
A zone is a separate set of coins, locked in one reserve on the main network. The main network keeps only a 32-byte root of them. A **step** carries payments of the zone and the opened parts of its tree, and **every member of the main network computes it himself before he votes for the block that holds it**. The zone's 7 to 15 witnesses choose which payments go into a step and in which order; they hold nobody's money. If they are late or gone, anybody may make the steps, so everybody can always leave.

## 2. What changed, and why it is smaller
| Before | Now |
|---|---|
| A zone was a whole second chain with its own blocks, votes, epochs and leader chains | No chain. A root, a counter and a queue on the main network |
| Five of seven signatures made a header true | Only the computation counts. No certificate exists |
| A payout waited 2 epochs, so that somebody could object | Paid in the same block as the step |
| Reserve at most a third of the witnesses' bonds | No limit. The bonds protect nothing that needs a limit |
| Proof of contradiction, closing by header, waiting 24 epochs, cancelled claims, claims of single notes | All gone: there is nothing to contradict |
| Three witnesses of seven could stop the zone, and coins waited for a watcher | One honest witness is enough; with none, the users go on by themselves |

**Difference to CHRONOFOLD-VOTE.md section 7 (Z1 to Z4).** There, members sign roots outside blocks and a block books one of them. Here the step stands in the block and the vote for the block *is* the signature. Z1 (a member computes first, signs then) holds for every honest vote. Z2 falls away: blocks give the order, so there are no two successors to sign. Z3 and Z4 hold as written. The deposits of Z4 are main notes spent in a block; the block accepts them only under the vote's own rule (a valid count), which is the ledger's part, not the zones'. It needs no new vote, no second certificate of up to 100 signatures, and it works with the voting engine of today and with the new one. The model checker's three zone cases stay the right tests for it.

## 3. What the main network keeps
| Record | Content | Bytes [D] |
|---|---|---|
| Zone | number, witnesses (names), root, block of its opening, steps, reserve, items come, items taken | 333 with 7 witnesses, 589 with 15 |
| Item at the door | coins for somebody, or the digest of a brought payment; block it came in; epoch it is due | 50 to 58 |
| Room | bytes zones may still use, and when that was | 17 |

An item is deleted when it is taken. A zone is deleted when its last coin has left.
**The reserve counts every coin of the zone, those at the door included.** The whole module's bucket is the sum of all reserves; the ledger checks that at every epoch.

## 4. The rules

### On the main network
- **OPEN** (48). 7 to 15 different bonded members sign with their voting keys. A first amount goes in, at least 0.1 BHRAM. The zone's name is the hash of this transaction. One member may serve in several zones.
- **ENTER** (49). Lock coins for an owner in a zone; at least 0.1 BHRAM. They go to the end of the zone's queue.
- **ASK** (50), with 0.001 BHRAM for the step. Bring a finished, signed payment of the zone to its queue, past the witnesses. Its form and signatures are checked at once. At most 120 KB and 64 notes in and out, so that it always fits into one step. Anybody may bring anybody's payment.
- **STEP** (51). Names zone, step number, author, all fees, the new root and the hash of the data. The data is the proof part of the transaction, at most 208 KB: the opened tree, **the items it takes with what became of each** (coins entered, payment done, payment refused), and new payments. A member accepts it only if all of this holds:
  1. The number is the zone's next one. The author has signed, and nobody else.
  2. **The author may.** A witness has the turn for 4 blocks (block height / 4, counted over those who still have a full bond). If the first item is overdue, or no witness is left, anybody may.
  3. **The queue moves.** The items are exactly the next ones at the door, only such that came in an earlier block, at most 64. While the first item is overdue, every step must take at least one.
  4. The opened tree hashes to the zone's root.
  5. The items, then the payments, computed one after the other, come out as stated. A good payment stated as refused makes the step wrong, and so does hiding the part of the tree that would decide it.
  6. The result has exactly the stated root and fees.
  7. Every signature in it, and in every payment, is one that somebody needs; a stray one refuses it.
  8. **A step pays for itself.** Every item brings 0.001 BHRAM and every payment at least that; the main network gets 0.001 for each, the author the rest. So whoever steps needs no coins of his own.
  9. **The common limit.** All zones together may use 250 KB a second, a tenth of 20 Mbit/s, saved up to 1 MB. The last 232 KB (one largest step) are only for zones that are late: busy zones cannot hold up anybody's way out.
- **Due** means: two epochs after it came, so at least one whole epoch.

### Inside a zone
- A payment is an ordinary BHRAM transaction, made out to the zone's own network number, so it is worth nothing anywhere else. Same keys, same locks (time, hash, several keys, allowance), same recovery: a wallet recovered on the main network is recovered in its zones.
- Two kinds exist: **transfer**, and **LEAVE** (39), which names receiver, amount and either another zone or none. Everything else is refused. Into another zone at least 0.1 BHRAM.
- The clock is the main block's height and time.
- Coins that leave become a note on the main network, or an item at the other zone's door, **in the same block**. A zone that no longer exists counts as the main network.
- A zone issues nothing. In every payment: in = out + fee + what leaves.

### The tree
Binary, by note number, one form for one set of notes: a single note never hangs below an otherwise empty branch, it moves up. Opened parts are shown, the rest is a bare hash. To touch a bare hash is an error. If a note could move up because its neighbour goes, the neighbour must be shown, so nobody can leave the tree in a form that others would not compute.

## 5. Why nobody can steal
**Claim.** While less than a third of the voting weight is crooked, every coin that leaves a zone was spent by its owner's signature from a true state of that zone.
*Proof.* A final block has votes of more than two thirds, so of an honest member. He computed the step (rules 4 to 6) from the root that his own ledger holds. That root came from the step before, or is the empty tree. By induction and because hashes do not collide, the opened tree is the true tree. In it a note goes only by the lock rules, and amounts balance. The witnesses' signature appears nowhere in this argument. ∎
**Second wall.** A fault in the zone program itself can reach at most that zone's reserve: each payout is taken from it, and it cannot go below zero.
**What this rests on:** the same assumption as every main payment, no new one. A crooked third-and-more of the *whole network* breaks zones like everything else.
**Members who only follow** the chain (they were off, or they join) trust the votes under the block, as for every other rule.

## 6. What it costs a member
Sizes from the code [D]: one signer 7,349 bytes (Ed25519 with ML-DSA-87, keys and signatures); a payment with one signer, two notes in and two out about 7.7 KB; its places in the tree about 1 to 2 KB (33 bytes for every level that is not shared; zones with a million notes, 20 to 25 payments in a step).
**About 9.5 KB and one signature check for each zone payment, for every member.** A full step of 208 KB is planned for about 21 payments; **measured: 23 payments in 175 KB**, 7.6 KB each, in a small zone of 31 notes (a large zone needs more for the tree).

| Line of a member | Share for zones | Zone payments per second, all zones together [D] |
|---|---|---|
| 20 Mbit/s | 10% | 26 |
| 20 Mbit/s | half | 130 |
| 100 Mbit/s | 10% | 130 |
| Limit of proof work per block today (300 checks at 1.5 s) | | 200 |
| Limit of block size today (4 MB at 1.5 s) | | about 290 |

Passing blocks on to others multiplies the first three rows' traffic; count half or a third of them where a member sends as much as he receives. One check is budgeted at one millisecond [A]; the hashes of the tree are small beside it.

**A quiet zone costs nothing but its record.** So the number of zones is not limited by the number of steps but by traffic:
- 10,000 zones at rest: 3 to 6 MB for each member.
- Smallest useful step (one payment, author's own signature with the shorter voting key, about 5.4 KB): about 15 KB. At 10% of 20 Mbit/s that is 16 steps a second. Every zone one step a minute: about **1,000 zones**. One step every ten minutes: about **10,000 zones**.
- Busy zones share the 26 (or 130) payments a second. Ten busy zones: 2.6 (or 13) each.

## 7. What a zone gives then, honestly
**It does not make the network carry more payments.** Every member still reads and checks each one, plus the tree. Whoever needs volume needs proofs (section 11), not zones.
What it does give:
1. **The main network forgets a zone's notes.** Members keep 32 bytes, not one record for each note, and no mark for each spent one: a spent note is simply no longer in the tree. For groups that pay a lot among themselves this keeps everybody's disk small.
2. **Order without a slow agreement of its own.** Zone payments follow each other in one row, and several stand in one main transaction. A payment of two owners is possible here, which the new vote does not take outside blocks.
3. **A wall around a risk.** New rules, later programs, can be tried with a limited reserve. What breaks there stays there.
4. **Payments inside count nowhere else.** The main network sees them (section 9), but no main note moves.
Speed: a zone payment is final with the main block that holds the step, not earlier. Before that, it is a promise of the witness who has the turn.

## 8. When a zone stops
| What happens | Then |
|---|---|
| The witness with the turn is off | After at most 4 blocks the next one has it |
| All witnesses are off | A user brings his payment or his LEAVE to the door (ASK). After at most two epochs it is overdue, and he, or anybody, makes the step with it |
| All have taken their bonds out or lost them | Anybody makes steps, at once |
| Witnesses leave out one person's payments | He brings them to the door. They must be taken in order, or everybody may step |
| The network's emergency lock is on | Zone coins stand still like all coins under ordinary keys. Waiting items get overdue meanwhile; harmless |
| Everybody left | The record goes |

To make a step without witnesses one needs the zone's whole tree. `Book` builds it from the steps in the main network's blocks alone.
**Step data is kept for good.** Agreed with the coded pieces (docs/PIECES.md, section 1, branch `pieces`): *A module says which of its proofs are history (`Module::keeps_proof(kind)`, false unless it says so, true for STEP). In the records lane such a transaction keeps its raw proof; the proofs lane leaves it out. All other raw proofs stay hashes.* Whoever writes code that drops proofs from a node's disk must ask the same function.
To replay a zone, its steps are enough: no ledger, no clock, and every root is checked on the way. A copy of a book from a stranger is as good as an own one, because it either fits the root or not.
Price, at the common limit all day long: 21 GB a day before cutting, about 0.7 GB a day for each of 1,000 equal members, for ever [D]. Only the fee holds that back: a day at the limit costs its users about 2,800 BHRAM.

## 9. Attacks
| Attack | Result |
|---|---|
| All 7 witnesses sign a false step, the old theft (C1) | Refused by every honest member. Signatures do not help |
| A step that hides data | The data is in the block. No data, no vote |
| Old step again, step for another zone, payment of zone A in zone B | Number, zone and network number are signed |
| Someone passes on the step with other data | The hash of the data is signed |
| Brought payment with broken signatures handed in, so that it counts as refused | The digest covers the signatures; a changed copy makes the step wrong |
| Brought payment whose note is said to be missing | The tree must show it |
| Step that leaves the tree in another form, so that others' books break | Not possible, see the tree rule; tested |
| Same coins leave twice | The note is gone from the tree |
| Busy zones use up the common limit so that a late one cannot step | The last part of it is only for late ones. Late zones can still crowd each other; they pay for it |
| Junk sent to the witnesses | Every node checks an offer against the zone's root before it passes it on, one payment for each note, 2,000 at a time |
| Queue filled with junk to delay others | Each item costs two main fees; 64 are taken per step, several steps fit into a block. Delays, does not stop |
| Witness takes only one overdue item each time | Then everybody else may step too |
| Several people step at once in a late zone | One wins the block, the others make theirs again. Each one moves the queue |
| Steps crowd out other things from blocks | The common limit, rule 9 |
| Witness steps before others to gain from the order | Possible for one turn. No program in a zone gives anything for it today |
| Crooked majority of a zone's witnesses with many zones | They can delay for up to two epochs, after which they are passed by |
| One person is all seven witnesses | He gains nothing by it but the same delay |
| **Privacy** | Zone payments are public, like open notes. Everybody sees amounts and owners. The private pool is on the main network only |

## 10. For wallet and app
### Calls (`bhram_zones`)
| To do | Call |
|---|---|
| List and state of zones | `MainSide::zone`, `MainSide::status`: reserve, waiting, live witnesses, open to all or not, whose turn |
| Follow a zone | `Book::new(zone)`, then `follow` for every transaction of every final block since its opening. An error means: start again |
| My coins there | `Book::balance`, `Book::notes_of` |
| **Move in** | main transaction with payload `move_in(zone, to, amount)`, inputs worth amount + fee + change. Also straight to somebody else's address in the zone |
| **Pay inside** | `Book::draft(main, me, &Go::Pay { to, amount }, fee, valid_until)`, sign, try with `Book::check`, send to the witness who has the turn |
| **Move out** | the same with `Go::Leave(Exit { to, amount, zone: None })` |
| **Pay across**, zone to zone | the same with `zone: Some(other)`. One signature. It waits at the other door until that zone's next step |
| Past the witnesses | main transaction with payload `past_the_witnesses(zone, signed)` |
| Make a step oneself | `Desk::make`, sign, send |

### Fees
Inside: at least 0.001. ENTER and coins from another zone: 0.001 of the amount goes to the step. ASK: a main fee and 0.001 for the step. Leaving: the zone's fee only.

### In the node, apart from any voting engine
`bhram_zones::Desk` thinks, `bhram-node/src/zones.rs` has disk, network and clock. It needs three things from a node, whatever engine runs: the stored final blocks, the present state, and a way to hand a transaction in. No voting code knows of it.
- **The road to the witnesses:** a zone payment travels in the form of a main transaction of kind 47 that no block takes, with the opened tree as its proof. So the gossip, the quiet first leg, Tor and Nym carry it as they are, and **every node can check it before passing it on**, though it knows nothing of the zone but its root (the last 16 roots are good enough).
- **The loop:** twice a second. A validator reads the zones it serves by itself, makes a step in its turn if anything waits, one at a time, and helps zones that are late after a wait of 0 to 7 blocks drawn for each helper.
- Books are saved under `zones/`; a missing or wrong one is read again from the stored blocks. **A node that keeps only the newest blocks cannot do that**; fetching a zone from neighbours or from the pieces is not built.

| Call | |
|---|---|
| `GET /v1/zones` | all zones |
| `POST /v1/zones/{id}/keep` | keep its coins here; only the node's owner |
| `POST /v1/zones/{id}/open` | the tree opened at an address and at given notes |
| `POST /v1/zones/{id}/pay` | hand in a signed payment |
| `GET /v1/zones/tx/{id}` | waiting, final, refused, unknown |
| `POST /v1/zones/{id}/step` | the step it needs now, unsigned; only the node's owner |

### In the wallet (`bhram-wallet`, `wallet_zones.rs`)
Actions `ZoneOpen`, `ZoneIn`, `ZonePay`, `ZoneOut` (home or into another zone), `ZoneAsk` (past the witnesses) go through `prepare` and `confirm` like all others: signed once, saved, then sent, and sent again byte for byte. `zone_finish` makes a late zone's step; the wallet signs only if the step does nothing else. What to read before confirming comes from the wallet's own words (`says.rs`), the same in every app. The wallet believes coins only when they hash to the proven root; a node can hide a coin, not invent one. Opening goes round as text: the opener signs first, each witness adds his signature, the last one sends.

### What the person sees
Move in: *Locked* (main block), then *In the zone* (its next step). Move out or pay: *On its way* (a witness has it), then *Final* (the main block). After two epochs without a step: **"This zone's witnesses are late. Finish it yourself"**, one button (ASK, then a step).

### Risks to show before the first move in, in these words (the app says "validators" for witnesses)
- "Your coins are as safe as on the main network. The zone's validators cannot take them."
- "They can keep you waiting, for up to two epochs. After that you can finish it yourself."
- "Payments in a zone are public."
- "This device must know the zone's history to pay without the witnesses. Keep it, or load it again from a node that has it."
- When leaving in a hurry: "Final when the main network has the step."
Never say that a zone is faster, more private, or carries more.

## 11. Later: a proof in place of the computation
`Rules::run` is a function of root, items and data. A STARK that this function was computed would replace the 9.5 KB for each payment by one proof for each step, and only then do zones carry more than the network. It would have to prove ML-DSA signatures; nobody here has built that. The step's body stays as it is.

## 12. Open
1. See the last report for what ran. Not tested so far: seven real computers with zones, very large zones, an outside review. The Lean proof (branch `lean`, 33de0d3) covers the rule for one fixed member list, not a changing one and not this program.
2. A node that lacks old blocks cannot start to keep a zone (section 10).
3. A zone payment first sent through Tor or Nym is not repeated by the node itself, only by the wallet.
4. Changing a zone's witnesses during its life. Not needed for safety or for leaving.
5. Bonds of witnesses now guard only against idle seats. Whether 7 to 15 bonded witnesses are still wanted at all is the owner's choice; the rule was kept.
6. Time of one check: assumed, not measured. A step was measured at 23 payments in 175 KB.
