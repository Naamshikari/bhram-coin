# The pocket: small payments while more than a third is silent

22 Dec 2026. Idea C of BETTER.md, exact enough to build. Rules on paper, checked by `models/pocket.rs`; not in Lean, no code, no outside review. Stage 6 of BUILD-PLAN.md.

**In one sentence:** the owner locks more than he spends, every member signs only up to a part of it, and so everything that honest payees ever accept is covered, however the network is cut and however the owner cheats.

## Rules
`W` all bonds of the pocket's member list, `a` the share of `W` a payee asks for (more than a third, chosen at opening), `D` the cover.
- **Open.** One owned note becomes the cover, in a block, while the network is whole. The pocket names its owner key, `D`, `a`, the member list of that epoch, and a **last hour** at most 3 days away (the wallet closes quickly and opens a new one, usually every day). The list never changes for this pocket.
- **Cap.** Each member signs payments of one pocket up to `c = floor(D * (a - 1/3) / (2/3))` in all, by the sum he has signed himself. Written on disk before the signature leaves. This does not use the ten-minute epochs, so it goes on when no record can be made.
- **Pay.** The owner signs: pocket, running number, payee (hash), amount. The payee accepts with signatures of members of that list weighing at least `a * W`, before the last hour by his own clock.
- **End.** After the last hour, by his own clock, no member signs any more.
  An epoch would not do as the end: up to a third honest members may lag in an old epoch for weeks, and together with the crooks they reach a share below two thirds.
- **Lost disk.** The new vote key (M4) is not in the pocket's list, so that member is silent here.
- **Claim.** Whoever holds a count shows it in a block and gets a normal note out of the cover. Before that it cannot be spent on.
- **Freeze.** On the owner's wish to close, members report all payments they signed and sign nothing more for this pocket.
- **Close quickly.** Reports weighing more than `4/3 - a` of `W` in one block: every payment seen in them is paid, the rest goes back to the owner at once. If more was seen than the cover holds (the owner cheated), only the slow way is left.
- **Close slowly.** Seven days and 900 records after the last hour: counts shown until then are paid, the rest goes back.
- **Punish.** Signatures of one member above `c` in one pocket cost his bond, and so does a payment he signed and left out of his freeze report. The exit wait of bonds stays as it is (seven days after record `r+2`): a pocket ends at most three days after its list was in force, so about four days are left to bring such evidence.
- A cover for the pocket is never at the same time the bond of offline notes.

| Payee asks for | May be silent | Spendable of 100 | Reports for quick closing |
|---|---|---|---|
| 60% | 40% | 40 | over 73% |
| 50% | 50% | 25 | over 83% |
| 40% | 60% | 10 | over 93% |

## Why it holds
`b < 1/3` crooked share, honest `1 - b`.
**Covered.** Each accepted payment has honest signatures weighing at least `a - b`. Value times honest weight, summed, is at most `c (1 - b)`. So all accepted payments together are at most `c (1-b)/(a-b)`. That grows with `b`, and at `b = 1/3` it is `D`. ∎
**Quick closing forgets nobody.** Honest signers of a payment weigh at least `a - b`, honest reporters more than `4/3 - a - b`. Together more than `4/3 - 2b`, which is more than `1 - b` because `b < 1/3`. So one honest member did both, and he reported what he had signed. It does not matter when the payee accepts. ∎
**Slow closing** needs clocks (A4) and that the payee shows his count within the week, as for the freed note.
**Honest owner.** If he spends at most `c` in all, every honest member who answers signs every payment. Nobody can stop him while honest members of weight `a` answer.

## What the machine checked
All orders of signing, freezing, showing, last hour, both closings and one lost disk; crooks sign everything and report nothing. An owner who signs far more than his cover.
| Members (honest) | Crooked of all | Payee asks | Cover, cap | Payments signed by the cheat | States |
|---|---|---|---|---|---|
| 5 equal | 2 of 7 | 4 | 6, 2 | 2 2 2 2 | 88,256 |
| 5 equal | 2 of 7 | 4 | 6, 2 | 1 1 2 2 | 372,546 |
| 5 equal | 2 of 7 | 4 | 9, 3 | 3 3 3 2 | 88,256 |
| 2 2 1 / 3 1 1 | 2 of 7 | 4 | 6, 2 | 2 2 2 2 | 30,588 / 17,424 |
| 3 1 1 | 2 of 7 | 4 | 14, 5 | 5 5 5 | 8,561 |
| 7 equal / 2 2 2 1 | 3 of 10 | 5 | 8, 2 | 2 2 2 2 2 | 3,735,829 / 708,621 |
| 7 equal | 3 of 10 | 6 | 5, 2 | 2 2 2 2 | 356,407 |
| 3 equal | 1 of 4 | 2 | 8, 2 | 2 2 2 2 2 | 49,893 |
| Honest owner, 5 equal | 2 of 7 | 4 | 9, 3 | 1 1 1 | 1,442,198, never refused |

No fault, all orders tried in every row.
All 8 planted faults were caught: signing up to the whole cover; signing after the freeze report; quick closing with two thirds; quick closing that pays only what was shown; no last hour; paid but silent for the week; lost disk that signs on; crooks above a third.
**Not checked:** the program, clocks as numbers (the last hour and the week are events), several pockets, claims that change the cover while payments go on in blocks that stand still.

## What it costs
Locked money: four times what one wants to spend at 50%. Payments of one pocket are linked to each other and to its cover, visible to all members: **less private than the pool.** Offline and island notes are still needed below `a`, and when the network is down for more than three days.
