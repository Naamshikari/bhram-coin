# Looking once more for something better (22 Dec 2026)

The owner asked for new, unheard-of technology. This is what a hard search gave, attacked before it was written down. [S] sourced (read through a summarising fetcher), [D] derived here, [M] run, [O] opinion. Numbers: `docs/models/better_numbers.py`.
**Three ideas survive. Each has known relatives, named below. None is built, none is reviewed, none was found elsewhere in exactly this form after a short search, which proves nothing.**

| Wish | What survives | What a theorem forbids |
|---|---|---|
| More private payments a second on home lines | **A.** Payee checks the proof, members only the slip: about 80 to 200 times more on the same line | every member must hear of every whole-note payment (Law A) |
| Less than one round trip | **B.** Arm the money when the customer walks in: nothing to wait for at the tap | an unprepared payment needs one trip there and one back |
| Small money when more than a third is silent | **C.** The pocket: works with up to 60% silent | nobody accepts online on the word of a third or less; whole notes stop at one third |
| No heavy signatures | **D.** Hash signatures become safe again through the new-key rule; about 2.4 times lighter votes | votes and slips that others must believe need some signature |

## A. The payee checks the proof, the network folds later
**The waste.** A private payment carries 293 KB of proof, and every member reads it before he votes. But a vote answers only one question: was this note spent before? Whether the payment is *correct* is a fact anybody can check at any time, and the person who cares this second is the payee.

**The rule.**
1. The note number is made to be a public key. The payee's wallet makes one-time keys, `t` = root over four of them (one for each version of the note), and gives the payer only `T = H(t, b)` with a secret `b`. The note contains `T`. Spending shows `t`; the proof shows that a note with `T = H(t, b)` exists. Payer and network cannot link `T` with `t`.
2. The slip is `t`, payment id, one-time hash signature: about 1.4 KB for two notes. A member checks it with hashes alone and echoes. Nobody else can sign for `t`, so nobody can lock a stranger's note with rubbish.
3. The payer sends the 293 KB to the payee and to **one** packer. The payee's phone checks it while the votes come in. No count or no good proof: not paid.
4. In the background, groups of members fold the proofs. When a folded proof is signed by a quorum, the outputs enter the anchor and may be used by everybody.
5. Before that, the payee could pay on by handing his own proof along. **That shows the earlier payment to the next payee** (found by branch `fold`, FOLD-CHOICE 7.3). So the first version does not offer it: new money waits for the anchor. Later: a fresh proof over the old one (about 0.6 s).
6. Bonds, zones and unshielding accept only outputs from an anchor.

**What it gives [D].** The span is from 100 to 10,000 members (TRAFFIC.md, 23 Dec; an earlier table was too high).

| Line of each member | Every member reads the proof | Only slips |
|---|---|---|
| 20 Mbit/s | about 2 a second | 184 to 423 |
| 50 Mbit/s | about 10 | 770 to 1,960 |
| 100 Mbit/s | 22 | 1,750 to 4,520 |

And a private payment gets as fast as a public one: about 0.66 s instead of 0.92 s, because the big proof no longer travels to everybody.
**The new limit is folding:** 4.4 core-seconds per payment. 100 members with two cores each keep up with 45 a second, 1,000 with 450, 10,000 with one core each with 2,300. (The 4.4 are from our own tree. Branch `fold` measured 109 ms per payment, on a loaded machine, in the binary-field system of note 000012. That is 40 times less, but for that note's statement, not ours, and at a proof size whose security rests on unreviewed theorems.) So more members now do mean more payments. If folding falls behind, payments stay final, but new money waits longer before it can be spent on.

**Attacks.**
- *False payment, partner in crime as payee:* two crooks can make a "final" payment without value. It never gets a proof, never enters an anchor, and no honest payee takes it. No money is made.
- *Rubbish to fill the line:* slips cost nothing to make. So the packer must have checked the proof, has a share of the line by his bond, and pays the fee if the proof never comes. Crooked packers can waste at most their own share.
- *Payee offline, or paying to an old fixed address:* nobody can make `T` for him. Such money goes the slow way (all members read the proof) or waits for folding. Phones that meet exchange `T` anyway.
- *Signing twice with one one-time key* leaks that key: only the cheater's own note is at risk. A freed note uses the next of the four keys.
- *Payee's check and folded check disagree:* the note would be stuck. Both must check the same statement and refuse in the same order; until then a block can take the raw proof.
- *A forged fold makes false money.* Today it would only spoil a record, because every member also reads the raw proof. So A comes in halves: first the light vote with every raw proof still read by all, for as long as needed; then the fold, with a second belt (BUILD-PLAN.md, stage 8). No proof system has a proof that folding is safe at any depth; that is assumed everywhere (Barbara, Chiesa, Guan 2024/728, named by branch `fold`). The first half gives the speed, only the second gives the volume.

**Known relatives.** Shielded CSV [S] already lets only the receiver check proofs, with a public key as the note number, on a chain with total order. Unicity [S] folds proofs of insertions. Different here: no chain on the payment path, hash signatures, folding by the members themselves, and folding only behind a second belt.
**Price:** a changed note and circuit (the two extra hashes are small, the fold tree is not finished), and a new review. **This is the one to build** [O]; it can be added at stages 5 and 8 without touching the vote.

## B. Armed money: finished at the tap
**The wall [D].** If the payee is chosen at the tap, more than two thirds must hear of it and the payee must hear from them: one trip there, one back. Anything faster lets the payer do the same with a second payee. Pod [S] reaches this and calls it optimal.
**The door.** The wall counts from the moment the *payee* is known, not the amount. The shop is known when the customer enters or the till starts to scan. The wallet then pays, say, 50 into a contract: "only this shop may take it, at most what I sign, the rest is mine". That takes 0.7 s in the background. At the tap the phone signs the amount, the shop checks one signature on its own: **a few hundredths of a second, even if the internet has just failed.** The shop closes the contract with one ordinary payment.
**Attacks.** The payer cannot use the money elsewhere. The shop cannot take more than was signed. If the shop does nothing, the payer gets the rest back after a time limit, which needs a block. Locked money is the price. Observers see an armed amount being closed, nothing more, if the pool carries it.
**Known relatives:** payment channels. New is only the use: one visit, made before the tap.

## C. The pocket: small money while more than a third is silent
**The rule.** While the network is whole, the owner locks a cover `D`. Each member signs small payments from it as long as their sum, *as far as he has seen*, is at most `c`. A payee accepts with signatures of weight `w`, where `w` may be less than two thirds.
**Theorem [D].** With crooked weight `b`, everything honest payees ever accept is at most `c (1-b)/(w-b)`. *Proof.* Each accepted payment carries honest signatures of weight at least `w-b`. Summed over all payments, value times honest weight is at most `c (1-b)`. Divide. ∎ So `c = D (w-b)/(1-b)` is always covered. No clock, no luck, any cut of the network, any number of copies of the phone. [M] Every way of signing with 6 members stays inside the bound.

| Payee asks for | May be silent | Of a cover of 100 can be spent |
|---|---|---|
| 60% | 40% | 40 |
| 50% | 50% | 25 |
| 40% | 60% | 10 |

**Walls.** At one third or less the crooks alone could sign, so nothing online works; there the offline and island notes serve. While no record can be made the pocket is not refilled. And the cover must have been locked before the trouble.
**Known relatives:** Bazzi and Tucci-Piergiovanni's fractional payments [S] uses small shares to let payments run in parallel, but needs fewer than 1/8 crooked. The aim here is different: silent members, up to one third crooked.
**It fits the owner's rule for the village:** show more money than you spend. One pocket can serve online, half online and offline.

## D. Lighter signatures
- **Survives:** votes with one-time hash keys. They were refused because a restored disk can use a key twice. With rule M4 the vote key lives in memory only and is new after every start, so a disk brings nothing back. 8.5 instead of about 20 Mbit/s at 10,000 members, no lattice to trust. Left over: copying a *running* virtual machine still copies the key; it can cost that member his bond, not the network. Every start without a chip counter costs about 20 minutes of silence. Worth measuring after ML-DSA works.
- **Dead: secret stamps (MACs) instead of slip signatures.** [Short Signature-Free Transactions][ssf] [S] does it with 416 bytes for 256 members, but only below one fifth crooked. Reason [D]: at the close an honest member must prove that he saw a payment; without a signature a crook can claim the same about any stranger's note.
- **Dead: "yes" as a single revealed secret.** It cannot say *to what* if the packer sent two packets. Fixing the packet first costs a second round.
- **Dead: commit first, reveal later, for slips.** One more round trip.

## E. Also tried
- *A random group checks each proof instead of all members.* Safe with 128 bits only from about 1,500 checkers per payment when a third is crooked and a third may be silent. Saves nothing below 1,500 members, 6 to 7 times at 10,000. Weaker than A.
- *Check a slice and shout.* A cut network does not hear the shout. Dead for payments.
- *One round and free quarrelled notes at once.* Forbidden for crooks up to a third (ROOT-CAUSE.md, Theorem 3); needs below one fifth.
- *More than one third crooked.* Two quorums may then share only crooks. No door for whole notes. The pocket formula shows what is left: with `b = 0.4` and `w = 0.7`, half of the cover.
- *Quantum physics.* A quantum state cannot be copied, so a true quantum note could not be spent twice, with no vote at all. It needs a memory that keeps such states for days in a phone, and a network that carries them. Neither exists. A quantum source of random numbers does not help: no draw decides anything here. The slot for quantum notes stays open.
- *A clock for everybody* would allow up to one half crooked, but then a late message makes false money. Not acceptable for phones and home lines [O].

## What I recommend [O]
Vote first, exactly as in CHRONOFOLD-VOTE.md, because A, B and C all stand on it. Then A, which removes the weakest number of the whole project. Then C together with the offline notes. B is a wallet feature of a few weeks once contracts run by votes.
A and C need their own machine check before code; only C's bound was tried so far.

## Sources
- [Shielded CSV](https://eprint.iacr.org/2025/068.pdf); [Unicity](https://ar5iv.labs.arxiv.org/html/2608.05316) (via branch `beyond`)
- [Pod](https://eprint.iacr.org/2025/1682); [fractional spending](https://arxiv.org/html/2405.05645v1)
- [Short Signature-Free Transactions][ssf]; [hash commit-reveal](https://arxiv.org/pdf/2605.06853); [bounds for one round](https://arxiv.org/abs/2102.12825)
- Seen, not used: [Bonsai](https://eprint.iacr.org/2026/1987), private payments without stored note numbers; its summary did not say how it stops a double payment. Worth a full read by the private worker.

[ssf]: https://arxiv.org/pdf/2612.07696
