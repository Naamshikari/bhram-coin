# Idea of the owner, 23 Dec 2026, 12:15 (to discuss only, not to be built before his yes)

A note tied to the number of its epoch (beacon), a state that only moves forward and deletes the past (ratchet), and slow work that shows time (VDF).

What we have already: a note lives 6 hours at most (half-life curve), 30 minutes without a chip; a receiver syncs within 24 hours.
What is new and useful: the ratchet. The key that signs a note changes at every step and the old one is erased, so a stolen backup of the phone, made before the last step, cannot sign for the note. It protects the honest owner (his bond too) against a thief. The receiver offline cannot see which step is the newest, so the gain comes only together with the epoch number: a key of a past epoch is refused by its number.
What does not work: the slow work. A computer does the same steps many times faster than a phone, so an old copy catches up, and an honest slow phone looks like the copy. It also drains the battery.
What it cannot stop: the owner himself giving the living state to two people in the same epoch. For that: bond, self-naming, chip.
Cost to look at: refresh each epoch needs the network; how long an epoch for notes would be.

## Continued, 12:18 to 12:20
The owner: the number given by the chain vanishes before the note goes offline, and the note goes on calculating. Answer given: a copy runs along and stays equal; erasing helps only inside a chip (one-use key erased at the moment of signing). A living note differs from its copy only through something from outside: the history grows from what it meets (phones, shops, sound), so two copies get two histories, and the fork shows who made it as soon as anybody has seen both. A shop that sees one history alone learns nothing. Cost: the history tells of places and people, so it must be hidden. To discuss.

## Note registry (via Bhram, 12:30)
Idea: the birth of a note is known to the whole network (a commitment, the epoch, bond on record); the shop's phone checks offline against a list of the current epoch; a note dies at the end of its epoch.
Compared with what is built: a note already proves a bond on record without naming it (self-naming, STARK under the bond root), and the phone needs only the root, no list. So a note that was never made is refused offline already. Wrong in the idea: "a copy lags behind and is refused". A copy carries the same proof of birth. Useful thought: a shorter life of a note gives a copier less time; today 6 h with a chip, 30 min without; the price is less time offline. Nothing new to build from this.

## Mint mark with the area (owner, 12:34)
A note carries, signed, the area (zone) it was made for and is taken only by receivers inside that area. The receiver checks his own place himself (GPS works without internet), so the cheat cannot fake it. Gain: a copy cannot be carried away; every spend of one note happens in one area and in its short life, which is exactly where neighbour phones and flags travelling phone to phone catch the second spend soonest. Does not stop: two shops in the same area in the same hour. Costs: an honest traveller must go online to move a note to another area; the note tells roughly where it was made (privacy); borders of areas need a rule (take the neighbour area too?). Fits the zones already designed. Not to be built before his yes.
