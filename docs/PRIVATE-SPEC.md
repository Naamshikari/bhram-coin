# Private pool proofs: specification for an independent verifier

Written so that someone who has never seen `crates/bhram-private` or Plonky3's verifier can write a second verifier that gives the same answer to every byte string. The two must agree, or nodes would split; so every rule that refuses a proof is here, including those that only fix the form.

Two things not to read before you are done: `crates/bhram-private/src/{circuit,proof}.rs` and `crates/bhram-private/tools/spec_check.py`. The last is the author's own transcription of this text into Python; it agrees with the program on all 67 test vectors, which is the evidence that this document is complete. Where this text and the program disagree, that is a bug in one of them: report it, do not adjust to either.

Origin: everything marked [P3] is the format of **Plonky3 0.8.0** (crates `p3-uni-stark`, `p3-fri`, `p3-merkle-tree`, `p3-challenger`, `p3-baby-bear`, `p3-field`, `p3-symmetric`, `p3-blake3`, all exactly 0.8.0). The rest is BHRAM's own. The circuit has had no outside review. Limits and strength: PRIVATE-POOL.md.

## 1. Task

    verify(statement, proof bytes) -> ACCEPT or a reason

| Statement field | type |
|---|---|
| root | 32 bytes |
| tree | u32 |
| nullifiers | 2 x 32 bytes |
| commitments | 2 x 32 bytes |
| value_in, value_out | u64, micro units; value_out includes the fee |
| context | 32 bytes |

Accepting means, except with negligible chance: the prover knows two spent notes and two made notes such that

1. `commitments[j] = Note(owner'_j, v'_j, b'_j)` for the made notes;
2. for each spent note i there are keys `ask, nk` with `owner = Owner(ask, nk)`, `cm = Note(owner, v_i, b_i)`, and a position `pos < 2^28` with `nullifiers[i] = Null(nk, cm, pos, tree)`;
3. for each spent note, `v_i = 0`, or `cm` is leaf `pos` of the tree of depth 28 with this root (a spent note that is not in the tree is called a dummy);
4. all four values are below 2^49;
5. `v_0 + v_1 + value_in = v'_0 + v'_1 + value_out` as integers.

A note of value 0 has no single nullifier: a dummy proves its keys, its commitment and its nullifier, but `pos` is any number below 2^28 of the prover's choice. Section 9 says why that is harmless.

Not part of the proof, checked elsewhere (section 9): that the transaction ends within 24 hours of block time, that the root is known, that nullifiers are new and different from each other, and the balance of the pool.

**Hashes.** `BK(key, m)` is BLAKE3 in keyed mode, 32 bytes out. `m` is always 64 bytes, so each is one compression.

    K_x         = BLAKE3 derive_key(context = "BHRAM2 bhram-testnet-4 private pool v1 x", empty input)
    Owner(ask, nk)        = BK(K_owner, ask || nk)
    Note(owner, v, b)     = BK(K_note,  owner || v as 8 bytes LE || b (24 bytes))
    Null(nk, cm, pos, t)  = BK(nk,      cm || pos as 4 bytes LE || t as 4 bytes LE || 24 zero bytes)
    parent(l, r)          = BK(K_node,  l || r)

x is `owner`, `note` or `node`; the network name is part of the string. At level i of the tree the leaf's branch is the left child if bit i of `pos` is 0. `vectors.json` lists the three keys and one hash for each.

`tagged(tag, parts...)` = SHA3-256 of `"BHRAM2"` followed by, for each of `"bhram-testnet-4"`, tag, parts: length as u64 LE, then the bytes.

## 1a. Statement

One text for every proof of a pool payment: today's Plonky3 proof (its public values, section 3), the leaf of the merging proofs (`crates/bhram-recursion`, branch fold) and the payee's check in slips (SLIPS.md section 3, branch slips). Whoever proves or checks a payment proves or checks exactly this.

**Kind 1 (notes of today).** Rules 1 to 5 of section 1, unchanged. The statement is these 212 bytes, in this order, integers little-endian:

| bytes | field |
|---|---|
| 0..32 | root |
| 32..36 | tree (u32) |
| 36..68 | nullifier 0 |
| 68..100 | nullifier 1 |
| 100..132 | commitment 0 (made note) |
| 132..164 | commitment 1 (made note) |
| 164..172 | value_in (u64) |
| 172..180 | value_out (u64) |
| 180..212 | context = `tagged("pool-context", id)`, section 9 |

A proof that merges carries one digest of it: `S1 = BLAKE3 keyed_hash(K_stmt, 212 bytes)` with `K_stmt = BLAKE3 derive_key(context = "BHRAM2 bhram-testnet-4 private pool v1 statement", empty input)`. This is the standard keyed hash of a 212-byte message (four blocks in one chunk), not the one-compression `BK`.

**The 212 bytes alone are not enough to check a proof of kind 2.** Both halves have the two tap commitments as public values, and these are not among the 212 bytes. A verifier takes them from the payment that stands beside the statement; the context binds them, because the payment id covers them. Where one string has to carry everything (section 12.5) it is the 212 bytes followed by `C_0` and `C_1`, 276 bytes.

**Kind 2 (BETTER.md A, one-time keys; circuit in section 12, no ledger rule yet).** Same 212 bytes and positions, with these differences:
- the digest uses `K_stmt2 = derive_key("BHRAM2 bhram-testnet-4 private pool v2 statement")`, so a proof of one kind never passes as the other;
- bytes 36..100 hold `t_0, t_1`, for each spent note the root of the payee's one-time keys (public);
- each spent note opens as `T_i = BK(K_tag, t_i || b)`, with **the same secret `b`** (32 bytes, one for the whole account) **for both spent notes**, `K_tag = derive_key("BHRAM2 bhram-testnet-4 private pool v2 tag")`, and `cm_i = Note(T_i, v_i, r_i)` with today's `K_note`. There is no ask, nk or pos in any hash, and `T_i` is never public;
- made notes: `Note(x, v', r')` where x is the receiver's tag `T'` or an owner of kind 1; the proof does not tell which;
- rules 3, 4 and 5 are unchanged (membership under `K_node`, values below 2^49, balance). For a slip payment, value_in = 0 and value_out = fee;
- context = `tagged("pool-context", payment id)`; the payment id covers root, tree, `t_0`, `t_1`, the tap commitments, outputs, hashes of the sealed notes, fee and rules.

Both kinds share `K_note` and `K_node`, so their notes sit in one tree and hide among each other. `K_owner` and `K_tag` differ, so a commitment opens only one way.

What a proof of either kind does not say:
1. *Who may spend.* Under kind 2, anyone who has seen `t` can prove a dummy of value 0 with it. A payment of kind 2 is taken only with a valid count for its slip.
2. *That both spent notes have one owner,* under kind 1: each input has its own keys. Four equality constraints on `ask` and `nk` could force it; that would be a rule change of its own, and is not made. Kind 2 forces it through the one `b`.

## 2. Fields

- `p = 2^31 - 2^27 + 1 = 0x78000001`.
- `E = F_p[X]/(X^5 - 2)`. An element is `(c0..c4)`, `c0` the constant.
- [P3] **Byte form of a field element**, everywhere (proof, tree leaves, transcript): the 4 bytes LE of `v * 2^32 mod p`. Reading: the u32 must be `< p`, then multiply by `2^-32 mod p`. An element of E is its five coefficients in order, 20 bytes.
- `g(k) = 0x1A427A41 ^ (2^(27-k))`, of order `2^k`. `rev(i, k)` reverses the k low bits of i. The coset shift is 31.

## 3. Public values

102 field elements. A digest gives 16 limbs: bytes `2i, 2i+1` as u16 LE.

| index | |
|---|---|
| 0..16 | root |
| 16..48 | nullifiers 0 and 1 |
| 48..80 | commitments 0 and 1 |
| 80, 81 | tree, low and high 16 bits |
| 82, 83 | value_in mod 2^25, floor(value_in / 2^25) |
| 84, 85 | value_out, the same way |
| 86..102 | context |

If value_in or value_out is 2^49 or more: refuse, `VALUE_RANGE`. (Below it both parts are below 2^25, which constraint 34 relies on.) The context is in no constraint: it enters the transcript, so another context gives other challenges.

## 4. Statement as polynomials

A table of 2048 rows and 333 columns over F_p. 64 slots of 32 rows; a slot computes one `BK`. `[cur]` is a row, `[next]` the row after it (after 2047 comes 0; no constraint is active across that step).

### 4.1 Columns

| columns | name | meaning |
|---|---|---|
| 32l + i, l<4, i<32 | b[l][i] | bits |
| 128 + 32l + i | d[l][i] | bits |
| 256 + 2l + h, h<2 | a[l][h] | 16-bit limbs (h=0 low) |
| 264 + 2l + h | c[l][h] | limbs |
| 272 + 2l + h | k[l][h] | carries, 0..2 |
| 280 + 2w + h, w<16 | m[w][h] | message words, limbs |
| 312 + j, j<16 | nk[j] | nullifier key kept from OWNER to NULL |
| 328 | dir | path bit |
| 329 | pos | position bits not used yet |
| 330, 331 | lo, hi | running sums of values |
| 332 | real | 0 for a dummy input |

### 4.2 Slots

Input 0 has slots 0..30, input 1 slots 31..61: OWNER, NOTE, NULL, then NODE for levels 0..27. Slots 62, 63 are the NOTE slots of the outputs.

In a slot: row 0 holds the bits of message words 0..7 (word w in columns 32w..32w+31), row 1 of words 8..15 (word w in 32(w-8)..). Row 2 is BLAKE3's starting state, rows 3..30 the state after each of 28 half-rounds, row 31 the digest: words 0..3 as limbs in a, 4..7 in c, bits of words 0..3 in d, and in b the bits of state words v0..v3 before the final xor.

A half-round does half of four G functions side by side: `a' = a+b+m; d' = (d^a') >>> r1; c' = c+d'; b' = (b^c') >>> r2`, (r1,r2) = (16,12) in half-rounds 0 and 2 of a round, (8,7) in 1 and 3. Half-rounds 0, 1 are the column step, 2, 3 the diagonal step. Lane l stores the outputs of the l-th G. So after a column step lane l holds v[l], v[4+l], v[8+l], v[12+l]; after a diagonal step v[l], v[4+(l+1)%4], v[8+(l+2)%4], v[12+(l+3)%4]. Row 2 is stored the second way.

    PERM  = 2 6 3 10 7 0 4 13 1 11 12 5 9 14 15 8      (new word i = old word PERM[i])
    TAKES = [0 2 4 6] [1 3 5 7] [8 10 12 14] [9 11 13 15]  (word used by lane l in half-round h)
    IV    = 6A09E667 BB67AE85 3C6EF372 A54FF53A
    TAIL  = 0, 0, 64, 27      (counter, counter, length, CHUNK_START+CHUNK_END+ROOT+KEYED_HASH)

The message is permuted after each of the 7 rounds, the last included. `AFTER[w]` is the place of original word w after seven permutations.

### 4.3 Selectors

Fixed columns known to both sides, 1 at the listed rows, else 0. The first ten have period 32, the others 2048. Row `(s, r)` is `32s + r`. I is the first slot of an input (0 or 31).

| name | rows |
|---|---|
| R0, R1, R2 | 0; 1; 2 |
| H0..H3 | Hj: r in 2..29 with (r-2) mod 4 = j |
| KEEP_M | 0..30 except those of H3 |
| FIN | 30 |
| IN_SLOT | 0..30 |
| K_OWNER, K_NULL | (I, 2); (I+2, 2) |
| K_NOTE | (I+1, 2), (62, 2), (63, 2) |
| K_NODE | (I+3+l, 2), l = 0..27 |
| OWNER_END, NOTE_END, NULL_END | (I, 31); (I+1, 31); (I+2, 31) |
| NODE_END | (I+3+l, 31), l = 0..26 |
| PATH | value 1 at (I+2, 31), value 2^(l+1) at (I+3+l, 31), l = 0..26 |
| TREE_END | (I+30, 31) |
| NULL_R1, INPUT_R1 | (I+2, 1); (I+1, 1) |
| NOTE_R1 | (I+1, 1), (62, 1), (63, 1) |
| SIGN | value 1 at (I+1, 1), value -1 at (62, 1), (63, 1) |
| FIRST, LAST | 0; 2047 |
| NULL0, NULL1 | (2, 31); (33, 31) |
| OUT0, OUT1 | (62, 31); (63, 31) |
| KEEP_NK | all except (0,31), (31,31), 2047 |
| KEEP_REAL | all except (30,31), (61,31), 2047 |

The value of a selector with period n at a point z in E is that of the polynomial S of degree < n with `S(g(log n)^r) = value at row r`, taken at `z^(2048/n)`:

    S(y) = (y^n - 1)/n * sum over r of value_r * w^r / (y - w^r),   w = g(log2 n)

### 4.4 Constraints

823, in this order. **Order and sign matter**: they are combined with powers of a challenge (section 7.6). Each is a polynomial of degree at most 3 in the columns and selectors that must be 0 on all rows. `pack_h(x) = sum_{i<16} 2^i x[16h+i]`, `x xor y = x + y - 2xy`, `limb_h(W)` = bits 16h..16h+15 of W. Plain names are [cur], primed [next]. "For l, h" means h runs fastest.

**A. Ranges.**

1. (256) for i in 0..255: `col_i (col_i - 1)`
2. `dir (dir - 1)`; `real (real - 1)`
3. (8) for i in 0..7: `K (K-1)(K-2)`, K = column 272+i

*Every bit is a bit and every carry 0, 1 or 2, on all rows, so later sums cannot wrap.*

**B. Message.**

4. (32) for w in 0..15, h: `R * (m[w][h] - pack_h(bits))`, R = R0 and bits = columns 32w.. for w < 8; R1 and columns 32(w-8).. for w >= 8
5. (64) for w, h: `KEEP_M (m'[w][h] - m[w][h])`, then `H3 (m'[w][h] - m[PERM[w]][h])`

*Words are true 32-bit numbers, and the same message is used in all rounds.*

**C. Starting state.** For l in 0..3, h (10 each, 80 in all), with q = 4 + (l+1)%4:

6. for the pairs (K_OWNER, K_owner), (K_NOTE, K_note), (K_NODE, K_node), key words W_0..W_7 read LE: `sel (a[l][h] - limb_h(W_l))`, then `sel (pack_h(b[l]) - limb_h(W_q))`
7. `K_NULL (a[l][h] - nk[2l+h])`; `K_NULL (pack_h(b[l]) - nk[2q+h])`
8. `R2 (c[l][h] - limb_h(IV[(l+2)%4]))`; `R2 (pack_h(d[l]) - limb_h(TAIL[(l+3)%4]))`

*The key says what is hashed; for a nullifier it is the owner's own key.*

**D. Half-rounds.** For j in 0..3, l in 0..3; H = Hj. Inputs come from lanes B=l+3, C=l+2, D=l+1 (mod 4) if j=0; B=l+1, C=l+2, D=l+3 if j=2; B=C=D=l otherwise. `w = TAKES[j][l]`. For each of h = 0, 1 three constraints:

9. `H (a'[l][h] - pack_h(A))`, `A[i] = d[D][i] xor d'[l][(i - r1) mod 32]`
10. `H (c'[l][h] - pack_h(C*))`, `C*[i] = b[B][i] xor b'[l][(i - r2) mod 32]`
11. `H (a[l][h] + pack_h(b[B]) + m[w][h] + (k'[l][0] if h=1) - a'[l][h] - 2^16 k'[l][h])`

then, with `u_h = c[C][h] + pack_h(d'[l]) - c'[l][h]` and `t = 2^16 u_1 + u_0`:

12. `H (u_0 (u_0 - 2^16))`; `H (t (t - 2^32))` (2^32 taken mod p)

*9 and 10 recover a' and c' bit by bit from the two xors, which also proves them 16-bit. 11 is addition with carries. 12 says the low half carries 0 or 1 and the whole sum is off by 0 or 2^32; as all limbs are below 2^16, no other solution exists mod p.*

**E. Digest.** For j in 0..3, h:

13. `FIN (a[j][h] - pack_h(b'[j]))`
14. `FIN (c[(j+2)%4][h] - pack_h(b'[j] xor d'[j]))`
15. `FIN (a'[j][h] - pack_h(d'[j]))`
16. `FIN (c'[j][h] - pack_h(b[(j+3)%4] xor d[(j+1)%4]))`

*Digest word i is v[i] xor v[i+8].*

**F. Links.** For x in 0..15 (11 each). `dig = column 256+x`. `was(y) = m[AFTER[y div 2]][y mod 2]`. `M'(y) = column 280+y of [next]`. `side(v) = (1 - dir')(M'(x) - v) + dir' (M'(16+x) - v)`.

17. `OWNER_END (M'(x) - dig)` *the note's owner is made of the keys shown*
18. `OWNER_END (nk'[x] - was(16+x))` *the nullifier key is the one in the owner hash*
19. `KEEP_NK (nk'[x] - nk[x])` *and stays the same until used*
20. `NOTE_END (M'(x) - dig)` *the nullifier is of this commitment*
21. `NULL_END side(was(x))` *so is the start of the path*
22. `NODE_END side(dig)` *each level feeds the next, on the side the bit says*
23. `TREE_END (real (pub[x] - dig))` *the top is the public root, unless a dummy*
24. `NULL0 (dig - pub[16+x])`, `NULL1 (dig - pub[32+x])`, `OUT0 (dig - pub[48+x])`, `OUT1 (dig - pub[64+x])`

**G. Position.**

25. (4) for i in 28..31: `NULL_R1 b[0][i]` *pos < 2^28; without it pos + 2^28, or pos + p, would give the same note another nullifier*
26. `IN_SLOT (pos' - pos)`
27. `NULL_END (pos' - (was(16) + 2^16 was(17))) + NODE_END (pos' - pos) + PATH dir'`
28. `TREE_END pos` *the hashed position is the sum of 2^l times the path bits*
29. (2) for h: `NULL_R1 (m[9][h] - pub[80+h])` *tree number*
30. (12) for y in 20..31: `NULL_R1 (column 280+y)` *the rest of the block is zero*

**H. Values.** The value of a note is message words 8, 9; its bits are columns 0..63 of row 1.

31. (15) for i in 49..63: `NOTE_R1 col_i`
32. for (S, V) = (lo, `sum_{i<25} 2^i col_i`), then (hi, `sum_{25<=i<49} 2^(i-25) col_i`):
    `INPUT_R1 ((1 - real) V)` *a dummy is worth nothing*;
    `FIRST S`;
    `(1 - LAST)(S' - S) - SIGN V`
33. `KEEP_REAL (real' - real)` *the same flag at the value and at the root*
34. with `y = k[0][0] + k[0][1] - 2`: `LAST (pub[82] - pub[84] + lo - 2^25 y)`, `LAST (pub[83] - pub[85] + hi + y)`

*Each sum is smaller than 3 * 2^25 in size and y is within -2..2, so 34 is true over the integers: nothing is made from nothing.*

Count: 256+2+8+32+64+80+128+32+176+4+1+1+1+2+12+15+6+1+2 = 823.

### 4.5 Cells that are free, and why that is harmless

Three column runs may hold other values than the prover's program writes, whole slots at a time. A second verifier does nothing about it; it is stated because an unconstrained cell is where one looks for a mistake.

| column | free in | why nothing depends on it |
|---|---|---|
| nk (all 16) | slot 0 | read only in K_NULL rows (slots 2 and 33), and set anew at the end of slots 0 and 31 from the key just hashed (18). Before the first OWNER there is nothing to keep. From slot 1 on it is held by 19, and across slots 3..31 it holds input 0's key, which nobody reads any more |
| pos | OWNER, NOTE, NULL and output slots (0, 1, 2, 31, 32, 33, 62, 63), each slot by itself | the path uses it only from the first NODE slot on, where 27 sets it from the hashed position; 28 forces it to 0 at the top. The nullifier hashes the message words, not this column |
| real | slots 62 and 63, 0 or 1 but the same in both | it belongs to an input: 32 and 23 use it in (I+1, 1) and (I+30, 31), and 33 holds it from slot I to there. Outputs have no dummy flag: their value always counts |

Besides these runs, single cells of columns that are used elsewhere, in every slot. No constraint reads them; only the ranges of 4.4 A hold there:

| column | free in | where it is read |
|---|---|---|
| a, c (all 16 limbs) | rows 0, 1 | rows 2..31: row 2 by 6, 7 and 8, rows 2..30 as input and 3..30 as output of a half-round, 30 and 31 by 13..16, 31 as the digest |
| k (0, 1 or 2) | rows 0, 1, 2, 31, except k[0][0] and k[0][1] in row 2047 | rows 3..30, as k' of the half-round before (11); row 2047 by 34 |
| dir (0 or 1) | every row except row 0 of a NODE slot | row 0 of a NODE slot, as dir' of the row before (21, 22, 27) |

Changing any of all these changes nothing that is public or added up. Tests: `every_cell_and_every_constraint_matters` changes every cell by itself, `unused_cells_together` fills all these single cells at once with random values, `unused_column_runs` rewrites each whole run; exactly the cells listed here are free.

## 5. Proof bytes [P3]

Encoding is postcard 1.x: a list is its length as an unsigned LEB128 number followed by the items; an option is one byte 0 (nothing) or 1 (then the value); digests are 32 bytes; field elements as in section 2; structures are their fields in order without any marker.

| # | field | content | exact shape |
|---|---|---|---|
| 1 | trace root | list of digests | 1 |
| 2 | quotient root | list of digests | 1 |
| 3 | mask root | option of list of digests | present, 1 |
| 4 | trace at zeta | list of E | 333 |
| 5 | trace at zeta*g(11) | option of list of E | present, 333 |
| 6, 7 | (unused) | two options of lists of E | both absent |
| 8 | quotient chunks at zeta | list of lists of E | 8 of 5 |
| 9 | mask at zeta | option of list of E | present, 5 |
| 10 | extra columns | list(tree) of list(matrix) of list(point) of list of E | mask tree: 1,1,5; trace tree: 1,2,5; quotient tree: 8,1,5 |
| 11 | batch witness | F | |
| 12 | fold roots | list of lists of digests | 3 of 1 |
| 13 | fold witnesses | list of F | 3 |
| 14 | input openings | list(tree) of { rows, salts, hashes } | 3, below |
| 15 | fold openings | list(round) of { siblings, salts, hashes } | 3, below |
| 16 | final polynomial | list of E, constant first | 8 |
| 17 | query witness | F | |
| 18 | height | LEB128 | 12 |
| 19 | (unused witness) | F | 0 |

Trees are always in the order mask, trace, quotient. For 14: `rows` is list(36 queries) of list(matrix) of list of F with row widths mask [10], trace [338], quotient [10 x 8]; `salts` is list(36) of list(matrix) of list of 5 F; `hashes` is a list of digests whose number follows from 7.4. For 15: `siblings` is list(36) of list of 7 E; `salts` is list(36) of list(1) of list of 5 F; `hashes` as before.

Refuse with `ENCODING`: bytes run out; bytes left over; an option byte above 1; a field element not below p; a LEB128 number not in its shortest form or above 2^64-1; a list length above the bytes that remain; a list of roots (1, 2, 3, and each inner list of 12) whose length is not a power of two; field 7 present without 6, field 6 present but empty, or both present with different lengths.

## 6. Transcript [P3]

State: byte buffers `in` and `out`.

    start:        in = tagged("pool-proof-v1"), 32 bytes; out empty            (BHRAM)
    absorb(s):    if s is not empty: clear out; append s to in
    next byte:    if out is empty: h = BLAKE3(in); in = h; out = h
                  remove and return the LAST byte of out
    u32:          four next bytes, little-endian
    challenge F:  repeat u32 & 0x7FFFFFFF until < p. The number is the element itself, not its byte form.
    challenge E:  five challenges F, constant first
    n bits:       u32 & (2^n - 1)
    absorb F:     absorb its 4-byte form.  absorb E: its coefficients in order

    work(w, n):   next byte (discard it); absorb F(w); if (n bits) != 0: refuse, GRINDING

Bytes left in `out` are used by the next challenge unless something is absorbed in between.

    absorb seed(s): absorb F(len(s)); then for each 3 bytes of s (the last piece may be shorter)
                    absorb F(those bytes as a little-endian number)

Three constant seeds describe the protocol. They are derived in Plonky3 from the shape of the proof; here they are constants:

    STARK (197 bytes)
      0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000cee9c640b504f9f0a80a6d820e580372d11b601fd075de187bc2c8b1da9567977
      0000006000000008000000000000000c00000008000000000000000b00000008000000000000014d0000000800000000
      000000000000000800000000000000200000000800000000000000080000000800000000000000010000000800000000
      0000000080
    PCS (269 bytes)
      0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000af68ea0652510f9c45f1c82d3d86885bbd3fdcedfde77066a4592b719ca105844
      000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000
      000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000
      000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000
      0000000100000008000000000000000100000008000000000000000180
    FRI (161 bytes)
      0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000
      000000000000000000000000000000060571ce9ff06a1ab2d6f98140bc7423a015d43dc4d99b4daf3df769f02b3bb62b
      0000003c0000000800000000000000050000000800000000000000030000000800000000000000030000000800000000
      0000000300000008000000000000000380

(Derivation, for the curious: version byte 1, name padded with zeros to 62 bytes, name length; Keccak-256 of a text listing the steps; length of the label, u32 BE; the label, each number as length 8, u32 BE, and u64 BE; byte 0x80. `spec_check.py` contains it.)

## 7. Verification

In this order; stop at the first failure.

**7.1 Form.**
1. more than 174,080 bytes: `SIZE`. 2. Values, section 3: `VALUE_RANGE`. 3. Parse: `ENCODING`. 4. More than one root in any of fields 1, 2, 3, 12: `SHAPE`. 5. Height is not 12: `HEIGHT`. 6. Anything else in section 5 with another shape, or field 19 not 0: `SHAPE`. (Only the number of `hashes` in 14 and 15 is not known yet; a wrong count is `SHAPE` in 7.4.)

*Height: the prover states it, but the selectors describe exactly 2^11 rows. 12 = 11 + 1 for the masking rows. Roots: Plonky3 0.8.0 accepts further roots and never looks at them; BHRAM refuses them.*

**7.2 Challenges.**

    absorb seed STARK; absorb trace root (32 raw bytes); absorb the 102 public values
    alpha = challenge E
    absorb quotient root, absorb mask root
    zeta = challenge E
    absorb seed PCS; absorb the claimed values, in this order:
        mask at zeta (field 9) then its 5 extra values
        trace at zeta (4) then extra; trace at zeta*g(11) (5) then extra
        quotient chunk i at zeta (8) then extra, i = 0..7
    work(batch witness, 14)
    gamma = challenge E
    absorb seed FRI
    for r in 0..2: absorb fold root r; work(fold witness r, 8); beta_r = challenge E
    absorb the final polynomial (8 elements)
    work(query witness, 20)
    q_0 .. q_35 = 17 bits each

If `zeta^2048 = 1`: `BAD_CHALLENGE`, before anything after zeta (no way to cause it is known).

*The work before gamma and each beta_r makes trying again for a lucky challenge expensive; without it these steps would be worth less than 100 bits by the bound of 2020 (PRIVATE-POOL.md, Strength).*

**7.3 Domains.** Every committed column is a polynomial of degree < 2^12, given at the 2^17 points `x_i = 31 * g(17)^rev(i, 17)`; row i of a tree is the row of values at `x_i`.

**7.4 Trees.** Binary, `node = BLAKE3(left || right)`. The leaf at i is BLAKE3 of, for each matrix in order, its row then its salt, as byte forms. (Leaves are 60, 1372, 480 and 180 bytes long, never 64, so none can pass for a node.) To check opened leaves at indices I (with repeats) against a root in a tree of depth D:

- equal indices must have equal rows and salts, else fail;
- level by level from the leaves: take the present nodes' parents in ascending order; for each, its two children left to right; a child that is not itself present is the next unused digest of `hashes`;
- `hashes` must be used up exactly, else `SHAPE`. How many are needed follows from I alone, so this is decided before any root is compared: a tree with a wrong row and a wrong count gives `SHAPE`;
- the last node must equal the root, else fail.

Of several trees, each is checked completely before the next: a wrong root in the mask tree is reported even if a later tree has a wrong count.

Check the three input trees with D = 17, I = the q_j. Failure is `INPUT_TREE`.

**7.5 Low degree.** Number all claimed values of 7.2 from 0 in the order absorbed (10 + 338 + 338 + 80 = 766). For query index i, with x = x_i:

    f = sum over openings (point z, values v_n numbered n = s, s+1, ...; opened row entries u_n of the same matrix)
        of ( sum_n gamma^n (v_n - u_n) ) / (z - x)

(The trace row is used twice, for zeta and for zeta*g(11), with different numbers.) A zero denominator is `BAD_CHALLENGE`. Then for r = 0, 1, 2 with h = 14 - 3r:

    put f at place (i mod 8) among the 7 siblings of this query, the others in order: y_0..y_7
    i = floor(i / 8)
    f = value at beta_r of the polynomial of degree < 8 that is y_j at  g(h+3)^rev(i, h) * g(3)^rev(j, 3)

After the three rounds: `f` must equal the final polynomial at `g(17)^rev(i, 17)` (i is now below 2^8), else `FINAL_POLYNOMIAL`. All 36 queries are checked before going on.

Then each fold tree r: depth 14 - 3r, leaves at the reduced indices i of that round, leaf = BLAKE3(y_0..y_7 as byte forms || 5 salts); equal indices must have equal y and salt. Failure is `FOLD_TREE`.

**7.6 Constraints.** Quotient chunk j lives on the coset `s_j * <g(11)>`, `s_j = 31 * g(14)^j`, with vanishing polynomial `Z_j(X) = (X/s_j)^2048 - 1`. With `Q_j = sum_{n<5} (chunk j)[n] * X^n` (X the generator of E, chunk entries themselves in E):

    Q = sum_j Q_j * prod_{k != j} Z_k(zeta) / Z_k(s_j)

Evaluate the 823 constraints C_1..C_823 of section 4 with [cur] = field 4, [next] = field 5 and the selectors at zeta, and combine `C = C_1 alpha^822 + C_2 alpha^821 + ... + C_823`. Require `C = Q * (zeta^2048 - 1)`, else `CONSTRAINTS`. Otherwise `ACCEPT`.

**7.7 Trace (for paid checking).** `trace(key, statement, proof) -> (accepted, digest)`, in `bhram-verify2` only, runs 7.1 to 7.6 and records the values it computes. Two programs that follow this section must give the same digest for every input, accepted or not. It is used to pay members who re-check old proofs: a member who did not really run the check cannot know the digest. It only shows that the work was done; whether a proof is accepted is still decided by both verifiers (PRIVATE-POOL.md, Two verifiers).

The digest is SHA3-256 of the concatenation, in this order:

1. the 20 bytes `"BHRAM2 pool trace v1"`, `key` (32 bytes), the length of `statement` (u32 LE), `statement` (for a pool payment, the 212 bytes of section 1a);
2. the *items* below, as far as the checks got;
3. one byte, the *check number*: the first check that failed, or 255 if the proof is accepted.

| check number | failure |
|---|---|
| 0 | any failure of 7.1 (`SIZE`, `VALUE_RANGE`, `ENCODING`, `SHAPE`, `HEIGHT`) |
| 1 | `BAD_CHALLENGE`, at zeta (7.2) or at a denominator (7.5) |
| 2 | `SHAPE` of 7.4, a wrong number of `hashes`, in any tree |
| 3 | `INPUT_TREE` |
| 4 | `FINAL_POLYNOMIAL` |
| 5 | `FOLD_TREE` |
| 6 | `CONSTRAINTS` |
| 7 | `GRINDING`, a `work` step of 7.2 |
| 255 | `ACCEPT` |

With check number 0 there are no items: the digest is SHA3-256 of part 1 and the byte 0. That is so for every input that fails 7.1, whatever the reason.

Items, in the order in which 7.2 to 7.6 compute them. Elements of E are their byte forms (20 bytes, section 2), digests are 32 bytes, indices are u32 LE:

- **I1 (7.2):** alpha, zeta. Then, unless zeta fails, each challenge as soon as it is drawn: gamma, beta_0, beta_1, beta_2, and the 36 query indices q_0..q_35. A `work` step that refuses stops with check 7 before the challenge it guards.
- **I2 (7.4, input trees, in the order of 7.4: mask, trace, quotient).** For each tree: the 36 leaf digests, computed from the opened rows and salts, in query order (repeats included). If equal indices have unequal rows or salts, stop with check 3. Otherwise the number of `hashes` the tree needs and is given is compared (check 2). Then the root computed from the leaves and `hashes`, and its comparison with the stated root (check 3).
- **I3 (7.5, low degree).** For each query j in order: f before round 0, then f after each of rounds 0, 1, 2. A zero denominator stops with check 1 after the values of the queries before it. After all 36 queries come the comparisons with the final polynomial; the first failing query stops with check 4 (nothing more is written for it).
- **I4 (7.5, fold trees, r = 0, 1, 2).** As I2: the 36 leaf digests of round r (`BLAKE3(y_0..y_7 || 5 salts)`), then the count (check 2), then the computed root and its comparison (check 5).
- **I5 (7.6).** C, then `Q * (zeta^2048 - 1)`. Unequal: check 6.

A check that fails writes nothing of its own; its number ends the digest. `accepted` is true exactly when the check number is 255.

Vectors (made by the second verifier's side, checked against this text): `private-vectors/trace.json` gives, for key `00 01 .. 1f` and each proof of `vectors.json` with its statement, the digest and the check number.

## 8. What the prover adds for secrecy

Not checkable by a verifier, listed so that nobody mistakes it for noise. Every committed column carries as many random rows as real ones (hence degree 2^12). Every tree has 5 extra random columns per matrix and 5 random salts per leaf. The mask tree is one random polynomial over E that joins the batch in 7.5. The quotient chunks are masked by random multiples of their vanishing polynomials that cancel in Q. Plonky3 follows ePrint 2024/1037.

## 9. Around the proof

**Context of a transaction.** Integers LE; a list is a u32 count then items; an option is one byte, 0 (nothing) or 1 and then the value.

    unsigned(tx) = version (u16, now 2) | genesis hash | kind (u8: 32 shield, 33 transfer, 34 unshield, 36 to a module)
                   | body length (u32) | body | inputs | outputs | fee (u64) | valid_until_ms (u64)
    body         = root | tree (u32) | nullifier 0 | nullifier 1 | commitment 0 | commitment 1
                   | sealed note 0 | sealed note 1 (1,169 bytes each) | deposit (u64)
                   and for kind 36 also | module number (u8) | amount (u64) | data length (u32, at most 1,024) | data
    id           = tagged("tx", unsigned(tx))
    context      = tagged("pool-context", id)

    input        = note id (32) | unlock
    unlock       = 0 (the owner's key) | 1, preimage length (u32, always 32), preimage | 2 (refund) | 3 (draw)      (first number: u8)
    output       = amount (u64, micro units) | owner (32) | option of lock
    lock         = 0 | unlock_at_ms (u64)
                 | 1 | hash (32) | refund_to (32) | refund_at_ms (u64)
                 | 2 | threshold (u8) | list of members (32 each)
                 | 3 | spender (32) | limit (u64) | period_ms (u64) | start_ms (u64) | option of expires_at_ms (u64)
                     | list of payees (32 each) | revocable (u8, 0 or 1) | period (u64) | spent (u64)           (first number: u8)

    whole tx     = unsigned(tx) | list of signers | module proof
    signer       = keys | signature                          (layout: KEYS.md; not needed to check the pool's proof)
    module proof = 0 (none) | 1 | proof length (u32, 1 to 401,408; the pool refuses more than 174,080, see 7.1) | proof bytes | 2 | tagged hash (32)      (first number: u8)

Nothing follows the module proof. Where another number or byte than the ones above stands, or bytes are left over, the transaction does not decode.

The proof is not in the body. It travels beside the signers as the transaction's module proof (`Tx::proof`, form 1, the raw bytes), which is outside the id: the id does not depend on the proof, and the proof is made for the id. A pool transaction without a raw proof is refused (form 0), as is one with a pruned proof (form 2, which only a node serving old history uses). value_in = deposit for a shield, else 0. value_out = 0 for a shield, else the sum of the outputs' amounts + fee, and for kind 36 the amount as well. In kind 36 the raw proof is this proof's length (u32), this proof, and then whatever proof the paid module wants, which the pool does not read. `shield.tx` is a complete example.

**Rules of the ledger**, in this order: `valid_until_ms` is not 0, not before the time of the block that takes the transaction and at most 24 hours after it (`MAX_TX_LIFE_MS`, the ledger's rule for every signed or paid transaction); a raw proof beside the signers; the fee is 10,000, 40,000, 160,000 or 640,000; `valid_until_ms` is a multiple of 3,600,000; the shape for the kind (a shield has inputs and a deposit; the others have no inputs, signers or deposit; only an unshield has outputs; a payment to a module has an amount and a fee of at least 40,000); the two nullifiers differ; the root is known for that tree number (the empty tree 0; the last root of a full tree; or the root at the start of the first block of a minute of block time, for the last 1,536 such minutes in which it changed); neither nullifier was used; the balance after the transaction is within 0 and the supply cap; the proof (section 7, which starts with its size). Nothing is written before all hold.

**Rule of the tree.** A commitment enters the tree in two ways only:

1. as `commitments[0..2]` of a transaction whose proof was accepted; or
2. by `deposit_public(owner, value, blinding)`, for other modules of the ledger: value above 0, the commitment `Note(owner, value, blinding)` is computed there, and exactly `value` is added to the balance in the same step. The second leaf is 32 zero bytes. The pool keeps owner, value and blinding under the payment's number, because no transaction of the pool shows them and a wallet must see every payment in order.

No interface takes a ready-made commitment. Whoever could append one could put a note of any value behind a smaller payment, and only its maker would know. In the program the type system enforces it: only the function that checks the proof makes the value that the writing function takes (tests: two examples in `state.rs` that must not compile, and `a_public_deposit_is_worth_what_was_paid`).

**Many nullifiers of one dummy.** Whoever makes a payment can take any `pos` for a dummy, so one note of value 0 gives up to 2^28 nullifiers per tree, all of them accepted. This is harmless:

- *Money:* a dummy counts as 0 (constraint 32), whatever its nullifier. A note with a value cannot be a dummy, so it has its one true position and one nullifier per tree number, and the tree number must be that of its root.
- *Other people:* a nullifier is a hash keyed with the note's own `nk`. To use up the nullifier of somebody's note one would have to find a second input of the hash or know its key.
- *Growth of the state:* choosing positions gives nothing that a dummy with fresh random keys or blinding does not give already. Every transaction adds exactly two nullifiers and two leaves, dummies or not, and pays the fee for it. Nullifiers are kept for ever: 2 x 32 bytes of keys per transaction, before the store's own overhead. At the smallest fee (0.01 BHRAM) 1 GB of keys costs 15.6 million transactions, 156,000 BHRAM in fees and about 2.5 TB of proofs that must be sent through blocks. The fee, not the dummy rule, is what limits this growth, for all payments alike.

A second verifier has nothing to do here. A wallet must not take "this nullifier was seen" as more than what it is for a note of value 0.

## 10. Test vectors

`docs/private-vectors/vectors.json`:

- `hashes`: the three keys, and each hash of the bytes 0..63.
- `proofs`: files with their statement, the expected answer and what they are. The first is the base for:
- `changes`: a name, the expected answer, optionally another `statement`, optionally a `change` of the base proof: remove `remove` bytes at `at`, put `insert` there and then `zeros` zero bytes.
- `transaction`: a file and the statement that follows from it.

67 proofs: 2 accepted, 65 refused, with each reason except `BAD_CHALLENGE`. The refused files include one whose committed column is not of low degree although the statement is true, and one with twice the rows that satisfies every constraint.

Beyond these, compare the two verifiers on random damage of the valid proofs; both answers and reasons must be equal. `cargo run --release -p bhram-private --example answers -- vectors.json` prints the program's answer for each entry of any file in this format, one per line.

## 11. Differences found while writing this

1. Plonky3 0.8.0 accepts a commitment with 2, 4, ... roots and looks only at the first. Harmless for soundness, but a stricter verifier would have disagreed. Fixed: refused in 7.1.
2. The author expected 4 quotient chunks; there are 8, because the masking raises the degree that is rounded up to a power of two. The program was consistent; the first draft of this text was wrong.
3. No other difference: the Python transcription accepts and refuses the 67 vectors with the same reasons as the program, and again on 2,000 randomly damaged proofs (old parameters) and on 1,500 (rate 1/32, 36 queries, 22 Dec). It also compares the three seeds of section 6 as printed here with those it derives, so a change of parameters cannot leave an old constant in this text: after the change two of them were stale and are now corrected.
4. The second verifier (`bhram-verify2`, written from this text by someone who had not seen the program; branch verify2, c5796f0) agrees on the 67 vectors. The program in turn gives the second verifier's answer, reason included, on its 8,099 damaged proofs and on its 5 pairs of faults whose order this text had left open (22 Dec 2026). Those orders are now stated in 7.4; the readings the second verifier chose were the program's. Since then a payment needs both (PRIVATE-POOL.md, Two verifiers), and the test `vectors.rs` compares them on all of these.

## 12. Notes with one-time keys: the proof in two halves

For notes of kind 2 (docs/SLIPS.md section 3). The second verifier was written from this section alone by somebody who had not seen the first (`bhram-verify2`, `halves.rs`); its questions and the answers are in VERIFY2-QUESTIONS.md, H1 to H7. The ledger does not take such payments yet. Everything not named here is as in sections 2 to 8.

### 12.1 Task

| Statement field | type |
|---|---|
| root | 32 bytes |
| numbers `t_0, t_1` | 2 x 32 bytes |
| taps `C_0, C_1` | 2 x 32 bytes |
| commitments `cm'_0, cm'_1` | 2 x 32 bytes |
| value_in, value_out | u64; value_out includes the fee |
| context | 32 bytes, `tagged("pool-context", payment id)` |

    verify_spend(root, numbers, taps, proof A)                             -> ACCEPT or a reason
    verify_tap(taps, commitments, value_in, value_out, context, proof B)   -> ACCEPT or a reason

A payment needs both, with the same taps. **Joint answer:** one statement for both, so the taps stand in it once. A is checked first; if it is refused, the answer is "A" and its reason, and B is not looked at. Then B, with "B" and its reason. The number of the tree is part of the statement but read by neither half: it is bound through the context only.

The keys are `K_tag = derive_key("BHRAM2 bhram-testnet-4 private pool v2 tag")` and `K_tap`, the same with `tap`; `K_note`, `K_node` are those of section 1.

    T(t, b)       = BK(K_tag, t || b)
    C(b, v, s)    = BK(K_tap, b || v as 8 bytes LE || s (24 bytes))
    Note(T, v, r) = BK(K_note, T || v as 8 bytes LE || r (24 bytes))

**A, the spend half,** accepts only if the prover knows one `b`, and for each i values `v_i, r_i, s_i` with

1. `cm_i = Note(T(t_i, b), v_i, r_i)`, and `v_i = 0` or `cm_i` is a leaf of the tree of depth 28 with this root;
2. `C_i = C(b, v_i, s_i)`; 3. `v_i < 2^49`.

**B, the tap half,** only if he knows `b_i, v_i, s_i` and `x_j, v'_j, r'_j` with

4. `C_i = C(b_i, v_i, s_i)`, `cm'_j = Note(x_j, v'_j, r'_j)`, all four values below 2^49;
5. `v_0 + v_1 + value_in = v'_0 + v'_1 + value_out` as integers.

Together: two different openings of one `C_i` would be a collision of BLAKE3 under one fixed key, so `b_i = b` and the values of B are those of the spent notes. The one `b` is the rule "a payment spends the notes of one account".

What they do not say: *who may spend* (the one-time signature under `t`, SLIPS.md 2.2, does; whoever has seen `t` can prove a worthless note of that number, so a payment also needs a valid count for its slip); that the root is known; that `t_0` and `t_1` differ; anything about the number of the tree, which is only in the context through the payment id. A does not name the payment: it is made before there is one. The payment id covers all of A's public values, so B ties A to the payment.

### 12.2 Tables

Columns 0..311 and rows, slots and half-rounds are those of 4.1 and 4.2.

| | A | B |
|---|---|---|
| rows | 2048 | 128 |
| columns | 334 | 314 |
| slots | input i has slots 31i..31i+30: TAP, TAG, NOTE, NODE for levels 0..27. Slots 62, 63 are idle | TAP, TAP, NOTE, NOTE |
| further columns | 312 + j (j < 16): b[j], the limbs of `b`; 328: dir; 329: real; 330 + j (j < 4): val[j], 16-bit limbs of the value | 312, 313: lo, hi |
| public values | 80: root 0..16, `t_0` 16.., `t_1` 32.., `C_0` 48.., `C_1` 64.. | 84: `C_0` 0..16, `C_1` 16.., `cm'_0` 32.., `cm'_1` 48..; 64, 65: value_in mod 2^25, floor(value_in / 2^25); 66, 67: value_out the same way; 68..84 context |

**Order of refusals.** A has no values: its order is that of 7.1 without rule 2. In B the values come before everything else, the size included: value_in or value_out of 2^49 or more is `VALUE_RANGE`, whatever the proof; then `SIZE`, then 7.1 from rule 3 on. (Kind 1 looks at the size first.) The context is in no constraint.

**Selectors.** R0 to IN_SLOT as in 4.3, period 32. The others have the period of the table, 1 at these rows, else 0; `(s, r)` is row `32s + r`, I = 31i.

| A | rows |
|---|---|
| K_TAP, K_TAG, K_NOTE | (I, 2); (I+1, 2); (I+2, 2) |
| K_NODE | (I+3+l, 2), l = 0..27 |
| TAP_R1, TAG_R1, NOTE_R1 | (I, 1); (I+1, 1); (I+2, 1) |
| T0, T1 | (1, 1); (32, 1) |
| C0, C1 | (0, 31); (31, 31) |
| TAG_END | (I+1, 31) |
| CLIMB | (I+2, 31) and (I+3+l, 31), l = 0..26 |
| TREE_END | (I+30, 31) |
| KEEP_B | all except 2047 |
| KEEP_IN | all except 991 and 2047 |

| B | rows |
|---|---|
| K_TAP; K_NOTE | (0, 2), (1, 2); (2, 2), (3, 2) |
| END0..END3 | (j, 31) |
| SIGN | value 1 at (0, 1), (1, 1), value -1 at (2, 1), (3, 1) |
| FIRST, LAST | 0; 127 |

**Constraints of A,** 787, in this order.

1. (602) Section 4.4 A to E, with these changes: in A.2 the two columns are dir = 328 and real = 329; in C.6 the pairs are (K_TAP, K_tap), (K_TAG, K_tag), (K_NOTE, K_note), (K_NODE, K_node), in this order; C.7 is left out.
2. For x in 0..15 (10 each), with `M(y) = column 280+y`, `dig = column 256+x`:
   `KEEP_B (b'[x] - b[x])`; `TAP_R1 (M(x) - b[x])`; `TAG_R1 (M(16+x) - b[x])`;
   `T0 (M(x) - pub[16+x])`; `T1 (M(x) - pub[32+x])`; `C0 (dig - pub[48+x])`; `C1 (dig - pub[64+x])`;
   `TAG_END (M'(x) - dig)`; `CLIMB ((1 - dir')(M'(x) - dig) + dir' (M'(16+x) - dig))`; `TREE_END (real (pub[x] - dig))`
3. For j in 0..3: `(TAP_R1 + NOTE_R1) (M(16+j) - val[j])`; `KEEP_IN (val'[j] - val[j])`
4. (15) for i in 49..63: `NOTE_R1 col_i`
5. `NOTE_R1 ((1 - real)(M(16) + M(17) + M(18) + M(19)))`; 6. `KEEP_IN (real' - real)`

*`b` stands in one set of columns that never changes, so both notes and both taps have the same. On row 1 the message words stand in their own order. The four limbs in 5 are below 2^16, so their sum is 0 only if all are.*

**Constraints of B,** 653, in this order.

1. (568) Section 4.4 A to E, without A.2; in C.6 the pairs are (K_TAP, K_tap), (K_NOTE, K_note); C.7 is left out.
2. For x in 0..15, j in 0..3 (j fastest): `ENDj (dig - pub[16j+x])`
3. (15) for i in 49..63: `R1 col_i`
4. for (S, V) as in 32 of section 4.4: `FIRST S`; `(1 - LAST)(S' - S) - SIGN V`
5. with `y = k[0][0] + k[0][1] - 2`: `LAST (pub[64] - pub[66] + lo - 2^25 y)`, `LAST (pub[65] - pub[67] + hi + y)`

**Cells that are free:** in every slot a and c in rows 0, 1; k in rows 0, 1, 2, 31, except k[0][0] and k[0][1] in row 127 of B; in A also dir, except in row 0 of a NODE slot. In the idle slots of A any compression may stand.

### 12.3 Numbers that differ from sections 5 to 7

| | section | payment (kind 1) | A | B |
|---|---|---|---|---|
| start of the transcript, `tagged(...)` | 6 | pool-proof-v1 | pool-spend-half-v2 | pool-tap-half-v2 |
| largest proof, bytes | 7.1 | 174,080 | 174,080 | 153,600 |
| log2 of rows, `n` | | 11 | 11 | 7 |
| height, `n + 1` | 7.1 | 12 | 12 | 8 |
| columns, `w` (fields 4, 5) | 5 | 333 | 334 | 314 |
| public values absorbed | 7.2 | 102 | 80 | 84 |
| fold rounds, `f` (fields 12, 13, 15) | 5, 7.2 | 3 | 3 | 2 |
| final polynomial (field 16) | 5 | 8 | 8 | 4 |
| queries | 7.2 | 36 | 36 | 40 |
| work before the queries | 7.2 | 20 | 20 | 12 |
| bits of a query, `n + 6` | 7.2 | 17 | 17 | 13 |
| claimed values, `90 + 2(w + 5)` | 7.5 | 766 | 768 | 728 |

Where section 7 has a number that follows from these, put: 2048 -> `2^n`; g(11) -> g(n); g(14) -> g(n+3); g(17), depth 17 -> g(n+6), n+6; `14 - 3r` -> `n + 3 - 3r`; rounds r = 0..f-1; 822 -> the number of constraints less one. Row widths of the trace tree: w + 5. The work of 14 bits before gamma and 8 bits before each fold stays.

Constant seeds of the transcript:

    SPEND STARK (197 bytes)
      0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000c4a323a755f26b09cdc4f200d70c1888bec8392b92b770d43e7e8a36396648c94
      0000006000000008000000000000000c00000008000000000000000b00000008000000000000014e0000000800000000
      0000000000000008000000000000001a0000000800000000000000080000000800000000000000010000000800000000
      0000000080
    SPEND PCS (269 bytes)
      0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000ae89007c9f862a33c27d97509ab550316f85919b3583974361c49be157efb69cf
      000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000
      000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000
      000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000
      0000000100000008000000000000000100000008000000000000000180
    SPEND FRI (161 bytes)
      0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000
      000000000000000000000000000000060571ce9ff06a1ab2d6f98140bc7423a015d43dc4d99b4daf3df769f02b3bb62b
      0000003c0000000800000000000000050000000800000000000000030000000800000000000000030000000800000000
      0000000300000008000000000000000380

    TAP STARK (197 bytes)
      0170332d756e692d737461726b0000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000c07d7e5b4268ac1ed23ea153a726b1e3567405ba710b70c730c230ce3af51b9dd
      0000006000000008000000000000000800000008000000000000000700000008000000000000013a0000000800000000
      000000000000000800000000000000130000000800000000000000080000000800000000000000010000000800000000
      0000000080
    TAP PCS (269 bytes)
      0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000adc4c0b46e4fcad4b5452cc87e05c261aedc703de6b2d653219f0942352e8f280
      000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000
      000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000
      000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000
      0000000100000008000000000000000100000008000000000000000180
    TAP FRI (149 bytes)
      0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000
      00000000000000000000000000000006f9b84b5deb88b2afd1af777d1ed933e5ac20e60302f2267c74599154226a0893
      000000300000000800000000000000050000000800000000000000030000000800000000000000030000000800000000
      0000000380

In 7.3 and 7.5 this also means: `rev(i, 17)` -> `rev(i, n + 6)`; the final polynomial is taken at `g(n+6)^rev(i, n+6)`, with i now below 2^8 in A and 2^7 in B.

**Order inside a line of 12.2.** "For x (10 each)" means all ten for x = 0, then all ten for x = 1. A.3: for each j first the tie to the message, then KEEP_IN. B.4: `FIRST S` and the running sum for lo, then both for hi. C.6 of A: all four pairs before C.8, for each l, h.

### 12.4 Strength

The same arithmetic as in PRIVATE-POOL.md, Strength, for the smaller table and the other numbers of B.

| What is assumed | payment (kind 1) | A | B |
|---|---|---|---|
| bound of 2020 (BCIKS20, Theorem 8.3, m = 3): batching / each fold / queries | 106.4 / 107.2 / 102.0 | 106.4 / 107.2 / 102.0 | 114.5 / 115.2 / 103.1 |
| **the same, together** | **101.8** | **101.8** | **103.1** |
| the same with the best m | 101.9 (m = 4) | 101.9 (m = 4) | 106.2 (m = 5) |
| up to the Johnson bound, by Plonky3's calculator | 109 | 109 | 111 |
| unique decoding only: `queries * log2(2 / (1 + 1/32)) + work` | 54.4 | 54.4 | **50.2** |

The standard for these notes is at least 100 bits by the bound of 2020, and A and B both meet it. By that bound B is a little stronger than A. **By unique decoding alone B is 4.2 bits weaker** than A and than the old proof: four queries more (3.8 bits) do not make up for 8 bits less work. Neither figure of that line is a claim of security for any of the three proofs; it is what would be left if the bound of 2020 were wrong. The two halves of one payment together: 101.3 bits (m = 3), 50.1 by unique decoding. A second, independent count (VERIFY2-QUESTIONS.md, Strength, branch `verify-selfname`) finds the same terms; it gives the weakest single term at the best m, 103.8 for A and 107.4 for B, where this table adds the failures of all terms.

### 12.5 Trace for paid checking

`trace_halves(key, statement, A, B) -> (accepted, digest)`. SHA3-256 of the concatenation of

1. the 20 bytes `"BHRAM2 pool trace v2"`, `key` (32 bytes), the length of `statement` (u32 LE), `statement`: the 276 bytes of section 1a (212 bytes of kind 2, then `C_0`, `C_1`);
2. for A: its items, then its check number, one byte;
3. only if that number is 255, for B: its items, then its check number.

Items and check numbers are those of 7.7, with the numbers of 12.3: in A 36 query indices, 36 leaves for each tree, f before and after each of three folds; in B 40, 40, and f before and after each of two folds, betas and fold trees r = 0, 1. The final comparison comes after all queries. In B a value of 2^49 or more is check number 0, as every failure of 7.1. A statement of any other length than 276 gives, after part 1, the single byte 0. `accepted` is true exactly when both numbers are 255.

Vectors: `private-vectors/halves/trace.json`, key `00 01 .. 1f`: two good pairs, two pairs of halves that do not belong together, a pair in the wrong places, a bad A, a bad B. They were computed by `tools/spec_check.py` from this text.

### 12.6 Test vectors

`docs/private-vectors/halves/vectors.json`: `keys` (K_tag, K_tap); `proofs`, each with `half` (spend or tap), file, statement and expected answer; `damage`, for each half a list of single bytes to change by xor in a named file, with the expected answer. Every valid proof is damaged in about 40 places. `verify2-damage.json`, by the author of the second verifier: 3,064 more single changed bytes in the four valid proofs, as `[place, xor, answer]`. `tools/spec_check.py` follows this text and gives the same answers.
