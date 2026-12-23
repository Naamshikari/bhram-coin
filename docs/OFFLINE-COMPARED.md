# Money without internet: our three notes beside the known rivals

22 Dec 2026. "Read" says what was really read. Rows about us are backed by the tests named in OFFLINE.md, SELFNAME.md and ISLAND.md; none of it has had an outside review or a run on real phones.

| | Bonded note (offline) | Self-naming note (selfname) | Island note (island) | Zoi Network | LocalCoin (2017) | DECaMeL (2026) |
|---|---|---|---|---|---|---|
| What happens to a copy | possible; named, costs the bond | possible; named, costs the bond | **stopped** while at most 2 of 7 keepers are bad and 5 answer; else like the bonded note | possible; one spend per note is finalised online | unlikely in a dense crowd; no guarantee | possible; the spender is named later |
| Who is needed offline | nobody | nobody | 5 named neighbours in radio reach | nearby phones and pay points as witnesses | many moving users in one connected area | nobody |
| Who is needed online first | issue the note, bond | arm the note, bond, seconds of proof | lock the note to that place | not read | trusted friends, paired beforehand | a bank that issues |
| Payer hidden | no | from payee and chain, within a small crowd | no (keepers see note and amount, not the payee) | not read | no | yes, among all users of the bank, proven |
| Safe against quantum computers | signatures are hybrid | signatures hybrid, proof is hashes | signatures are hybrid | not read | no | built on lattices, 128 bits classical; the authors leave the quantum random-oracle analysis open |
| Hops offline | 1 | 1 | 1 | several, by its articles | several | 1 |
| Divisible | no | no | no | not read | change outputs | yes, by powers of two |
| Sent at the payment | about 7.5 KB | 12.3 KB | 4.8 KB per keeper asked, 3.4 KB per vote | not read | not compared | 530 to 840 KB per coin |
| State | ledger rules and phone logic tested in software | same, **not wired** | same; radio only simulated | app live; offline payments planned for H2 2027, low limits first | simulation | paper with code |
| Read | our code | our code | our code | press articles only, not the whitepaper | the paper, through a summarising reader | the paper, in parts (tables, claims, related work); the whole by the worker of beyond-offline |

## Where each rival is ahead of us
- **Zoi** has an app in people's hands and a test programme for offline payments. We have neither. Its published idea (bearer notes, witnesses, a bond or reputation lost, a reserve for victims) is close to our bonded note with witnesses. So "first" is not ours to claim.
- **DECaMeL** has what our self-naming note lacks: divisible coins, a crowd as large as the bank's customers, and four formal games with full proofs, against our proof sketches. Its price: a bank whose key can create money, a victim who gets a name and no compensation, and payments 40 to 70 times larger. It cannot replace our note, because no such key may exist here.
- **LocalCoin** needs no keepers chosen beforehand and lets money pass several hands.

## Where we are ahead, as far as was read
- **Island note:** a stated and model-checked limit (at most 2 bad of 7: no second final payment) instead of a probability. LocalCoin's own simulation has double spends succeed about 60% of the time when half the users collude and two minutes lie between the payments. Beyond 2 bad keepers we fail too.
- **Bonded note:** a copy has a price fixed in advance, with rules for who is paid; nothing here depends on a crowd. The price is limited: copying pays from 4 real victims (chip) or 6 (no chip), one fewer if a friend of the cheat was paid before the victims came online.
- **Self-naming note:** no issuer.

## What nobody here solves
Without a trusted chip and without neighbours, a copy cannot be prevented, only punished. Three ways out exist: trust hardware, trust neighbours, or accept a bounded loss. We offer the last two and use the first only to raise limits.

Patents on offline payment (Crunchfish, Mastercard WO 2023/114035) need a lawyer before a public release.
