# Money without internet: the echo note (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion, [U] could not be read. Web pages were read through a summarising fetcher; DECaMeL from the PDF the owner supplied. Working name; no trademark check (a crypto project called Echo Protocol exists).
Status: design, proofs on paper, settlement rule and three simulated places (crate `offline-lab`). Not built into the offline, island or self-naming crates, not tried on a phone. Three workers attacked it so far: its two authors, who broke it five times, and the worker of `bhram-offline`, who broke it once.

## 1. One page

Anna pays Ben by phone. There is no internet. The danger is not false money. It is copied money: Anna's phone can hand the same note to Ben now and to Cara an hour later. Both copies are perfect, and Ben cannot see Cara.

There are three ways out, and section 2 shows that there is no fourth:
1. **Somebody near Ben remembers.** A village.
2. **The note was made out to Ben from the start.** A name.
3. **Anna's phone has a chip that can sign only once.** A chip.

**The village remembers.** Twelve shops form a circle: they know each other and sign that they will remember for each other. When Anna pays Ben, Ben's phone calls out: "Note 817 is being paid to me." Every shop that hears it looks in its book. Not there: it writes the line down for ever and calls back "heard". That is an echo. Already there: it calls back the older payment, and Anna is caught.

How many echoes does Ben need? More than half of the twelve. Each shop echoes a note only once, so nobody else can ever hold more than half as well. Ben asks for more, in case somebody lies: eight of twelve in a village, ten where all twelve are easy to hear. This needs no chip, no deposit and no trust in Anna. Copying her phone, breaking her chip or restoring an old backup changes nothing, because nobody asked her phone to be honest. The memory is in the village.

**What if a shop lies** and echoes both Ben and Cara? An echo given twice counts for neither. Then whoever has the most echoes left is paid.

**What if Anna brings her own false shops?** A circle lets nobody in without the word of all its members. Where many shops are near, the chain draws the twelve by lot, so Anna cannot choose where hers sit. And Ben also asks his own circle, so that somebody he knows remembers, too.

**What if Anna's circle is in the next street, and Ben does not know those shops?** They have put down money that stands behind their word, a fixed part of it for each circle around them. Ben's own circle writes down how much of that part is used. If those shops lied, Ben is paid from the liars' money.

**What if somebody jams the radio?** Ben hears nothing, and silence is never a yes. He can still take a note that was made out to him, or a small amount from a phone with a chip.

**What if Anna loses her phone?** Her notes are remembered by the village. New phone, same 24 words, same money.

**What stays impossible:** two strangers alone in a desert, no name on the note, no chip. No program can help them. That is proved, not a missing feature.

## 2. The law and its proofs

A note is locked on the chain for one circle of shops, or for one name.
- `n`: shops in the circle. A shop here is any device with a key: a till, a friend's phone. A name is a circle of one, good only in the hands of the one who is named.
- `D`: a deposit, counted in notes. Locked are `D + 1` notes: **the note itself and the deposit.**
- `m`: copies the chain pays in full. **It counts the note itself: without a deposit `m = 1`.** With one, a locked note is always lost once two payments are proven, so that a copier is poorer and not just even: `m = D`. (If nothing shall be burned, `m = D + 1`.)
- `a`: shops of the circle whose echo of this very payment the payee holds, his own included if he is in the circle.
- `s`: how many of the others may be liars. A liar echoes two payments of one note, or denies his echo. A shop that lost its book counts as one. `s` is fixed per circle, never a share of what was heard (section 4).

**Assumptions for everything here.** (A1) The chain is safe and comes back at some time. (A2) Signatures cannot be forged and hashes do not collide. (A3) An honest shop writes before it echoes and echoes one payment per note, for ever. (A4) The payment reaches the chain before the note is closed (section 3 says who brings it and what happens to a dark region). **Not assumed:** anything about the payer, his phone, chip, backups or helpers, about other payees, about radio, or about shops the payee did not hear.

**Claim 1, silence. [D]** Take any protocol in which an honest payer can pay an honest payee while the two hear nobody else, and in which the payer's device can be copied. Then `k` payees who cannot hear each other can be made to accept the same note, for every `k`. To make them whole somebody must have set aside `k` times its value.
*Proof.* Start `k` copies of the payer's device, one per payee. Each payee sees exactly what he would see from an honest payer, so he accepts. Money paid out must come from somewhere. ∎
Ways out, and only these: the device cannot be copied (chip, or quantum money), the payees hear something in common (echoes), or the note names who may accept. [S] The digital euro's critics reach the same wall through the CAP theorem ([Grothoff and others][revisited]).

**Claim 2, the echo law. [D]** A payee who holds `a` signed echoes, at most `s` of them from liars, is paid in full if

    a · (m + 1)  >  n + m · s          without a deposit:   2a > n + s

whatever the payer, the other payees and all shops he did not hear do.
*Settlement rule.* An echo counts for a payment only if its shop echoed no other payment of that note. Payments are ranked by counted echoes. The first `m` are paid in full.
*Proof.* Our payee keeps at least `a - s` counted echoes. Take a rival ranked at or above him. Its counted echoes come from shops outside his `a` shops: a shop that echoed both counts for neither. Counted echoes of different rivals do not overlap. So the rivals together hold at most `n - a`, and each holds at least `a - s`. Their number is at most `(n - a)/(a - s)`, which the law makes smaller than `m`. He is among the first `m`. ∎
There is no limit on liars in the rest of the circle.

**Claim 2b, short codes. [D]** On slow radio an echo may be a 16-byte code under a key the two shops share. The payee cannot show a code to anybody, so a liar can deny it and give his echo to a rival. If `y` of the `a` echoes are codes, the law is `a · (m + 1) > n + m · s + min(s, y)`.
*Proof.* As above, but up to `min(s, y)` of his own shops may now count for rivals. ∎ My first version said codes change nothing. The worker of `bhram-offline` broke it: 7 shops, no deposit, 5 codes, 2 liars, paid nothing. With codes he needs 6.

**Claim 3, nobody can do better. [D]** Take any protocol that lets a payee accept whenever `a` of the `n` shops answer, against a payer whose device can be copied and `s` lying shops. Then `floor((n - s)/(a - s))` payees can be made to accept one note. So the deposit cannot be smaller, or the echoes fewer, than Claim 2 says.
*Proof.* Split the honest shops into groups of `a - s` that cannot hear each other. Put one payee in each group. The `s` liars and a fresh copy of the payer talk to each group as if it were the first. Every payee hears `a` shops and sees an honest run, so he accepts. The locked money must cover `floor((n - s)/(a - s))` notes, and Claim 2's condition is exactly that this is at most `m`. ∎

**Claim 4, copying never pays. [D]** If every shop that sells follows the law with a correct `s`, a thief ends at best even without a deposit, and at least one note poorer with one, for any number of copies, helpers and false names.
*Proof.* Honest acceptors number `g ≤ m` and are paid first. Goods are worth `g`, false names draw at most `m - g`, and `m + 1` notes were locked (without a deposit: one note, `m = 1`). ∎

**Claim 5, backups are harmless. [D]** Claims 2 to 4 hold even if the payer's keys are public. So a wallet may keep offline money in its ordinary backup, provided a restored phone first asks the shops what they know (section 3).

**Claim 6, a jammer cannot steal. [D]** Losing messages only makes `a` smaller, and the law is monotone in `a`. ∎

**Claim 7, strangers' circles. [D]** Behind the notes of circle A stand `2a - n` of its bonds (four of twelve), split on the chain into fixed parts, some for each partner circle B. A shop of B takes a note of A only if (i) it holds `a` *signed* echoes of A with `2a > n + s`, and (ii) B echoes, by the same law, that this shop uses certain of these parts. Then the shop is paid in full if at most `s` of the B shops it heard lie, **whatever the shops of A do, even if all are crooks. Only proven liars pay.**
*Proof.* Say A's note does not pay him. Then a rival has at least as many counted echoes as he, and they come from the `n - a` shops outside his `a`. So his own count fell to `n - a` or less: at least `2a - n` of the shops that signed for him signed for somebody else as well. The chain holds both signatures, because that is why these echoes do not count. The bonds of these liars are forfeit, and they cover all of A's parts together. By Claim 2 for B, he is the only one who holds his parts. ∎ My first version let the whole circle answer for its liars. Then four crooks among twelve could make two payments look covered to two friends, and draw the bonds of the eight honest shops (test `crooks_inside_cannot_reach_honest_bonds`).

**Claim 8, passing on. [D]** With `m = 1` a part can be paid on from hand to hand inside a circle: at each step the order with the most counted echoes is the real one. A covered holder who has not passed it on owns it, if no more than the circle's `s` shops lie in all. *Reason:* at each step Claim 2 leaves one winner. Tested, not written out as a full proof.

**Claims 9 to 11 answer: what if more shops lie than the circle allowed for?** They were added after planted shops broke the version before (section 7).

**Claim 9, any number of liars. [D]** Payees are members of the circle, each holds `a` *signed* echoes, `2a > n`. Say `p` shops echo everybody. Then at most `k(p)` payees of one note exist: `floor((n - p)/(a - p))` for `p < a`, and `n - p` for `p >= a`. If the notes locked for the circle at one time are worth at most

    L = B · min over p of  p / (k(p) - 1)          (B: bond of one shop, set aside for this)

then every such payee is paid in full, from the note or from the bonds of the proven liars, **whatever number of the other shops lie**, and the crooks together do not gain.
*Settlement.* A payment has a claim if it shows `a` signed echoes and the payee himself echoed no other payment of that note. The claim with most echoes given once gets the note, the others the bonds of all shops that echoed twice.
*Proof.* Let `p` count the shops that echoed a note twice; all others echoed it once, crooks among them included. Each claim needs `a - p` of those for itself, and at least one, the payee. So there are at most `k(p)` claims, all but one on the bonds. For note `i`, `k(p_i) - 1 <= p_i · B / L`. Summed over all notes, the bonds owe at most the largest `p_i` times `B`, and at least that many bonds are forfeit. The chain pays out no more than the note and those bonds, all of it the crooks' money, so what honest payees sold is what the crooks lost. ∎
*It cannot be cheaper:* with a tenth more locked, somebody is short in every circle from 3 to 16 (test `a_tenth_more_and_somebody_is_short`); by Claim 3 this is so for every protocol that accepts with `a` echoes.

| Circle of 12, echoes asked for | 7 | 8 | 9 | 10 | 11 | 12 |
|---|---|---|---|---|---|---|
| Safe to lock, in bonds of one shop | 1.2 | 1.75 | 2.67 | 4.5 | 10 | no limit |

So trust has a price that can be read from a table. With bonds of 100 and 8 echoes only 175 BHRAM per circle are safe against *any* number of liars; above that the payee relies on fewer than four crooks among twelve. Larger locks can ask for more echoes. Notes above the limit must be marked, or their claims would eat the bonds of the others.

**Claim 10, shops outside the circle. [D]** For them there is no bound in Claim 9: once the liars alone reach `a`, they can satisfy every shop in the city, because nobody honest is asked. Remedy: **a shop outside also asks its own circle, which writes the note down by the same law.** Then one note reaches at most one honest shop per circle in which no more than `s` lie, even if the note's circle consists of crooks only.
*Proof.* Claim 2 with `m = 1` for the shop's own circle. ∎ A shop without neighbours is a circle of one, so each lonely farm still counts as one.

**Claim 11, a circle drawn by lot. [D]** Let the chain draw the twelve from `N` neighbouring shops, after registration has closed, one draw for everybody, say every month. A thief with `b` of the `N` shops cannot choose where his shops sit. Chance per draw that he has

| His shops | 4 of 12: a second copy, covered by Claim 9 | 8 of 12: one copy per circle outside |
|---|---|---|
| 4 of 36 | 0.8% | 0 |
| 7 of 36 | 15% | 0 |
| 12 of 36 | 64% | 0.5% |
| 10 of 100 | 1.7% | 0.00001% |
| 20 of 100 | 19% | 0.02% |
| 33 of 100 | 61% | 1.2% |

(exact; checked against 200,000 draws for one case.) The draw comes again, so a patient thief waits. What he may expect per draw is that chance times the money he can lock times the circles he can reach; the limit on one circle's locks must keep this below his bonds. Needs a random number nobody can steer; the ledger has to provide it. Drawing committees by lot is a known technique; the use here is not claimed as new.

**How many echoes to ask for.** A copy needs `2a - 12` liars in the circle: 4 with 8 echoes, 6 with 9, **8 with 10**. With 8 echoes this is the weak spot: in the simulated city about 8,000 BHRAM are locked per circle (1,000 people, about 72 each, nine circles), but bonds of 100 make only 175 safe. A thief with 7 of 36 shops gets his four in 15% of the draws, may then double what he has locked, up to those thousands, and loses 400. With 10 echoes 7 shops can never do it, 12 of 36 in 0.5% of the draws, 10 of 100 practically never. **So drawn circles should ask for 10.** What that costs honest people is in section 7. To free unspent money, `3 + t` shops must then deny a payment if `t` of them may lie.

**Echoes needed, the payee's own included** (computed by `tests/law.rs`)

| Circle | Liars allowed | **No deposit (`m = 1`)** | Deposit 3 (`m = 3`) | Deposit 5 (`m = 5`) |
|---|---|---|---|---|
| 1: a name | none | **1: himself, in total silence** | 1 | 1 |
| 5 shops | 1 | **4** | 3 | 1 |
| 7 shops | 1 / 2 | **5 / 5** (the known "5 of 7") | 3 / 4 | 3 / 3 |
| 12 shops | 1 / 2 | **7 / 8** | 4 / 5 | 3 / 4 |
| 20 shops | 1 / 2 | **11 / 12** | 6 / 7 | 5 / 6 |
| 60 shops | 1 / 2 | **31 / 32** | 16 / 17 | 11 / 12 |

The deposit columns looked like the invention. The experiment showed that they are nearly useless in practice and dangerous with liars (section 7). **The design uses no deposit.**

**Tested on the settlement rule itself** (`tests/settle.rs`): every possible behaviour of circles of up to 5 shops with 3 to 4 payments, with signatures (1.0 million cases) and with codes (2.2 million), and 200,000 larger circles by chance. No careful payee was short, no thief did better than Claim 4 allows, no money appeared. Where the law fails, a losing payee was constructed for every circle up to 12. With the settlement rule damaged on purpose the tests fail. Claim 8: 20,000 random journeys with cheats and up to `s` liars, no covered holder lost (`tests/people.rs`).

**What is not new.** The bound on split histories is in [Zeno (2009)][zeno] and [ZLB][zlb], both for servers. Shops that vouch, and bonds split into fixed shares per merchant, are in [Snappy (2020)][snappy], for shops with permanent internet. Spending a fraction of a balance with fewer validators is [Bazzi and Tucci-Piergiovanni (2023)][frac]. Dividing rights among replicas is the [escrow method][escrow]. Without a deposit the law is the classic Byzantine majority. **What I did not find elsewhere** (not proof that it does not exist): settling by echoes given only once, which makes the guarantee independent of liars the payee did not hear; names, circles and strangers' circles as one rule; and its use for cash between disconnected shops.

[revisited]: https://arxiv.org/pdf/2601.18644
[zeno]: https://www.usenix.org/legacy/events/nsdi09/tech/full_papers/singh/singh_html/index.html
[zlb]: https://arxiv.org/pdf/2007.10541
[snappy]: https://arxiv.org/pdf/2001.01278
[frac]: https://arxiv.org/html/2405.05645
[escrow]: https://arxiv.org/pdf/1503.09052

## 3. The protocol

One kind of note with two locks. The first is the circle or the name. The second, optional, is the payer's chip.

**Form a circle, online.** Up to 12 members sign one roster together: all keys, `s`, a coarse region, and the partner circles. A new member needs every member's signature. Each puts up a bond. Nobody else is asked, and nobody can add himself.

**Draw, online, every month (proposal), where 24 or more shops are near.** The register of the neighbourhood closes, then the chain draws twelve of its shops. New notes are locked for them. The circles that shops formed themselves stay: as each shop's own memory (Claim 10).

**Lock, online, minutes to months before.** One chain record per part (1, 2, 5, 10, 20 ...): circle, or a hidden name (hash of a key and a random number); the money; the payer's key as a hash; last day to pay `t1`. The money can come from the private pool, so the record names nobody. Every device keeps one 32-byte root per epoch for all locks; the payer keeps a path of about 1 KB to it.

**Pay, offline.**
1. The payee shows `c`, a hash of his key and 32 fresh random bytes, and the amount.
2. The payer picks parts, signs the order (parts, `c`, valid 2 minutes), writes it down and sends it with the path.
3. The payee checks circle, record and signature, writes, and calls the order out. Any carrier will do: Wi-Fi, Bluetooth, a LoRa stick, QR shown to a neighbour, a child running next door.
4. Each shop of the circle checks the order and its book. Free: it writes, then echoes `(parts, c)`. Taken: it answers with the older order. A payee outside the note's circle has his own circle write the note down as well.
5. The payee counts. The law holds: both screens say `Covered`. An older order comes back: `Copy`, and the two orders are the proof.

**Settle.** Whichever shop comes online first posts its book since last time: about 40 bytes a line and one signature for all. That settles everybody it heard, also a payee whose phone has died. A payee adds signed echoes of shops that stay silent or deny. A shop caught with two echoes for one note loses its bond. Payments that pass the law with the circle's `s` are paid at once, the others at closing by rank.

**Close.** Unspent parts return when `n - a0 + 1 + s` shops have said "not echoed by me, and never will be" (`a0 = floor(n/2) + 1`): then no unseen payment can satisfy the law. On ordinary days the shops are online and answer within seconds, so locked money comes back when it is wanted. If shops stay silent it returns 10 days after `t1`. **These days count only while the region is in touch:** at least half of its shops of the week before were online that day. A region that is dark for a month loses nothing. Hard end: 400 days.

**Undo.** The payee signs "void" and the shops free the parts.
**Go on spending.** A covered payee may pay on with the part (Claim 8), also to a partner circle or a name. So money circulates during a long blackout.
**Restored phone.** It first asks the shops what they know, and uses an old part only after `n - a0 + 1 + s` of them say "free". Otherwise it waits for the internet.

**What the payee's screen says**

| Status | Rests on | Limit |
|---|---|---|
| `Final` | the chain | none |
| `Covered` | the law | none; for strangers' circles what their bonds set aside |
| `Chip` | the payer's chip signs once, see below | small, section 6 |
| `Own risk` | nothing; off by default | the shop's choice |
| `Refused` | | |

**The chip lock, today. [S]** Android: a key made with [`setMaxUsageCount(1)`][single] can be used once and is then deleted, and the limit is part of the key's [attestation][tag] (tag 405) and enforced in the secure hardware where the phone reports `FEATURE_KEYSTORE_SINGLE_USE_KEY`. One such key per part. A changed app or a rooted phone cannot get a second signature. This is stronger than the current crate, whose long-lived chip key "signs whatever it is given". How many phones support it is not known. iPhone: [App Attest][appattest] puts a counter into every signature; the lock names key and counter value. According to [published reverse engineering][rev] that counter sits in the system's keychain, not in the Secure Enclave. So it stops a changed app, not a broken iOS.

[single]: https://gitlab.e.foundation/e/os/android_frameworks_base/-/commit/892c82e0f284ef9add4faad9f4cec8cfa2cace42
[tag]: https://source.android.com/docs/security/features/keystore/attestation
[appattest]: https://developer.apple.com/documentation/devicecheck/validating-apps-that-connect-to-your-server
[rev]: https://github.com/Leeksov/ios-appattest-research

## 4. Four questions a clever thief asks

**"May I choose the shops?"** That was the hole in my first version. The payer named the list, and the payee guessed that one in five of those he heard might lie. A thief with three crooked shops in a town of fifty puts exactly these three and the victim on the list: four echoes of four, everything looks perfect, in every shop he visits (test `a_thief_who_picks_the_list_picks_the_liars`). No percentage survives an enemy who picks the sample. Hence two rules:
1. *Circles are made by their members or drawn by lot, not by payers.* A payer only chooses among circles the payee belongs to, has approved by hand, or whose bonds stand behind the note (Claim 7).
2. *`s` is a number per circle*, set by people who know its members: 1 below 12 members, 2 from 12 (proposal).

A false circle hurts only those who approve it. For a private person the app offers only circles of which he has met at least half: paid there, or been paid, on three different days.

**"May I pretend to be a shop?"** To the world, yes; it gains nothing. To a circle he must convince every member. The app lets a member sign only for a shop that he tapped in person and that his own radio heard on 20 of the last 30 business days. A box in a drawer passes the second test, so this is a price, not a proof. Then comes the bond. A thief who gets one shop into the circle is one of the `s`. In a circle of 12 he needs four before a second copy can be sold if 8 echoes are asked for, eight if 10 are, and loses as many bonds and names for good. No office decides who is a shop, so nobody can be bribed or forced to.

**"May I plant more than that?"** This broke the version before. A thief with 8 of the 12 shops of the market's circle sold one note to all 88 other stalls, and in the city to 287 shops: they took the circle's notes only because they heard it well. Three rules came out of it: ask your own circle too (Claim 10); never take notes of a stranger's circle with fewer than five shops (two crooks *are* a circle of two); and where more than twelve shops are in reach, the twelve are drawn by lot (Claim 11).

**"What do I learn by listening?"** Being heard is what makes a payment safe, so something is always heard.

| Who | Learns | Not |
|---|---|---|
| Shops of the circle in reach | part number, `c`, time, roughly where the call came from | payer (one-time key), payee (`c` is a hash), amount if the record holds it as a hash that only the payee gets opened |
| The chain, later | which circle, how many payments; amount and payee when the payee collects | payer, if locked from the private pool |
| The payee | the payer's one-time key for this part | the rest of the wallet |

Left over: neighbours can count each other's customers. Shops can hide that with worthless parts called at random; that costs chain space. Collecting into the private pool needs a proof that the amount is right (the same gap as S2 of the design check) and is not designed. Compared with today: the payer is no longer named, more people hear that something was paid. A note made out to a name is heard by nobody.

**"What if the circle is out of reach?"**

| Situation | What happens to the money |
|---|---|
| Buyer is elsewhere, everybody online | the circle's shops release it in seconds |
| Buyer is in a partner circle that can reach his | he pays there, up to what the bonds set aside |
| Buyer knows he will leave | he passes it on to another circle or name before he goes |
| Buyer is elsewhere, offline | these parts cannot be spent there; the chip lock or parts for other circles can |
| Region dark, buyer online elsewhere | locked until the region is back; nobody can know whether he spent it. Not lost |
| Shops closed for good, region online | returns 10 days after `t1` |
| Night, too few shops open | names and chip only; a closing shop may hand its vote to a neighbour until morning (not designed) |

## 5. Twelve designs, attacked

Every one was asked for the owner's case first: a note made on the spot, then copies in several offline shops.

| # | Design | What the attack found | Verdict |
|---|---|---|---|
| 1 | Bigger deposit, any shop (today's rule, 3 or 5 times) | Copies are not limited (Claim 1). Copying breaks even at 4 or 6 victims. **With the thief's own false names asking for compensation it breaks even at 2 or 4 and pays from 3 or 5**: the existing simulator, on the real ledger rules, shows +82 with a chip at 3 victims, +18 without at 5 (30 false names); same in `tests/law.rs` | dead |
| 2 | Time limits, half-life | A gang shows the note in 100 shops in the same minute. In a blackout the honest user's own notes die after 30 minutes | dead |
| 3 | Chip only (as the digital euro) | Stops everybody without a broken chip. One break sells without limit and looks real | survives, small amounts |
| 4 | Self-naming, flags, gossip | Names the thief after the goods are gone; he sleeps for a year, then strikes once. A jammer stops the flags | survives as evidence only |
| 5 | Shout and listen: silence means "no copy" | Any jammer makes silence. Copies again without limit | dead; "silence is never a yes" |
| 6 | Island, 5 of 7, falling back to a deposit | Sound with 5 echoes. With 3 or 4 it falls back to design 1, and jamming forces that. A stranger cannot tell who holds the seven seats | survives, as one case of the law |
| 7 | Split the deposit: each shop may take 1/n of it, alone | Never a loss, but 20 shops means 5% each. The same as single names, which also need no deposit | survives as single names |
| 8 | Note made out to one shop or person | Nothing to attack: the only victim is the one who remembers. Useless elsewhere | survives |
| 9 | Echo law | Planted shops broke the third version (Claims 9 to 11 are the answer). First version fell twice: codes can be denied, and a payer who picks the list picks the liars. Then the experiment removed its deposit half. What is left falls only if more of the payee's *own* echoes lie than his circle allows for | **survives, the core** |
| 10 | Flags from outside: satellite, radio station, LoRa | Too late for a note made ten minutes ago | survives for rosters, roots, bad chips |
| 11 | Insurance pays all victims | Colluding shops invent victims and empty the pool | dead, except up to what a shop has itself paid in |
| 12 | Coin with a chip, handed over by hand | Moves the thing itself, so any number of hops. A broken coin can be cloned into fake bodies | survives as optional hardware, low values |

**The combination:** 9 at the centre, with 8 as its smallest circle and 6 and 7 as other cases; 3 as second lock for strangers in silence; 10 to deliver rosters and bad-chip notices; 12 for people without a phone.

**One-way news to phones without internet (10). [D]** The witnesses sign with keys released later by schedule, as [Galileo does for its time signal][osnma]: about 26 bytes per witness (a short tag now, the key for the last one), only hashes, so safe against quantum computers. Five of seven witnesses and twenty 8-byte entries need 290 bytes. That fits a few LoRa packets, a printed QR code, or about 25 seconds of sound from an ordinary radio into a phone's microphone at 100 bit/s. It needs a clock right to half a minute. Not built.

**Satellites narrow the problem. [S]** Phones now reach satellites directly, and other people's apps may use this on iOS 26 with a [declared entitlement][kddi] and a supporting operator. An order is a few kilobytes. Whoever has sky and such a plan is online, and gets `Final`.

[osnma]: https://www.euspa.europa.eu/galileo-osnma
[kddi]: https://tech-note.kddi.com/n/n735d44b20262?hl=en&gs=64a7261a03bdaa3dd099f3b541fb4592

## 6. Six attackers against the combination

"Notes" below: gain counted in the value of one note. Simulated figures: 40 raids each, details in section 7.

| Attacker | Gets | Pays | Who loses |
|---|---|---|---|
| Thief with copies, any number, gang, false names | `Covered` or named: 0. Under today's rule a gang of ten gains 22 notes per note in a jammed market, 40 in a silent city | his note, and a fine if the owner wants one | nobody |
| Colluding or planted shops | Nothing while at most `s` of a victim's own echoes lie. With enough crooks for a copy (section 2): in a drawn circle with 10 echoes nothing in 120 raids per place with a quarter or a third of all shops planted. With 8 echoes and a third planted: at most 31 copies of one note in the city | each liar: his bond and his name, by two of his own signatures | the victims, beyond what the bonds pay |
| A whole circle of crooks | what stands behind its notes: 345 BHRAM at most in the simulation | its bonds, 1,200 | nobody in other circles; those who approved it by hand |
| Broken chip | Only `Chip` payments. Where shops hear each other: 1 to 3 per note. In silence: 5 to 13 shops for one thief in a day, 11 to 73 for ten, up to 200 for fifty | see below | shops, up to the limit each has set |
| Cloned or changed app | nothing | | nobody |
| Jammer | nothing; he stops `Covered` where he stands. 38 to 61% of payments still went through by name and chip in village and market, 35% in the city | his equipment | sellers lose sales |
| Restored backup | thief: nothing. Honest owner: safe if he asks first | | nobody |

**What a chip is worth breaking. [S]** Attestation keys of Android phones leak and are traded, and are said to be [revoked within days to weeks][leak]. So only chains from Google's remote provisioning should count, and the certificate's own count of [certificates issued in 30 days][tag] should be read. StrongBox was present in [8.7% of premium, 7.2% of medium and 0.2% of cheap phones][cct] in 2024, so "a common Android" means the main chip's protected area, not a separate chip. For iPhones since the XS there was [no public break-in for iOS 26 and 27][jb] in October 2026, and Apple [pays up to 2 million dollars][bounty] for the worst kind. A certified Infineon chip gave up its key after [a few minutes of measurements][eucleak].

**A limit with a price tag. [O]** `Chip` payments: 25 at once, and each shop caps what it takes this way in one dark day (proposal 100). So a break earns at most 100 times the shops reached. The chain posts a reward for the first who shows two signatures of one single-use key, per phone family: 200 shops times 100 gives 20,000 BHRAM. If it stands unclaimed, nobody who could break that family found it worth taking. The app sets the cap to the reward divided by the measured reach, and a claimed reward sets that family to zero by itself. This is evidence, not proof: a thief may steal first and claim later.

**Who pays for a broken chip.** The pool pays the reward. To a shop it never pays more than that shop's own contributions of the last year, so invented victims earn nothing. The rest is the shop's loss, shown before it says yes.

[leak]: https://a-sit-plus.github.io/warden-supreme/technical/android/leakedkeys
[cct]: https://arxiv.org/html/2601.11745
[jb]: https://www.applefirmwares.com/blog/ios-jailbreak-status
[bounty]: https://www.macrumors.com/2025/10/10/apple-bug-bounty-program-overhauled/
[eucleak]: https://ninjalab.io/eucleak/

## 7. Experiment

**Kill criteria, written before the first run** (commit 3b1b945, unchanged). The design is dead, or has to be cut to what survives, if in any run:
- K1. a payee who followed the law, with no more liars among his echoes than he allowed for, is not paid in full;
- K2. a thief ends with a gain from `Covered` or named payments;
- K3. an honest payer loses money or is convicted, restored phones included;
- K4. fewer honest payments go through than: village 70%, market day 90%, city blackout 60% (of attempts in shops that take BHRAM; `Covered`, named or `Chip`; the equipment is named with each figure);
- K5. it does worse than today's rules for people of the same means over the whole event;
- K6. people with a pocket of 20 fall more than 10 points behind people with 200;
- K7. the median user has to lock more than twice what he spends.

**The places. [O]** Village: 12 shops, seven around a square, five up to 900 m out, 250 people, 8 hours. Market: 100 stalls on 100 by 100 m, 1,000 visitors, one circle of 12 stalls that all know. City: one square kilometre with 1,000 shops of which 10, 30 or 60% take part, 1,000 users, 12 hours. Three purchases a person; favourite shops follow the measured pattern of [real card data][krumme] (visits fall as 1, 1/2, 1/3 ...), and in market and city half of the purchases happen in shops the wallet did not expect. Shop batteries die after 6 to 24 hours. Pocket: twice the planned spending. Chip lock in 30, 60 and 90% of poor, middle and rich phones. **Radio reach is assumed, not measured:** Bluetooth certain to 25 m and gone at 60 m, Wi-Fi 50 and 120 m, LoRa 800 and 2,500 m (turned down in the city to 200 and 400 m).

**Honest payments that go through, percent** (8 runs each; "10 echoes" and LoRa without bonds: 6)

| Place | Equipment | First version | Partner circles, only liars pay | **Drawn circles, 8 echoes** | **Drawn, 10 echoes** | Today's rule | Today, if notes never aged |
|---|---|---|---|---|---|---|---|
| Village (no draw: 12 shops in all) | phones only | 76 | 77 | **77** | | 14 | 35 |
| | shops add Wi-Fi | 82 | 82 | **82** | | 14 | 35 |
| | shops add a LoRa stick | 100 | 100 | **100** | | 14 | 35 |
| Market | phones only | 100 | 100 | **100** | **100** | 14 | 35 |
| City, 10% of shops | phones only | 38 | 39 | **39** | | 10 | 35 |
| | Wi-Fi | 48 | 49 | **49** | | 10 | 35 |
| | LoRa, low power | 81 | 81 | **96** | | 11 | 35 |
| City, 30% | phones only | 38 | 39 | **40** | | 11 | 35 |
| | Wi-Fi | 58 | 78 | **96** | **89** | 11 | 35 |
| | LoRa, low power | 57 | 57 | **97** | **90** | 10 | 35 |
| City, 60% | phones only | 46 | 49 | **50** | | 11 | 35 |
| | Wi-Fi | 49 | 84 | **96** | | 10 | 35 |
| | LoRa, low power | 48 | 48 | **94** | | 11 | 35 |

*Correction.* An earlier state of this table said 91 and 95 for the city with Wi-Fi. These came from a run before the rule "only liars pay" (Claim 7), and were not measured again after it. The true figures of that version are 78 and 84. LoRa is counted without help from bonds, because it carries no signatures; the two LoRa figures of 90 with 10 echoes still had bonds, but almost nothing rests on them.

**Why the lot also helps honest people.** I had expected it to cost something. But now all 36 shops of a neighbourhood take the notes of one circle, not of three. So the buyer's money is for the wrong circle in 1% of cases, not in 20%.

**The thief: copies sold of one note, and his gain in notes** (mean, best raid). "Quiet": warnings do not get through.

| Place | Gang | Today, no chip | Today, chip broken | 5 of 7, else bond | Echo note |
|---|---|---|---|---|---|
| Village, quiet | 1 | 3.9, -0.3 (+0.9) | 4.8, +2.7 (+4.8) | 3.9, -0.4 (+1.0) | 1.0, **0** |
| Village, quiet | 10 | 11, +6.8 (+7.7) | 11, +8.8 (+9.7) | 11, +7.0 (+8.0) | 0.2, **0** |
| Market, warnings heard | 10 | 1, 0 | 1, 0 | 0, 0 | 0, **0** |
| Market, jammed | 10 | 26, +22 (+28) | 27, +24 (+30) | 26, +22 (+28) | 0, **0** |
| City 30%, Wi-Fi, warnings heard | 10 | 1.7, -0.7 (+0.9) | 2.7, +0.8 (+4.8) | 1.1, +0.1 (+6.0) | 0, **0** |
| City 30%, phones, quiet | 10 | 45, +40 (+44) | 73, +70 (+81) | 46, +41 (+44) | 0.8, **0** |
| City 30%, phones, quiet | 50 | 186, +181 (+197) | 201, +198 (+215) | 186, +182 (+197) | 0.2, **0** |

The gain of every other rule is per note, and a gang brings many notes.

**Planted shops** (gang of 10, one note, warnings lost, every victim hears all planted shops; copies sold on average, most in brackets; 40 raids; 60 in the last column)

| Place | Planted | Before | Own circle asked too | Drawn, 8 echoes | Drawn, 10 echoes, a third planted |
|---|---|---|---|---|---|
| Village, phones | 2 | 0.8 (10) | 0.4 (2) | no draw possible | |
| | 4 | 5.2 (10) | 2.5 (7) | | |
| | 8 | 6.1 (10) | 3.3 (7) | | |
| Market, phones | 4 | 0.1 (1) | 0 | 0 | |
| | 8 | **88 (88)** | 5.8 (9) | 0 | 0 (33 of 100) |
| City 30%, Wi-Fi | 4 | 0 | 0.1 (1) | 0 | |
| | 8 | **281 (287)** | 32 (39) | 0.03 (1) | 0 (12 of 36) |
| City 30%, phones | 8 | 8.7 (18) | 6.2 (13) | 0.8 (6) | not run |

"Before" and "own circle": the planted shops all sit in the note's circle. "Drawn": they are among 100 or 36 neighbours. In every raid the program compares what was sold with Claims 9 and 10 and stops if it is more. It never stopped.

**Verdict**

| | Result |
|---|---|
| K1 | Passed: no loss in any raid with up to `s` liars, nor in 3.2 million complete cases. With more liars than `s`, inside a circle and within the limit of Claim 9: no loss in 3.4 million complete cases and 60,000 larger ones |
| K2 | Passed with at most `s` liars. **Failed with 8 of 12 planted in the version before**, see above; drawn circles with 10 echoes repaired that in market and city. In a village with 4 or more planted shops it still fails |
| K3 | Passed. Of 18,000 old parts on restored phones 3,347 were paid again at once, none of them twice; the rest waited. Eight had been part of a payment that broke off unseen: with a fine, their owners could be fined |
| K4 | Village and market passed with phones only. **City failed with phones only** (39 to 50%), and with Wi-Fi in one shop out of ten (49%). Passed with Wi-Fi in three out of ten (96%, or 89% with 10 echoes) and with low LoRa everywhere (94 to 97%) |
| K5 | Passed everywhere |
| K6 | Passed, except in the city with phones only (9 to 10 points at 10% of shops, 11 before) |
| K7 | Passed at twice the spending. At 1.5 times the village falls to 67% |

**What failed on the way**
1. *The first version in the city: 38 to 58% with phones or Wi-Fi.* With Wi-Fi the shops heard enough echoes (99%), but 39% of the time the buyer's money was locked for the wrong circle. Remedy: partner circles with bonds behind them (Claim 7).
2. *The deposit.* With it the shop heard enough in up to 10 points more cases, and yet not one point more payments went through, because the deposit eats the pocket. With liars it is dangerous: in a circle of 12 without a deposit four liars gained nothing; with a deposit of 5 (4 echoes) the same four sold 83 copies in a market. **A deposit replaces hearing, not honesty.** Removed. So nobody needs the bond of 3 or 5 times.
3. *Single shops as homes for strangers.* My first rule let other shops take a note made out to one shop, on that shop's word alone. One liar sold 14 copies. Now a name is good only for the one named.
4. *A whole circle answering for its liars.* See Claim 7. Now only liars pay, so less stands behind a note, and the city loses some points against that version.
5. *Helpers in the street* (300 phones per square kilometre passing messages on) changed nothing measurable.
6. *Shops outside the circle.* They took the notes of every circle they heard well. Eight planted shops then sold without limit. Now Claims 10 and 11.
7. *My own test hid it.* The first table of planted shops compared with a bound for circles of twelve only; in the village with circles of two and three it was exceeded, and that led to the hole.
8. *LoRa cannot carry signatures* (about 2.5 KB each). It carries short codes, so it serves one's own and known circles, not strangers' ones; the table counts it that way.

**What moves the result** (drawn circles, 8 echoes, percent, 6 runs)

| Changed | Village, phones | Market, phones | City 30%, Wi-Fi |
|---|---|---|---|
| nothing | 77 | 100 | 96 |
| radio reach x 0.75 / x 0.5 | 70 / 66 | 100 / 100 | **65 / 40** |
| pocket x 1 / x 1.5 / x 3 | 46 / 67 / 84 | 83 / 100 / 100 | 73 / 92 / 96 |
| no phone has a chip lock | 61 | 100 | 93 |
| bond of a shop 50 / 300 instead of 100; none for strangers | 77 / 77 | 100 / 100 | 95 / 96; 94 |
| three times the people | 77 | 100 | 95 |
| 90% of purchases unexpected | 68 | 100 | 95 |
| one circle for 18 / 60 / 100 shops instead of 36 | | | 92 / 96 / 96 |
| 9 / 10 / 11 echoes | | 100 / 100 / 98 | 95 / 89 / 83 |
| jammer everywhere | 61 | 38 | 35 |

**A dark week in the village, percent per day** (shops pay most of their takings on to people every evening; 24 runs)

| | Day 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|
| phones only, one hop as today | 81 | 76 | 69 | 59 | 46 | 32 | 25 |
| phones only, money goes on | 81 | 76 | 71 | 64 | 57 | 50 | 47 |
| LoRa, one hop | 100 | 100 | 100 | 99 | 87 | 50 | 21 |
| LoRa, money goes on | 100 | 100 | 100 | 100 | 97 | 93 | 90 |

**Load. [D]** An order is about 5 KB with a path (Ed25519 and ML-DSA-44), a signed echo 2.6 KB. In the market one payment needs 26 sendings, about 90 KB, or 1 s of the Bluetooth air all share (at 700 kbit/s): 3,000 payments in 8 hours fill 10% of it, three times the people 31%. In the city a drawn circle is farther away: 77 sendings, not 22; with the own circle about 100, or 140 ms of Wi-Fi. LoRa with codes: up to 27 sendings of [51 ms][lora], 1.4 s a payment; 3,000 payments in 12 hours fill about 10% of the air. So `Covered` should take one to two seconds. Not measured.

**What this does not show.** Real walls, crowds and phones; people who switch the app off; shops that refuse to echo for a competitor; a price that moves; attacks on the ledger code, which does not exist yet. The city result stands or falls with a Wi-Fi reach of about 100 m between shops.

[krumme]: https://arxiv.org/pdf/1305.1120
[lora]: https://arxiv.org/pdf/2604.15532

## 8. What the owner's ten points become

| # | Point | In this design |
|---|---|---|
| 1 | Proven copy, flag for good | Proof is two orders signed by the payer. The copy is not sold in the first place. "For good" stays for lying shops (bond and name) and broken chips. The payer can stay unnamed, because there is nobody to flag |
| 2 | Online payments wait 1 to 2 s | unchanged |
| 3 | Sync within 24 hours | only for `Chip` (list of bad chips). `Covered` needs the roster and the root from any day before the blackout |
| 4 | Nearby duplicate warns | **becomes the core:** not a warning, but the answer that makes the payment |
| 5 | The thief's own phones | any phone of the wallet asks the shops; a lost phone loses nothing |
| 6 | Moving number | the fresh `c` of every payment does this; the ladder can go |
| 7 | Closed area | books travel instead of flags; the first shop online settles everybody |
| 8 | 10% to insurance, 7 days, never forgiven | the pool pays the reward for a broken chip; 7 days only for `Chip`; shops must be known to a whole circle |
| 9 | Transfer bundle | any carrier, even a person with a QR code. The distance check stays against relays |
| 10 | Place | **becomes the heart:** a note belongs to a place. No limit is needed for `Covered`. A shop with internet stays online |

For `Covered` payments these numbers of OFFLINE.md fall away: bond 3 and 5 times, 100 and 25 BHRAM, 30 minutes, 6 hours, one hop. A poor user with a cheap phone gets the same guarantee as a rich one.

## 9. Changes to existing crates (proposals; I changed none)

| Crate | Change |
|---|---|
| `bhram-island` | becomes the home of the echo note: circles of 1 to 12 formed by their members instead of seven named keepers; the law with `s`, signed echoes and codes; settlement by echoes given once; names; bond parts for partner circles; passing on; closing by denials and by days the region was in touch. The 30-minute bonded fallback goes |
| `bhram-offline` | sessions, frames, journal and attestation stay. `nearby` turns into call and echo. Chip lock: one single-use key per part, read tag 405 (`attest/android.rs` does not yet), App Attest counter. Deposit account only for `Chip` |
| `bhram-selfname` | not needed where circles and names work. What is left for it: strangers in silence without a chip, where it names the cheat afterwards. **Owner decides** |
| `bhram-ledger` | reports of shops, regions in touch, reward per phone family, evidence counted in days (C2 of the design check) |
| `bhram-private` | lock from the pool (S2: amount proven); collecting into the pool, not designed |
| wallet, phone | spreads the pocket before it is needed, measures which shops hear each other, shop mode in the foreground, a restored phone asks first |

## 10. What runs today

| | iPhone 17 Pro | Common Android | Special hardware or an agreement |
|---|---|---|---|
| Echo, circle, name | yes, app open; Bluetooth in the [background is restricted][bg], so a shop keeps it on screen | yes, also in the background | a battery Wi-Fi box per shop for the city; a LoRa stick for the village. No agreement |
| Phone to phone | Bluetooth, shared Wi-Fi, QR. Wi-Fi Aware with Android: [reports of failure][aware] | the same | |
| NFC | reads cards; [acting as a card only in the EEA with an entitlement][hce] | [acts as a card for any app][ahce] | Apple's entitlement |
| Chip lock | counter kept by iOS, not by the chip | single-use key where the phone reports it; share of phones unknown | |
| Keys safe against quantum computers in the chip | [ML-DSA in the Secure Enclave][se] | not found | |
| Own program in the secure element, as the digital euro needs | [agreement and fees, a payment licence or partner, a laboratory report][nfcse]; Canada is on the list | maker or operator of the SIM | Apple, Google, phone makers, operators |
| Satellite | [entitlement and operator][kddi] | operator | the operator |
| Coin or card with a chip | read by NFC | read by NFC | a card maker |

[bg]: https://developer.apple.com/library/archive/documentation/NetworkingInternetWeb/Conceptual/CoreBluetooth_concepts/CoreBluetoothBackgroundProcessingForIOSApps/PerformingTasksWhileYourAppIsInTheBackground.html
[aware]: https://developer.apple.com/forums/thread/790195
[hce]: https://developer.apple.com/support/hce-transactions-in-apps/
[ahce]: https://developer.android.com/develop/connectivity/nfc/hce
[se]: https://developer.apple.com/documentation/cryptokit/secureenclave
[nfcse]: https://developer.apple.com/support/nfc-se-platform

## 11. Beyond the rivals, or not

| | What they have [S] | Beyond them here | Where they are ahead |
|---|---|---|---|
| [Zoi][zoi] | Bearer notes, phones nearby as [witnesses][zoiw], a confidence score, bonds for certified points, victims paid from a reserve "under the reserve policy". No number of witnesses, no limit on copies stated. Real money planned for the second half of 2027 | a number instead of a score, with a proof; no reserve needed; liars and false shops counted in | an app in people's hands, tests under way, an answer (with risk) for strangers |
| DECaMeL ([ePrint 2026/3329][decamel]) | Private cash from lattices with a bank. Names a double-spender when the shop deposits. Coins of 531 to 840 KB; 1 s to pay and 0.7 s to check on one desktop core, 5.5 and 4.9 s in the prototype | no bank whose key can print money; the shop is paid, not only told a name; tap of a few KB; restoring a backup does not accuse the owner; money goes on | anonymity among all users of the bank, divisible, four formal games with full proofs |
| [LocalCoin][local] | Trusted users near by sign; copies unlikely in a dense crowd | certain instead of likely, and false users do not count | needs no locking for a place |
| Digital euro | A program in the phone's [secure element][ecbfaq], paid on without internet, pilot planned for the second half of 2027. [Nothing published about a broken element][omfif] | works without the phone makers; a broken chip costs little; losses assigned | works between strangers in silence with any amount up to the limit, stable value, law and courts behind it |
| Crunchfish ([EP 4 097 667][crunch]) | Claim 1: two devices agree near by, both store, either settles; the payer's secure element signs after checking a local wallet filled online | no local wallet, no secure element for `Covered` | banks as customers |
| Mastercard ([US 12,443,946][mc]) | Claim 1: a device with a secure element asks a node for a signed transfer message, checks it and wraps it in a second one for the next device | | global network |
| Cash | | | simple, no battery, no memory of who paid |

**Patents: a lawyer decides.** Closest points: our chip lock against Crunchfish's claim 1 (chip signs, both store, either settles), and the path the payer hands over against Mastercard's claim. Crunchfish also has a [patent against cloned apps][crunch2] by a counter handshake with a server, which is not used here.

**DECaMeL and the self-naming note. [D]** DECaMeL cannot replace it: it needs a bank key, gives victims no money and sends 40 to 70 times more at the tap (531 to 840 KB against 12,277 bytes). It is better in anonymity, divisibility and proofs. Its game "clearability" (nobody can deposit in a shop's name) is the fault S1 of our design check; the self-naming document takes it over.

[zoi]: https://zoi.network/en/whitepaper/trust-ladder
[zoiw]: https://zoi.network/en/whitepaper/witnesses
[decamel]: https://eprint.iacr.org/2026/3329
[local]: https://arxiv.org/pdf/1708.08086
[ecbfaq]: https://www.ecb.europa.eu/euro/digital_euro/pilot/html/ecb.faq-digital-euro-pilot.en.html
[omfif]: https://www.omfif.org/2026/09/the-offline-digital-euro-when-the-secure-element-fails-what-remains/
[crunch]: https://data.epo.org/publication-server/rest/v1.2/patents/EP4097667NWB1/document.html
[crunch2]: https://www.inderes.fi/en/releases/crunchfish-receives-us-notice-of-allowance-for-patent-preventing-fraudulent-cloning-of-trusted-applications
[mc]: https://patentsgazette.uspto.gov/week41/OG/html/1539-2/US12443946-20251014.html

## 12. What stays impossible, and what is only limited

- Impossible: strangers in silence, without a name and without a chip (Claim 1).
- Impossible: fewer echoes than the law asks for (Claim 3).
- Impossible: safety for a payee when more of his own echoes lie than he allowed for.
- Impossible: full cover against any number of liars for less than Claim 9 asks. With bonds of 100 that is 175 BHRAM per circle with 8 echoes, 450 with 10. All else rests on fewer crooks than the circle can stand.
- **Open: a village where four or more of twelve shops belong to the thief.** There is nobody to draw from. One note then reached up to 7 shops. What helps: more echoes where the radio carries them (LoRa), higher bonds, and a limit on what a lonely shop takes from a circle it does not belong to.
- Impossible: a payment by echo while the radio is jammed.
- Limited: money must be spread before it is needed. In the village one payment in five failed for that reason.
- Limited: a payee can take the order and say "it did not work", as with cash. `Covered` on both screens helps, a "void" from the payee frees the money.
- Limited: neighbours can count each other's customers.
- Limited: the chain must come back within 400 days.

## 13. Decisions for the owner

1. Build the echo note into `bhram-island` as the main form of offline cash? It replaces the bond of 3 or 5 times, the 30 minutes and the limits there.
2. A fine, for example a tenth of the note locked on top, so that a failed copy costs something? Without it a thief ends even.
3. Bond of a shop: 100, or more? It hardly limits any more what other circles take (city with Wi-Fi: 95% of payments with 50, 96% with 300), but it sets how much is safe against any number of liars: 1.75 bonds with 8 echoes, 4.5 with 10.
4. Circles of at most 12, `s` = 1 below 12 members and 2 at 12? **And where 24 or more shops are near: twelve drawn by lot every month, 10 echoes?** I recommend it: thief 0 in all raids, honest payments 89% against 78% before.
5. Do shops get paid for echoing?
6. Keep the self-naming note as research, or stop it?
7. Reward for the first proof of a broken chip, 20,000 BHRAM per phone family?

## 14. Not read, not verified

- [U] "Ad hoc prevention of double-spending" (TechRxiv 2025), Unicity, Briolette's partition mode, Crunchfish's multi-hop application WO 2023/214928 and Mastercard's WO 2023/114035: pages refused or limited. Claims of the two patents above are read as summaries, not word for word.
- Android single-use keys and the App Attest counter were not tried on a phone. The counter's place comes from one published analysis.
- Radio reach is assumed. One evening with twelve phones and a tape measure would replace the weakest number here.
- Claim 8 is tested, not fully proved. Hidden amounts, collecting into the private pool and the vote of closed shops are not designed.
- The draw needs a random number that no block producer can steer, and a register that closes before it. Neither was checked against the ledger. How shops get into a neighbourhood's register is not designed beyond "signed in by a circle, with a bond".
- The month of a draw against money locked before it, and shops that close within the month, are not simulated. Nor is a thief who uses a jammer to split a drawn circle in two (the raids with a jammer cover the market only).
- Nobody but these three workers has tried to break this.
