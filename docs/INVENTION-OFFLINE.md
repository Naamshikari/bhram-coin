# Money without internet: the echo note (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion, [U] could not be read. Web pages were read through a summarising fetcher. Working name; no trademark check (a crypto project called Echo Protocol exists).
Status: design, proofs on paper, settlement rule tested (crate `offline-lab`). Not built into the offline, island or self-naming crates. Nobody outside has reviewed it.

## 1. One page

Anna pays Ben by phone. There is no internet. The danger is not false money. It is copied money: Anna's phone can hand the same note to Ben now and to Cara an hour later. Both copies are perfect, and Ben cannot see Cara.

There are three ways out, and we show below that there is no fourth:
1. **Somebody near Ben remembers.** A village.
2. **The note was made out to Ben from the start.** A name.
3. **Anna's phone has a chip that can sign only once.** A chip.

**The village remembers.** Twelve shops form a circle: they know each other and sign that they will remember for each other. When Anna pays Ben, Ben's phone calls out: "Note 817 is being paid to me." Every shop that hears it looks in its book. Not there: it writes the line down for ever and calls back "heard". That is an echo. Already there: it calls back the older payment, and Anna is caught.

How many echoes does Ben need? More than half of the twelve. Each shop echoes a note only once, so nobody else can ever hold more than half as well. This needs no chip, no deposit and no trust in Anna.

If Ben hears fewer shops, a deposit fills the gap. Say Anna has also locked away three more notes. Even if broken radios split the twelve shops into groups that cannot hear each other, there can be at most three groups of four. So at most three people can hold four echoes, and Anna's locked money pays all three. **Fewer echoes, larger deposit.** One formula says how much.

So the thief's sum is simple. Anna sells three copies, gains three, and loses the four she locked. Copying her phone, breaking her chip or restoring an old backup changes nothing, because nobody asked her phone to be honest. The memory is in the village.

**What if a shop lies** and echoes both Ben and Cara? An echo given twice counts for neither. Then whoever has the most echoes left is paid first. Ben allows for one or two liars and asks for an echo or two more.

**What if Anna brings her own false shops?** They are not in Ben's circle. Ben takes only notes of circles he belongs to or has chosen himself.

**What if somebody jams the radio?** Ben hears nothing, and silence is never a yes. He can still take a note that was made out to him, or a small amount from a phone with a chip.

**What if Anna loses her phone?** Her notes are remembered by the village. New phone, same 24 words, same money.

**What stays impossible:** two strangers alone in a desert, no name on the note, no chip. No program can help them. That is proved in section 2, not a missing feature.

## 2. The law and its proofs

A note is locked on the chain for one circle of shops, or for one name.
- `n`: shops in the circle. A shop here is any device with a key: a till, a friend's phone. A name is a circle of one.
- `D`: the deposit, counted in notes. Locked are `D + 1` notes: **the note itself and the deposit.**
- `m`: copies the chain pays in full. **It counts the note itself: without a deposit `m = 1`.** With a deposit, one of the `D + 1` locked notes is always lost once two payments of a note are proven, so that a copier is poorer and not just even: `m = D`. (If the owner wants nothing burned, `m = D + 1`: fewer echoes, and the thief can break even.)
- `a`: shops of the circle whose echo of this very payment the payee holds, his own included if he is in the circle.
- `s`: how many of the others may be liars. A liar echoes two payments of one note, or denies his echo. A shop that lost its book counts as one. `s` is fixed per circle, never a share of what was heard (section 4).

**Assumptions for everything here.** (A1) The chain is safe and comes back at some time. (A2) Signatures cannot be forged and hashes do not collide. (A3) An honest shop writes before it echoes and echoes one payment per note, for ever. (A4) The payment reaches the chain before the note is closed (section 3 says who brings it and what happens to a dark region). **Not assumed:** anything about the payer, his phone, chip, backups or helpers, about other payees, about radio, or about shops the payee did not hear.

**Claim 1, silence. [D]** Take any protocol in which an honest payer can pay an honest payee while the two hear nobody else, and in which the payer's device can be copied. Then `k` payees who cannot hear each other can be made to accept the same note, for every `k`. To make them whole somebody must have set aside `k` times its value.
*Proof.* Start `k` copies of the payer's device, one per payee. Each payee sees exactly what he would see from an honest payer, so he accepts. Money paid out must come from somewhere. ∎
Ways out, and only these: the device cannot be copied (chip, or quantum money), the payees hear something in common (echoes), or the note names who may accept. [S] The digital euro's critics reach the same wall through the CAP theorem ([Grothoff and others][revisited]).

**Claim 2, the echo law. [D]** A payee who holds `a` signed echoes, at most `s` of them from liars, is paid in full if

    a · (m + 1)  >  n + m · s

whatever the payer, the other payees and all shops he did not hear do.
*Settlement rule.* An echo counts for a payment only if its shop echoed no other payment of that note. Payments are ranked by counted echoes. The first `m` are paid in full.
*Proof.* Our payee keeps at least `a - s` counted echoes. Take a rival ranked at or above him. Its counted echoes come from shops outside his `a` shops: a shop that echoed both counts for neither. Counted echoes of different rivals do not overlap. So the rivals together hold at most `n - a`, and each holds at least `a - s`. Their number is at most `(n - a)/(a - s)`, which the law makes smaller than `m`. He is among the first `m`. ∎
There is no limit on liars in the rest of the circle.

**Claim 2b, short codes. [D]** On slow radio an echo may be a 16-byte code under a key the two shops share. The payee cannot show a code to anybody, so a liar can deny it and give his echo to a rival. If `y` of the `a` echoes are codes, the law is

    a · (m + 1)  >  n + m · s + min(s, y)

*Proof.* As above, but up to `min(s, y)` of his own shops may now count for rivals. ∎ My first version said codes change nothing. The worker of `bhram-offline` broke it: 7 shops, no deposit, 5 codes, 2 liars, paid nothing. With codes he needs 6.

**Claim 3, nobody can do better. [D]** Take any protocol that lets a payee accept whenever `a` of the `n` shops answer, against a payer whose device can be copied and `s` lying shops. Then `floor((n - s)/(a - s))` payees can be made to accept one note. So the deposit cannot be smaller, or the echoes fewer, than Claim 2 says.
*Proof.* Split the honest shops into groups of `a - s` that cannot hear each other. Put one payee in each group. The `s` liars and a fresh copy of the payer talk to each group as if it were the first. Every payee hears `a` shops and sees an honest run, so he accepts. The locked money must cover `floor((n - s)/(a - s))` notes, and Claim 2's condition is exactly that this is at most `m`. ∎

**Claim 4, copying never pays. [D]** If every shop that sells follows the law with a correct `s`, a thief who locked a deposit ends at least one note poorer, for any number of copies, helpers and false names. Without a deposit he ends at best even, and loses what else was in the lock.
*Proof.* Honest acceptors number `g ≤ m` and are paid first. Goods are worth `g`, false names draw at most `m - g`, and `m + 1` notes were locked (without a deposit: `m = 1`). ∎

**Claim 5, backups are harmless. [D]** Claims 2 to 4 hold even if the payer's keys are public. So a wallet may keep offline money in its ordinary backup. One rule protects an honest owner from himself: a restored phone first asks the shops what they know (section 3).

**Claim 6, a jammer cannot steal. [D]** Losing messages only makes `a` smaller. *Proof:* the law is monotone in `a`. ∎

**Echoes needed, the payee's own included** (computed by `tests/law.rs`)

| Circle | Liars allowed | No deposit (`m = 1`) | Deposit 3 (`m = 3`) | Deposit 5 (`m = 5`) |
|---|---|---|---|---|
| 1: a name | none | 1: himself, in total silence | 1 | 1 |
| 5 shops | 1 | 4 | 3 | 1 |
| 7 shops | 1 / 2 | 5 / 5 (the known "5 of 7") | 3 / 4 | 3 / 3 |
| 12 shops | 1 / 2 | 7 / 8 | 4 / 5 | 3 / 4 |
| 20 shops | 1 / 2 | 11 / 12 | 6 / 7 | 5 / 6 |
| 60 shops | 1 / 2 | 31 / 32 | 16 / 17 | 11 / 12 |

**Tested on the settlement rule itself** (`tests/settle.rs`): every possible behaviour of circles of up to 5 shops with 3 to 4 payments, with signatures (1.0 million cases) and with codes (2.2 million), and 200,000 larger circles by chance. No careful payee was short, no thief ended better than minus one note, no money appeared. Where the law fails, a losing payee was constructed for every circle up to 12. With the settlement rule damaged on purpose the tests fail.

**What is not new.** The bound on split histories is in [Zeno (2009)][zeno] and [ZLB][zlb], both for servers. Paying with a deposit while shops vouch is [Snappy (2020)][snappy], for shops with permanent internet and majorities only. Spending a fraction of a balance with fewer validators is [Bazzi and Tucci-Piergiovanni (2023)][frac]. Dividing rights among replicas is the [escrow method][escrow]. **What I did not find elsewhere** (not proof that it does not exist): settling by echoes given only once, which makes the guarantee independent of liars the payee did not hear, and one rule that joins name, village and deposit for cash between disconnected shops.

[revisited]: https://arxiv.org/pdf/2601.18644
[zeno]: https://www.usenix.org/legacy/events/nsdi09/tech/full_papers/singh/singh_html/index.html
[zlb]: https://arxiv.org/pdf/2007.10541
[snappy]: https://arxiv.org/pdf/2001.01278
[frac]: https://arxiv.org/html/2405.05645
[escrow]: https://arxiv.org/pdf/1503.09052

## 3. The protocol

One kind of note with two locks. The first is the circle or the name. The second, optional, is the payer's chip.

**Form a circle, online.** Its members sign one roster together: all keys, `s`, a coarse region. A new member needs every member's signature. A shop puts up a bond. Nobody else is asked, and nobody can add himself.

**Lock, online, minutes to months before.** One chain record per part (1, 2, 5, 10, 20 ...): circle, or a hidden name (hash of a key and a random number); `D`; the money, `D + 1` times the part; the payer's key as a hash; last day to pay `t1`. The money can come from the private pool, so the record names nobody. Every device keeps one 32-byte root per epoch for all locks; the payer keeps a path of about 1 KB to it.

**Pay, offline.**
1. The payee shows `c`, a hash of his key and 32 fresh random bytes, and the amount.
2. The payer picks parts, signs the order (parts, `c`, valid 2 minutes), writes it down and sends it with the path.
3. The payee checks circle, record and signature, writes, and calls the order out. Any carrier will do: Wi-Fi, Bluetooth, a LoRa stick, QR shown to a neighbour, a child running next door.
4. Each shop of the circle checks the order and its book. Free: it writes, then echoes `(parts, c)`. Taken: it answers with the older order.
5. The payee counts. The law holds: both screens say `Covered`. An older order comes back: `Copy`, and the two orders are the proof.

**Settle.** Whichever shop comes online first posts its book since last time: about 40 bytes a line and one signature for all. That settles everybody it heard, also a payee whose phone has died. A payee adds signed echoes of shops that stay silent or deny. A shop caught with two echoes for one note loses its bond, half of it to those it harmed. Payments that pass the law with the circle's `s` are paid at once, the others at closing by rank.

**Close.** Unspent parts return when `n - a0 + 1 + s` shops have said "not echoed by me, and never will be" (`a0 = floor(n/(m+1)) + 1`): then no unseen payment can satisfy the law. On ordinary days the shops are online and answer within seconds, so locked money comes back when it is wanted. If shops stay silent it returns 10 days after `t1`. **These days count only while the region is in touch:** at least half of its shops of the week before were online that day. A region that is dark for a month loses nothing. Hard end: 400 days.

**Undo.** The payee signs "void" and the shops free the parts.
**Go on spending.** With the echoes for `m = 1` (more than half) a payment may be passed on, inside the circle or to another circle or name, any number of times. So money circulates during a long blackout.
**Restored phone.** It first asks the shops what they know, and uses an old note only after `n - a0 + 1 + s` of them say "free". Otherwise it waits for the internet. If an old payment broke off with too few echoes and none of these shops saw it, paying again looks like copying: that rest of risk stays with the owner of the backup.

**What the payee's screen says**

| Status | Rests on | Limit |
|---|---|---|
| `Final` | the chain | none |
| `Covered` | the law, Claim 2 | none needed |
| `Chip` | the payer's chip signs once, see below | small, section 6 |
| `Own risk` | nothing; off by default | the shop's choice |
| `Refused` | | |

**The chip lock, today. [S]** Android: a key made with [`setMaxUsageCount(1)`][single] is destroyed after one signature, and the limit is part of the key's [attestation][tag] (tag 405) and enforced in the secure hardware where the phone reports `FEATURE_KEYSTORE_SINGLE_USE_KEY`. One such key per part. A changed app or a rooted phone cannot get a second signature. This is stronger than the current crate, whose long-lived chip key "signs whatever it is given". iPhone: [App Attest][appattest] puts a counter into every signature; the lock names key and counter value. According to [published reverse engineering][rev] that counter sits in the system's keychain, not in the Secure Enclave. So it stops a changed app, not a broken iOS. Neither has been tried on a phone here.

[single]: https://gitlab.e.foundation/e/os/android_frameworks_base/-/commit/892c82e0f284ef9add4faad9f4cec8cfa2cace42
[tag]: https://source.android.com/docs/security/features/keystore/attestation
[appattest]: https://developer.apple.com/documentation/devicecheck/validating-apps-that-connect-to-your-server
[rev]: https://github.com/Leeksov/ios-appattest-research

## 4. Three questions a clever thief asks

**"May I choose the shops?"** That was the hole in my first version. The payer named the list, and the payee guessed that one in five of those he heard might lie. A thief with three crooked shops in a town of fifty puts exactly these three and the victim on the list: four echoes of four, everything looks perfect, in every shop he visits. No percentage survives an enemy who picks the sample. Hence two rules:
1. *Circles are made by their members, not by payers.* A payer only chooses among circles the payee belongs to or has approved by hand.
2. *`s` is a number per circle*, set by people who know its members: 1 below 12 members, 2 from 12, 3 from 20 (proposal).

A false circle hurts only those who approve it. For a private person the app offers only circles of which he has met at least half: paid there, or been paid, on three different days.

**"May I pretend to be a shop?"** To the world, yes; it gains nothing. To a circle he must convince every member. The app lets a member sign only for a shop that he tapped in person and that his own radio heard on 20 of the last 30 business days. A box in a drawer passes the second test, so this is a price, not a proof. Then comes the bond. A thief who gets one shop into the circle is one of the `s`. In a circle of 12 without a deposit (8 echoes) he needs four before a second copy can be sold, and loses four bonds and four names for good. No office decides who is a shop, and so nobody can be bribed or forced to.

**"What do I learn by listening?"** Being heard is what makes a payment safe, so something is always heard.

| Who | Learns | Not |
|---|---|---|
| Shops of the circle in reach | part number, `c`, time, roughly where the call came from | payer (one-time key), payee (`c` is a hash), amount if the record holds it as a hash that only the payee gets opened |
| The chain, later | which circle, how many payments; amount and payee when the payee collects | payer, if locked from the private pool |
| The payee | the payer's one-time key for this part | the rest of the wallet |

Left over: neighbours can count each other's customers. Shops can hide that with worthless parts called at random; that costs chain space. Collecting into the private pool needs a proof that the amount is right (the same gap as S2 of the design check) and is not designed. Compared with today: the payer is no longer named, more people hear that something was paid. A note made out to a name is heard by nobody.

**What if the circle is out of reach?**

| Situation | What happens to the money |
|---|---|
| Buyer is elsewhere, everybody online | the circle's shops release it in seconds |
| Buyer knows he will leave | he passes it on to another circle or name before he goes |
| Buyer is elsewhere, offline | these parts cannot be spent there; the chip lock or parts for other circles can |
| Region dark, buyer online elsewhere | locked until the region is back; nobody can know whether he spent it. Not lost |
| Shops closed for good, region online | returns 10 days after `t1` |
| Night, too few shops open | names and chip only; a closing shop may hand its vote to a neighbour until morning (not designed) |

So a pocket must be spread before it is needed. How much that costs people is what section 7 measures.

## 5. Twelve designs, attacked

Every one was asked for the owner's case first: a note made on the spot, then copies in several offline shops.

| # | Design | What the attack found | Verdict |
|---|---|---|---|
| 1 | Bigger deposit, any shop (today's rule, 3 or 5 times) | Copies are not limited (Claim 1). Copying breaks even at 4 or 6 victims. **With the thief's own false names asking for compensation it breaks even at 2 or 4 and pays from 3 or 5**: the existing simulator, on the real ledger rules, shows +82 with a chip at 3 victims, +18 without at 5 (30 false names); same in `tests/law.rs` | dead alone |
| 2 | Time limits, half-life | A gang shows the note in 100 shops in the same minute. In a blackout the honest user's own notes die after 30 minutes | dead alone |
| 3 | Chip only (as the digital euro) | Stops everybody without a broken chip. One break sells without limit and looks real | survives, small amounts |
| 4 | Self-naming, flags, gossip | Names the thief after the goods are gone; he sleeps for a year, then strikes once. A jammer stops the flags | survives as evidence only |
| 5 | Shout and listen: silence means "no copy" | Any jammer makes silence. Copies again without limit | dead; "silence is never a yes" |
| 6 | Island, 5 of 7, falling back to a deposit | Sound with 5 echoes. With 3 or 4 it falls back to design 1, and jamming forces that. A stranger cannot tell who holds the seven seats | survives, as one case of the law |
| 7 | Split the deposit: each shop may take 1/n of it, alone | Never a loss, but 20 shops means 5% each. The same as single names, which also need no deposit | survives as single names |
| 8 | Note made out to one shop or person | Nothing to attack: the only victim is the one who remembers. Useless elsewhere | survives |
| 9 | Echo law | First version fell twice: codes can be denied, and a payer who picks the list picks the liars (sections 2 and 4). Now it falls only if more of the payee's *own* echoes lie than his circle allows for | **survives, the core** |
| 10 | Flags from outside: satellite, radio station, LoRa | Too late for a note made ten minutes ago | survives for lists, roots, bad chips |
| 11 | Insurance pays all victims | Colluding shops invent victims and empty the pool | dead, except up to what a shop has itself paid in |
| 12 | Coin with a chip, handed over by hand | Moves the thing itself, so any number of hops. A broken coin can be cloned into fake bodies | survives as optional hardware, low values |

**The combination:** 9 at the centre, with 8 as its smallest list and 6 and 7 as other cases of the same formula; 3 as second lock for strangers in silence; 10 to deliver lists and bad-chip notices; 12 for people without a phone.

**One-way flags to phones without internet (10). [D]** The witnesses sign with keys released later by schedule, as [Galileo does for its time signal][osnma]: 16 bytes per witness, only hashes, so safe against quantum computers. Five of seven witnesses and twenty 8-byte entries need 240 bytes. That fits one LoRa packet pair, a printed QR code, or about 20 seconds of sound from an ordinary radio into a phone's microphone at 100 bit/s. It needs a clock right to half a minute. Not built.

**Satellites narrow the problem.** [S] Since 2025 phones reach satellites directly, and other people's apps may use this on iOS 26 with a [declared entitlement][kddi] and a supporting operator. An order is 2.5 KB. Whoever has sky and such a plan is online, and gets `Final`.

[osnma]: https://www.euspa.europa.eu/galileo-osnma
[kddi]: https://tech-note.kddi.com/n/n735d44b20262?hl=en&gs=64a7261a03bdaa3dd099f3b541fb4592

## 6. Six attackers against the combination

| Attacker | Gets | Pays | Who loses |
|---|---|---|---|
| Thief with copies, any number, gang, false names | `Covered` or named: at best minus one note. Without a deposit: 0 | the deposit and everything left in the lock | nobody |
| Colluding shops | Nothing while at most `s` of a victim's own echoes lie. If all echoes he counts are crooked: one copy per victim, without limit | each liar: his bond and his name, by two of his own signatures | the victims, paid from the liars' bonds as far as these reach |
| Broken chip | Only `Chip` payments: strangers reached before the notice, times the limit, minus the deposit | see below | shops, up to the limit each |
| Cloned or changed app | nothing | | nobody |
| Jammer | nothing; he stops `Covered` where he stands | his equipment | sellers lose sales; names and chip go on |
| Restored backup | thief: nothing. Honest owner: safe if he asks first | | nobody |

**What a chip is worth breaking. [S]** Attestation keys of Android phones leak and are traded, and are [revoked in days to weeks][leak]. So only chains from Google's remote provisioning should count, and the certificate's own count of [certificates issued in 30 days][tag] should be read. StrongBox was present in [8.7% of premium, 7.2% of medium and 0.2% of cheap phones][cct] in 2024, so "a common Android" means the main chip's protected area, not a separate chip. For iPhones since the XS there was [no public break-in for iOS 26 and 27][jb] in October 2026, and Apple [pays up to 2 million dollars][bounty] for the worst kind. A certified Infineon chip gave up its key after [minutes of contact][eucleak].

**A limit with a price tag. [O]** The chain posts a reward for the first who shows two signatures of one single-use key, per phone family. If it stands unclaimed, nobody who could break that family found the reward worth taking. The `Chip` limit is the reward divided by the number of strangers a gang can reach before a notice (measured in section 7). A claimed reward sets that family's limit to zero by itself. This is evidence, not proof: a thief may steal first.

**Who pays for a broken chip.** First the deposit, then the liars' bonds, then the pool, but to a shop never more than its own contributions of the last year, so invented victims earn nothing. The rest is the shop's loss, shown before it says yes.

[leak]: https://a-sit-plus.github.io/warden-supreme/technical/android/leakedkeys
[cct]: https://arxiv.org/html/2601.11745
[jb]: https://www.applefirmwares.com/blog/ios-jailbreak-status
[bounty]: https://www.macrumors.com/2025/10/10/apple-bug-bounty-program-overhauled/
[eucleak]: https://ninjalab.io/eucleak/

## 7. Experiment

**Kill criteria, written before the first run.** The design is dead, or has to be cut to what survives, if in any run:
- K1. a payee who followed the law, with no more liars among his echoes than he allowed for, is not paid in full;
- K2. a thief ends with a gain from `Covered` or named payments;
- K3. an honest payer loses money or is convicted, restored phones included;
- K4. fewer honest payments go through than: village 70%, market day 90%, city blackout 60% (of attempts in shops that take BHRAM; `Covered`, named or `Chip`; the equipment is named with each figure);
- K5. it does worse than today's rules for people of the same means over the whole event;
- K6. people with a pocket of 20 fall more than 10 points behind people with 200;
- K7. the median user has to lock more than twice what he spends.

Results: not run yet.
