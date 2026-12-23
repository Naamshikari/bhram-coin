# Idea of the owner, 23 Dec 2026, 12:15 (to discuss only, not to be built before his yes)

A note tied to the number of its epoch (beacon), a state that only moves forward and deletes the past (ratchet), and slow work that shows time (VDF).

What we have already: a note lives 6 hours at most (half-life curve), 30 minutes without a chip; a receiver syncs within 24 hours.
What is new and useful: the ratchet. The key that signs a note changes at every step and the old one is erased, so a stolen backup of the phone, made before the last step, cannot sign for the note. It protects the honest owner (his bond too) against a thief. The receiver offline cannot see which step is the newest, so the gain comes only together with the epoch number: a key of a past epoch is refused by its number.
What does not work: the slow work. A computer does the same steps many times faster than a phone, so an old copy catches up, and an honest slow phone looks like the copy. It also drains the battery.
What it cannot stop: the owner himself giving the living state to two people in the same epoch. For that: bond, self-naming, chip.
Cost to look at: refresh each epoch needs the network; how long an epoch for notes would be.

## Continued, 12:18 to 12:20
The owner: the number given by the chain vanishes before the note goes offline, and the note goes on calculating. Answer given: a copy runs along and stays equal; erasing helps only inside a chip (one-use key erased at the moment of signing). A living note differs from its copy only through something from outside: the history grows from what it meets (phones, shops, sound), so two copies get two histories, and the fork shows who made it as soon as anybody has seen both. A shop that sees one history alone learns nothing. Cost: the history tells of places and people, so it must be hidden. To discuss.
