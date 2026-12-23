# bhram-verify2: questions on PRIVATE-SPEC.md and the readings chosen

Second verifier, written from `docs/PRIVATE-SPEC.md` (as of 85da435) and
its vectors only. Each entry: what the text leaves open, the reading this crate
takes, and how it can be settled. Cases where two readings give different
answers are in `docs/private-vectors/verify2-questions.json`
(`expect` = this crate's answer); the first program should answer them too.

Settled on 22 Dec 2026: the first program gives the same answers to all of them,
reasons included, and PRIVATE-SPEC.md now states each reading (Q2 to Q4b in 7.1,
7.4 and 7.5; Q9, Q10 in 9; Q11 in 4.5; dummies in 1 and 9).

## Order of checks where one proof breaks two rules

Q2. 7.1 says steps 4, 5, 6 in order. Reading: "more than one root" (4, SHAPE)
comes before height (5, HEIGHT), and every other shape fault, a missing mask
root included, comes after it (6, SHAPE).
Vectors: `Q2` (height 2^13 and two trace roots) -> SHAPE; `Q2b` (height 2^13
and no mask commitment) -> HEIGHT.

Q3. 7.5: all 36 queries are checked against the final polynomial before the
fold trees; a wrong number of fold `hashes` is found only in the fold-tree
check. Reading: a damaged sibling value together with one fold hash too many
gives FINAL_POLYNOMIAL, not SHAPE. Vector `Q3`.

Q4. 7.4: the three input trees are checked one after another (mask, trace,
quotient), each fully (equal indices, then the count of `hashes`, then the
root) before the next. Reading: a wrong mask-tree hash with one hash missing in
a later tree gives INPUT_TREE (vector `Q4`); within one tree a wrong row value
with one hash too many gives SHAPE, because the count is checked before the
root is compared (vector `Q4b`). The text lists "hashes used up" before "the
last node must equal the root"; if the first program compares the root first,
`Q4b` will differ.

## Form

Q5. Section 5, "a list of roots (1, 2, 3, 12) whose length is not a power of
two": for field 12 (list of lists) this crate applies it to each inner list,
since the outer list has 3 entries in every valid proof. Length 0 is not a
power of two, so an empty root list is ENCODING.

Q6. Section 5, "a list length above the bytes that remain" is read literally:
the count is compared with the remaining bytes, not with the bytes the items
would need. A count of 100 items of 32 bytes with 100 bytes left passes this
rule and then fails as "bytes run out" (also ENCODING), so the answer is the
same either way.

## Section 9

Q9. The text gives `unsigned(tx)` but not the layout of the whole transaction
after it. In `shield.tx` it is: signers (u32 count, here 0) | proof form (u8,
1 = raw) | proof length (u32) | proof. This crate's transaction test finds the
proof from the end of the file on that basis. Please state the layout in
section 9.

Q10. Section 9 does not give the layout of an item of `inputs` and `outputs`
(only that `lock` is one byte 0 or 1 and then the lock), nor what "outputs" in
`value_out = outputs + fee` sums (the amounts, presumably). The test does not
parse inputs; it needs only the body, which is fully specified.

## Section 4.5 (not an ambiguity, a completion)

Q11. 4.5 lists three column runs that are free. A cell-by-cell map
(`explore cells`: change one cell, evaluate all 823 constraints on all rows)
finds these single cells free as well, in every slot, all harmless because no
constraint reads them:

- a and c (limbs), rows 0 and 1: first read at row 2 (half-rounds, key rows);
- k (carries), rows 0, 1, 2 and 31: read only as k' at half-round rows, so
  rows 3..30; except k[0][0], k[0][1] at row 2047, which carry y of 34;
- dir, every row except row 0 of a NODE slot: read only as dir' at rows 31
  of NULL and NODE slots.

The text is not wrong (it speaks of runs), but a reader looking for unused
cells will find these, so it may help to name them.

## Independent check of section 4 against section 1

Done by hand, not transcribed: for each of the five claims of section 1, the
constraints that give it, and why no wrap-around mod p is possible. Result: no
missing or wrong constraint found. Points checked that the text states only
briefly:

- 12: t = 2^16 u_1 + u_0 with u_0 in {0, 2^16} gives t = 0 mod 2^16; with
  t = 0 or 2^32 mod p and |t| < 2^33 < p * 2^16, CRT leaves t in {0, 2^32}
  only. Relies on c of lane C being 16-bit, which holds by induction (row 2
  constants or nk limbs from bit-packed words, later rows from 10).
- 11: with limbs below 2^16 and k in {0, 1, 2}, each limb sum is below
  3 * 2^16 + 2, so k is forced and a' is the true sum mod 2^32.
- 27, 28 with PATH: pos at the first NODE slot is H - b_0, then minus 2^l b_l;
  28 forces the sum of 2^l b_l = H over the integers (H < 2^28 by 25), and b_l
  is the same dir that 21/22 use for the side at level l.
- 34: lo, hi at row 2047 are integers of size below 3 * 2^25 and 3 * 2^24, y
  in -2..2 from the range of k at row 2047 (3 holds on all rows), so the sum
  is 0 over the integers.
- Dummy inputs: still prove owner, note and nullifier; only the root (23) is
  masked, and 32 makes their value 0. A dummy may pick any pos < 2^28, so one
  zero-value note can give many nullifiers; harmless (no value) but worth a
  sentence, since "nullifier unique per note" does not hold for dummies.
- Quotient degree: soundness needs only that Z_H divides C; the bound on Q's
  degree matters for FRI, not for the constraint argument.

Not checked by this crate or by hand: the strength figure (101.8 bits) of
PRIVATE-POOL.md; the secrecy claims of section 8; BLAKE3 and SHA3 themselves.

# Section 12, the proof in two halves (23 Dec 2026)

`verify_spend`, `verify_tap` and `verify_halves` of this crate
(`src/halves.rs`) are written from section 12 and
`docs/private-vectors/halves` only. All 8 proofs and all 164 damaged bytes
gave the stated answer at the first run; no reading had to be changed.
`halves/verify2-damage.json` holds this crate's answers on 3,064 more changed
bytes (`[at, xor, answer]` per file) for the program to be held against.

## Open: the text allows two answers and no vector decides

H1. 12.2: in B a value of 2^49 or more "is refused first, `VALUE_RANGE`".
7.1 has the size before the values. Reading: first means first, so a value too
large together with a proof above 153,600 bytes gives VALUE_RANGE (test
`values`). Kind 1 gives SIZE there. If the program keeps the order of 7.1, only
this reason differs, never the acceptance.

H2. "A payment needs both, with the same taps" gives no order and no form for
the joint answer. Reading: one statement with one pair of taps for both, A
checked before B, and the answer names the half and its reason. With both
halves wrong this crate reports A.

H3. 7.7 (trace for paid checking) is not extended to the halves: not said which
statement bytes, which start text, how A and B are joined, nor that items have
40 queries and 2 folds in B. Not built. The same holds for the check numbers of
7.7: this crate answers with the reason names, as the vectors do.

H4. 1a says that whoever proves or checks a payment of kind 2 checks "exactly"
the 212 bytes. They do not contain the taps, which both verifiers need. A
statement of kind 2 can therefore be checked only with the payment beside it
(the taps are bound through the context). One sentence in 1a would do.

## Clear only when read together, all supported by the vectors

H5. 12.3 replaces "g(17), depth 17" by n + 6; this holds as well for `rev(i, 17)`
in 7.3 and 7.5, for the final polynomial's point, and for "i is now below 2^8",
which is 2^7 in B.

H6. 12.2 A.2 "10 each": all ten for x = 0, then x = 1. A.3: for each j first the
tie to the message, then KEEP_IN. B.4: `FIRST S` and the sum for lo, then for hi.

H7. In A, C.6 has four pairs, all before C.8, for each l, h.

## What the vectors settle, and what they do not

An accepted proof fixes every constraint, its sign and its place: the columns
have random masking rows, so no constraint is the zero polynomial, and one wrong
sign would change C at a random zeta. The vectors do not show that the
constraints are enough for 12.1. Read by hand for that, nothing missing found:

- A: row 1 of TAP, TAG and NOTE holds all 16 message words (B.4 and KEEP_M), so
  `b` is the whole second half of TAG and first half of TAP, equal in both
  inputs by KEEP_B, which has no gap before row 2047. `t_i` is the whole first
  half of TAG. TAG's digest is the whole first half of NOTE.
- A: the four value limbs are the same cells for TAP and NOTE of one input
  (KEEP_IN breaks only at 991, between the inputs), and the bits above 2^49 are
  zero in NOTE, hence in TAP.
- A: `real` cannot change between NOTE and TREE_END. With real = 0 only the root
  is freed, and the value is 0; tag, note and tap are still proved.
- A: the path has no position and needs none, since no hash contains one.
- B: the sums are below 3 * 2^25 in size and y lies in -2..2, as in 34, so the
  balance is over the integers. Every slot is range-checked (R1 is active in all
  four), and each digest is a public value.
- A proof of one half is refused as the other and as kind 1 (test).

Not checked: the strength of B with 40 queries and 12 bits of work, the secrecy
of either half, and the list of free cells of 12.2 (no cell-by-cell map was made
for these two tables).

Memory: the size is checked before the parse, and no length in the bytes reserves
memory. The worst input found adds about 15 MB (test `halves_memory`).

## Answers to H1 to H7 (23 Dec 2026, from the author of the text)

H1. Yes, first means first. The program does the same. 12.2 now gives the order for both halves.
H2. Yes: A before B, and the answer names the half. The program looked at B first; it was changed to this order, and the text says it (12.1).
H3. Now section 12.5, with vectors. Statement: 276 bytes, the taps at the end. Built in this crate (`trace_halves`).
H4. Right. 1a now says that the taps come from the payment beside the 212 bytes.
H5, H6, H7. Read as meant; the text now says each of them (12.3).
Not checked by the verifier's author, strength of B: now section 12.4. By unique decoding alone B has 50.2 bits, the old proof 54.4; by the bound the pool relies on, 103.1 against 101.8. The free cells of both tables are checked cell by cell on the first program's side (`crates/bhram-private/tests/halves.rs`).
