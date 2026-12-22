# Money without internet: the echo note (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion, [U] could not be read. Web pages were read through a summarising fetcher. Working name; no trademark check (a crypto project called Echo Protocol exists).
Status: design and simulation. Not built into the offline, island or self-naming crates. Nobody outside has reviewed it.

## 1. One page

Anna pays Ben by phone. There is no internet. The danger is not false money. It is copied money: Anna's phone can hand the same note to Ben now and to Cara an hour later. Both copies are perfect, and Ben cannot see Cara.

There are three ways out, and we show below that there is no fourth:
1. **Somebody near Ben remembers.** A village.
2. **The note was made out to Ben from the start.** A name.
3. **Anna's phone has a chip that can sign only once.** A chip.

**The village remembers.** Twelve shops agree to remember for each other. When Anna pays Ben, Ben's phone calls out: "Note 817 is being paid to me." Every shop that hears it looks in its book. Not there: it writes the line down for ever and calls back "heard". That is an echo. Already there: it calls back the older payment, and Anna is caught.

How many echoes does Ben need? More than half of the twelve. Each shop echoes a note only once, so nobody else can ever hold more than half as well. This needs no chip, no deposit and no trust in Anna.

If Ben hears fewer shops, a deposit fills the gap. Say Anna has also locked away three more notes. Even if broken radios split the twelve shops into groups that cannot hear each other, there can be at most three groups of four. So at most three people can hold four echoes, and Anna's locked money pays all three. **Fewer echoes, larger deposit.** One formula says how much.

So the thief's sum is simple. Anna sells three copies, gains three, and loses four. Four copies cannot be sold. Copying her phone, breaking her chip or restoring an old backup changes nothing, because nobody asked her phone to be honest. The memory is in the village.

**What if a shop lies** and echoes both Ben and Cara? An echo given twice counts for neither. Then whoever has the most echoes left is paid first. So Ben needs to trust only shops he heard himself, not the whole village.

**What if somebody jams the radio?** Ben hears nothing, and silence is never a yes. He can still take a note that was made out to him, or a small amount from a phone with a chip.

**What if Anna loses her phone?** Her notes are remembered by the village. New phone, same 24 words, same money.

**What stays impossible:** two strangers alone in a desert, no name on the note, no chip. No program can help them. That is proved in section 2, not a missing feature.

## 2. The law and its proofs

A note is locked on the chain together with a list. Words used below:
- `n`: shops on the note's list. A shop here is any device with a key: a till, a friend's phone.
- `m`: how many copies the locked money can pay in full, always at least 1.
- `a`: different shops whose echo of this very payment the payee holds, his own included if he is on the list.
- `s`: how many of those `a` may be liars. A liar echoes two payments of one note. A shop that lost its book counts as one.

**Assumptions for everything here.** (A1) The chain is safe and comes back at some time. (A2) Signatures cannot be forged and hashes do not collide. (A3) An honest shop writes before it echoes and echoes one payment per note, for ever. (A4) The payment reaches the chain before the note is closed (section 3 shows who brings it, and that a dark region stops the clock). **Not assumed:** anything about the payer, his phone, chip, backups or helpers, about other payees, about radio, or about shops the payee did not hear.

**Claim 1, silence. [D]** Take any protocol in which an honest payer can pay an honest payee while the two hear nobody else, and in which the payer's device can be copied. Then `k` payees who cannot hear each other can be made to accept the same note, for every `k`. To make them whole somebody must have set aside `k` times its value.
*Proof.* Start `k` copies of the payer's device, one per payee. Each payee sees exactly what he would see from an honest payer, so he accepts. Money paid out must come from somewhere. ∎
Ways out, and only these: the device cannot be copied (chip, or quantum money), the payees hear something in common (echoes), or the note names who may accept (then `k` is at most the number of names). [S] The digital euro's critics reach the same wall through the CAP theorem ([Grothoff and others][revisited]).

**Claim 2, the echo law. [D]** A payee who holds `a` echoes, at most `s` of them from liars, is paid in full if

    a · (m + 1)  >  n + m · s

whatever the payer, the other payees and all shops he did not hear do.
*Settlement rule.* An echo counts for a payment only if its shop echoed no other payment of that note. Payments are ranked by counted echoes. The first `m` are paid in full.
*Proof.* Our payee keeps at least `a - s` counted echoes. Take a rival ranked at or above him. Its counted echoes come from shops outside his `a` shops: a shop that echoed both counts for neither. Counted echoes of different rivals do not overlap. So the rivals together hold at most `n - a`, and each holds at least `a - s`. Their number is at most `(n - a)/(a - s)`, which the law makes smaller than `m`. He is among the first `m`. ∎
Note what is missing: a limit on the number of liars in the whole place.

**Claim 3, nobody can do better. [D]** Take any protocol that lets a payee accept whenever `a` of the `n` shops answer, against a payer whose device can be copied and `s` lying shops. Then `floor((n - s)/(a - s))` payees can be made to accept one note. So the deposit cannot be smaller, or the echoes fewer, than Claim 2 says.
*Proof.* Split the honest shops into groups of `a - s` that cannot hear each other. Put one payee in each group. The `s` liars and a fresh copy of the payer talk to each group as if it were the first. Every payee hears `a` shops and sees an honest run, so he accepts. The locked money must cover `floor((n - s)/(a - s))` notes, and Claim 2's condition is exactly that this is at most `m`. ∎

**Claim 4, copying never pays. [D]** Lock `m + 1` times the note (the note and `m` more). Of this, `m` parts can pay people and one part is always lost when two payments of one note are proven. If every shop that sells follows the law with a correct `s`, the thief ends at least one note poorer, for any number of copies, helpers and false names.
*Proof.* Honest acceptors number `g ≤ m` and are paid first. Goods are worth `g`, false names draw at most `m - g`, and the thief locked `m + 1`: the sum is at most `-1` note. ∎ With no deposit (`m = 1`, only the note locked) the sum is at most 0, and he loses what else was in the lock.

**Claim 5, backups are harmless. [D]** Claims 2 to 4 hold even if the payer's keys are public. So a wallet may keep offline money in its ordinary backup. One rule protects an honest owner from himself: a restored phone first asks the shops what they know (section 3).

**Claim 6, a jammer cannot steal. [D]** Losing messages only makes `a` smaller. *Proof:* the law is monotone in `a`. ∎

**One formula, all cases** (`s = 1` where others are heard; needed echoes include the payee's own)

| The note's list | No deposit (`m = 1`) | Deposit 3 times (`m = 3`) | Deposit 5 times (`m = 5`) |
|---|---|---|---|
| 1 shop: a name | 1: himself, in total silence | 1 | 1 |
| 3 shops | 3 | 1: each alone, in silence | 1 |
| 5 shops | 4 | 3 | 1: each alone, in silence |
| 7 shops | 5: the known "5 of 7" | 3 | 3 |
| 12 shops | 7 | 4 | 3 |
| 20 shops | 11 | 6 | 5 |
| 60 shops | 31 | 16 | 11 |

**What is not new.** The bound on split histories is in [Zeno (2009)][zeno] and [ZLB][zlb], both for servers. Paying with a deposit while shops vouch is [Snappy (2020)][snappy], for shops with permanent internet and majorities only. Spending a fraction of a balance with fewer validators is [Bazzi and Tucci-Piergiovanni (2023)][frac]. Dividing rights among replicas is the [escrow method][escrow]. **What I did not find elsewhere** (not proof that it does not exist): the law with the payee's own `s`, the settlement by echoes given only once that makes it hold without a limit on liars, and its use for cash between disconnected shops with a name, a village and a deposit as one rule.

[revisited]: https://arxiv.org/pdf/2601.18644
[zeno]: https://www.usenix.org/legacy/events/nsdi09/tech/full_papers/singh/singh_html/index.html
[zlb]: https://arxiv.org/pdf/2007.10541
[snappy]: https://arxiv.org/pdf/2001.01278
[frac]: https://arxiv.org/html/2405.05645
[escrow]: https://arxiv.org/pdf/1503.09052

## 3. The protocol

One kind of note with two locks. The first is the list (echoes). The second, optional, is the payer's chip.

**Lock, online, minutes to months before.** One chain record: the list (a public place with the shops of that day, or up to 8 hidden names, each a hash of a key and a random number); parts such as 1, 2, 5, 10, 20; `m`; the money, `m + 1` times the parts, or just the parts without a deposit; the payer's key as a hash; last day to pay `t1`. The money can come from the private pool, so the record names nobody. Every device keeps one 32-byte root per epoch for all locks; the payer keeps a path of about 1 KB to it.

**Pay, offline.**
1. The payee shows `c`, a hash of his key and 32 fresh random bytes, and the amount.
2. The payer picks parts, signs the order (lock, parts, `c`, valid 2 minutes), writes it down and sends it with the path.
3. The payee checks record and signature, writes, and calls the order out. Any carrier will do: Wi-Fi, Bluetooth, a LoRa stick, QR shown to a neighbour, a child running next door.
4. Each shop on the list checks the order and its book. Free: it writes, then echoes `(lock, parts, c)`. Taken: it answers with the older order.
5. The payee counts echoes of shops he knows. The law holds: both screens say `Covered`. An older order comes back: `Copy`, and the two orders are the proof.

An echo is a signature, or on slow radio a 16-byte code under a key the two shops share. The code is enough for Claim 2, because the honest shop reports the same line itself.

**Settle.** Whichever shop comes online first posts its book since last time: about 40 bytes a line and one signature for all. That settles everybody it heard, also a payee whose phone has died. A payee adds signed echoes of shops that stay silent; a shop caught with two echoes for one note loses its bond, half of it to those it harmed. Payments that pass the law with the list's own `s` are paid at once, the others at closing by rank.

**Close.** Two payments with `s` in doubt can only be told apart by reports, so unspent parts return when `n - a0 + 1 + s` shops have reported (`a0 = floor(n/(m+1)) + 1`): then no unseen payment can satisfy the law. On ordinary days the shops are online and answer within seconds, so locked money comes back when it is wanted. If shops stay silent it returns 10 days after `t1`; **these days count only while enough shops of that list are in touch with the chain.** A region that is dark for a month loses nothing. Hard end: 400 days.

**Undo.** The payee signs "void" and the shops free the parts.
**Go on spending.** With more than half of the list (`m = 1` in the law) a payment may be passed on, inside the place or to another list or name, any number of times. So money circulates during a long blackout.
**Restored phone.** It first asks the shops what they know, and uses an old note only after `n - a0 + 1 + s` of them say "free". Otherwise it waits for the internet.

**What the payee's screen says**

| Status | Rests on | Limit |
|---|---|---|
| `Final` | the chain | none |
| `Covered` | the law, Claim 2 | none needed |
| `Chip` | the payer's chip signs once, see below | small, section 5 |
| `Own risk` | nothing; off by default | the shop's choice |
| `Refused` | | |

**The chip lock, today. [S]** Android: a key made with [`setMaxUsageCount(1)`][single] is destroyed after one signature, and the limit is part of the key's [attestation][tag] (tag 405) and enforced in the secure hardware where the phone reports `FEATURE_KEYSTORE_SINGLE_USE_KEY`. One such key per note. A changed app or a rooted phone cannot get a second signature. This is stronger than the current crate, whose long-lived chip key "signs whatever it is given". iPhone: [App Attest][appattest] puts a counter into every signature; the lock names key and counter value. According to [published reverse engineering][rev] that counter sits in the system's keychain, not in the Secure Enclave. So it stops a changed app, not a broken iOS. Neither has been tried on a phone here.

**Choosing the list.** On ordinary days the app measures which shops hear each other, and proposes lists of shops that really do. The wallet spreads a pocket over the lists and names its owner uses, and over the chip.

[single]: https://gitlab.e.foundation/e/os/android_frameworks_base/-/commit/892c82e0f284ef9add4faad9f4cec8cfa2cace42
[tag]: https://source.android.com/docs/security/features/keystore/attestation
[appattest]: https://developer.apple.com/documentation/devicecheck/validating-apps-that-connect-to-your-server
[rev]: https://github.com/Leeksov/ios-appattest-research

## 4. Twelve designs, attacked

Every one was asked for the owner's case first: a note made on the spot, then copies in several offline shops.

| # | Design | What the attack found | Verdict |
|---|---|---|---|
| 1 | Bigger deposit, any shop (today's rule, 3 or 5 times) | Copies are not limited (Claim 1). Pays from 4 or 6 victims; **with the thief's own false names asking for compensation already from 3 or 5** (formula in `offline-sim.rs`) | dead alone |
| 2 | Time limits, half-life | A gang shows the note in 100 shops in the same minute. In a blackout the honest user's own notes die after 30 minutes | dead alone |
| 3 | Chip only (as the digital euro) | Stops everybody without a broken chip. One break sells without limit and looks real | survives, small amounts |
| 4 | Self-naming, flags, gossip | Names the thief after the goods are gone; he sleeps for a year, then strikes once. A jammer stops the flags | survives as evidence only |
| 5 | Shout and listen: silence means "no copy" | A 20-dollar jammer makes silence. Copies again without limit | dead; "silence is never a yes" |
| 6 | Island, 5 of 7, falling back to a deposit | Sound with 5 echoes. With 3 or 4 it falls back to design 1, and jamming forces that | survives, as one case of the law |
| 7 | Split the deposit: each shop may take 1/n of it, alone | Never a loss, but 20 shops means 5% each | survives where the note names few shops |
| 8 | Note made out to one shop or person | Nothing to attack: the only victim is the one who remembers. Useless elsewhere | survives |
| 9 | Echo law | Falls only if more of the payee's *own* echoes lie than he allowed for | **survives, the core** |
| 10 | Flags from outside: satellite, radio station, LoRa | Too late for a note made ten minutes ago | survives for lists, roots, bad chips |
| 11 | Insurance pays all victims | Colluding shops invent victims and empty the pool | dead, except up to what a shop has itself paid in |
| 12 | Coin with a chip, handed over by hand | Moves the thing itself, so any number of hops. A broken coin can be cloned into fake bodies | survives as optional hardware, low values |

**The combination:** 9 at the centre, with 8 as its smallest list and 6 and 7 as other cases of the same formula; 3 as second lock for strangers in silence; 10 to deliver lists and bad-chip notices; 12 for people without a phone.

**One-way flags to phones without internet (10). [D]** The witnesses sign with keys released later by schedule, as [Galileo does for its time signal][osnma]: 16 bytes per witness, only hashes, so safe against quantum computers. Five of seven witnesses and twenty 8-byte entries need 240 bytes. That fits one LoRa packet pair, a printed QR code, or about 20 seconds of sound from an ordinary radio into a phone's microphone at 100 bit/s. It needs a clock right to half a minute. Not built.

**Satellites narrow the problem.** [S] Since 2025 phones reach satellites directly, and other people's apps may use this on iOS 26 with a [declared entitlement][kddi] and a supporting operator. An order is 2.5 KB. Whoever has sky and such a plan is online, and gets `Final`.

[osnma]: https://www.euspa.europa.eu/galileo-osnma
[kddi]: https://tech-note.kddi.com/n/n735d44b20262?hl=en&gs=64a7261a03bdaa3dd099f3b541fb4592

## 5. Six attackers against the combination

| Attacker | Gets | Pays | Who loses |
|---|---|---|---|
| Thief with copies, any number, gang, false names | `Covered` or named: at best minus one note. Without a deposit: 0 | the deposit and everything left in the lock | nobody |
| Colluding shops | Nothing while at most `s` of a victim's own echoes lie. Beyond that, further copies up to one per victim | each liar: his bond, by two of his own signatures | the victim, then paid from the liars' bonds |
| Broken chip | Only `Chip` payments: strangers reached before the notice, times the limit, minus the deposit | see below | shops, up to the limit each |
| Cloned or changed app | nothing | | nobody |
| Jammer | nothing; he stops `Covered` where he stands | equipment, a crime in most countries | sellers lose sales; names and chip go on |
| Restored backup | thief: nothing. Honest owner: safe if he asks first | | nobody |

**What a chip is worth breaking. [S]** Attestation keys of Android phones leak and are traded, and are [revoked in days to weeks][leak]. So only chains from Google's remote provisioning should count, and the certificate's own count of [certificates issued in 30 days][tag] should be read. StrongBox was present in [8.7% of premium, 7.2% of medium and 0.2% of cheap phones][cct] in 2024, so "a common Android" means the main chip's protected area, not a separate chip. For iPhones since the XS there was [no public break-in for iOS 26 and 27][jb] in October 2026, and Apple [pays up to 2 million dollars][bounty] for the worst kind. A certified Infineon chip gave up its key after [minutes of contact][eucleak].

**A limit with a price tag. [O]** The chain posts a reward for the first who shows two signatures of one single-use key, per phone family. If it stands unclaimed, nobody who could break that family found the reward worth taking. The `Chip` limit is the reward divided by the number of strangers a gang can reach before a notice (measured in section 6). A claimed reward sets that family's limit to zero by itself. This is evidence, not proof: a thief may steal first.

**Who pays for a broken chip.** First the deposit, then the liars' bonds, then the pool, but to a shop never more than its own contributions of the last year, so invented victims earn nothing. The rest is the shop's loss, shown before it says yes.

[leak]: https://a-sit-plus.github.io/warden-supreme/technical/android/leakedkeys
[cct]: https://arxiv.org/html/2601.11745
[jb]: https://www.applefirmwares.com/blog/ios-jailbreak-status
[bounty]: https://www.macrumors.com/2025/10/10/apple-bug-bounty-program-overhauled/
[eucleak]: https://ninjalab.io/eucleak/

## 6. Experiment

**Kill criteria, written before the first run.** The design is dead, or has to be cut to what survives, if in any run:
- K1. a payee who followed the law, with no more liars among his echoes than he allowed for, is not paid in full;
- K2. a thief ends with a gain from `Covered` or named payments;
- K3. an honest payer loses money or is convicted, restored phones included;
- K4. fewer honest payments go through than: village 70%, market day 90%, city blackout 60% (of attempts in shops that take BHRAM; `Covered`, named or `Chip`; the equipment is named with each figure);
- K5. it does worse than today's rules for people of the same means over the whole event;
- K6. people with a pocket of 20 fall more than 10 points behind people with 200;
- K7. the median user has to lock more than twice what he spends.

Results: not run yet.
