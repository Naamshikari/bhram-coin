# The new online payment, in plain words

For Krish. One page, 22 Dec 2026. Nothing here is in the program yet; it waits for your yes.

**How it works.** You give a note to a shop. Every member of the network has a book. He writes your note's number in it, once, and signs. When members with more than two thirds of all bonds have signed, the shop has the money for good. No miner, no leader, no lottery, no waiting for a block. Every ten minutes the members compare books in the background. If that is late, paying goes on.

**If someone signs one note twice,** only that note is stuck. After one week of public notice it is free again. Nobody else's money is touched. Whoever was honestly paid shows his receipt in that week; the wallet does it by itself, at once. Only somebody who hides the receipt for the whole week can lose.

**What is different**

| | How they do it | Here |
|---|---|---|
| **Bitcoin** | All payments stand in one line. About an hour until it counts as safe. Everything public | No line. About 0.7 s, calculated. Private if you want |
| **Solana** | Very fast, one leader at a time, everything in one order. If a third of the stake stops, all stops. Public | No leader for payments. A stopped chain does not stop payments. A third of all bonds can still stop them |
| **Sui** | The nearest relative: simple payments also need no order there. Public. Paying pauses briefly when the members change, about once a day. A note signed twice is locked until that change: **sooner free than ours** | No pause when members change. A note signed twice waits a week. That wait is the price for one round of votes instead of two |
| **Zcash** | Strong privacy, but on a chain with miners, tens of seconds per block | Private payments without a chain, built from hashes against quantum computers |

**What is really new?** Honestly: the single parts are known, from research and from Sui, FastPay, RAI and Algorand. The way they are joined, and the rules for the change of members and for the week, were worked out here. I found no other network with all of it together. That is not proof that there is none.

**The unheard-of part you asked for.** Three ideas came out of the search and survived my own attacks:
1. **The shop checks the proof, the network only the number.** About 200 times more private payments on the same home internet: from 3 to some 600 a second, if enough computers do the heavy work later.
2. **Armed money.** Your phone sets money aside for the shop when you walk in. At the till it takes a few hundredths of a second, even if the internet just died.
3. **The pocket.** Small payments go on even if up to 60% of the network is silent, because you set aside more than you spend.
None of the three is built. They stand on the new vote, so that comes first; the first half of number 1 is part of the first version.

**Could quantum physics replace the vote?** In theory yes: a quantum note cannot be copied. But no phone can keep one, not for a second. The place for it stays open.

**What it costs**
- If a third of all bonds is off or against us, large payments wait. No network in the world can avoid that.
- Each member needs a good line: 20 Mbit/s is the lowest, 100 is comfortable.
- A phone reads up to 1 MB for each payment it receives.
- A member who loses his disk is silent for about 20 minutes.
- It is new. A program has now tried every order of events, but only in small networks of 4 members and a few steps. That finds mistakes in the rules; it does not prove the later program right. Nobody outside has checked it.
- The lottery and all that belongs to it (drand, quantum beacon) would have no job any more.

**What I need from you:** yes or no to replacing the lottery with this vote. Until then nothing in the ledger changes.
