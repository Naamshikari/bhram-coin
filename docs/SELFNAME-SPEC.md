# Arming proof of the self-naming note: specification for an independent verifier

Written so that someone who has never seen `crates/bhram-selfname` or Plonky3's verifier can write a second verifier that gives the same answer to every byte string. Every rule that refuses a proof is here, including those that only fix the form. What the note is for: [SELFNAME.md](SELFNAME.md).

Not to be read before you are done: `crates/bhram-selfname/src/{circuit,trace,proof}.rs` and `crates/bhram-selfname/tools/spec_check.py`. The last is the author's own transcription of this text into Python; that it agrees with the program on all vectors is the evidence that this document is complete. Where text and program disagree, one of them has a bug: report it, do not adjust to either.

The proof system is the private pool's (PRIVATE-SPEC.md, `bhram-verify2`), with another statement, other sizes and other constants. Whoever wrote the second verifier of the pool can use its field, transcript, tree and folding code. This text stands alone all the same; what differs is listed in section 9. [P3] marks the format of **Plonky3 0.8.0**, all crates exactly 0.8.0. The circuit has had no outside review.

**Ranges.** `a..b` means a, a+1, ..., b-1 everywhere in this text: b is not in it.

## 1. Task

    verify(statement, proof bytes) -> ACCEPT or a reason

| Statement field | type |
|---|---|
| r | 32 bytes |
| bond_root | 32 bytes |
| tag | 32 bytes |
| epoch | u32 |
| context | 32 bytes |

Accepting means, except with negligible chance: the prover knows a secret `s`, values `x[i][0]` for i in 0..77, a slot `j` in {0, 1} and a path, such that

1. with `x[i][1] = x[i][0] + s`, `L[i][b] = Leaf(x[i][b], i, b)`, `h_0 = K_chain`, `h_{i+1} = BK(h_i, L[i][0] || L[i][1])`: `r = h_77`;
2. `B = Bond(s)` is a leaf of the tree of depth 20 with root `bond_root`;
3. `tag = Tag(s, epoch, j)`.

The point is the one `s` in all three: whoever later learns both `x[i][0]` and `x[i][1]` for any i subtracts them, gets `s`, and with it the bond. `+` works on 32 bytes read as 16 limbs of 16 bits, little-endian, each limb mod 2^16 without carry to the next.

Not part of the proof, checked by the ledger: that the root is known and not too old, that epoch is the present one, that `tag` and `r` are new.

**Hashes.** `BK(key, m)` is BLAKE3 in keyed mode, 32 bytes out. `m` is always 64 bytes, so each is one compression. `u32` is 4 bytes LE.

    K_x              = BLAKE3 derive_key(context = "BHRAM2 bhram-testnet-4 selfname v1 x", empty input)
    Leaf(x, i, b)    = BK(K_leaf, x || u32 i || u32 b || 24 zero bytes)
    Bond(s)          = BK(K_bond, s || 32 zero bytes)
    parent(l, r)     = BK(K_node, l || r)
    Tag(s, e, j)     = BK(K_tag,  s || u32 e || u32 j || 24 zero bytes)

x is `leaf`, `chain`, `bond`, `node` or `tag`; the network name is part of the string. At level i of the tree the node is the left child if bit i of the bond's position is 0. The position is known to the prover alone; it is in no field of the statement, and its bits are the 20 path bits of 4.1. `selfname-vectors/vectors.json` lists the five keys and one hash for each.

`tagged(tag, parts...)` = SHA3-256 of `"BHRAM2"` followed by, for each of `"bhram-testnet-4"`, tag, parts: length as u64 LE, then the bytes.

**From a note to the statement.** The context is `tagged("selfname context", genesis hash, record)`, with

    record = r (32) | value (u64 LE) | epoch (u32 LE) | tag (32) | tap_key (32) | refund_owner (32)

r, tag and epoch of the statement are those of the record; bond_root stands beside it. One example is under `note` in `vectors.json`.

## 2. Fields

- `p = 2^31 - 2^27 + 1 = 0x78000001`.
- `E = F_p[X]/(X^5 - 2)`. An element is `(c0, c1, c2, c3, c4)`, `c0` the constant.
- [P3] **Byte form of a field element**, everywhere (proof, tree leaves, transcript): the 4 bytes LE of `v * 2^32 mod p`. Reading: the u32 must be `< p`, then multiply by `2^-32 mod p`. An element of E is its five coefficients in order, 20 bytes.
- `g(k) = 0x1A427A41 ^ (2^(27-k))`, of order `2^k`. `rev(i, k)` reverses the k low bits of i. The coset shift is 31.

## 3. Public values

66 field elements. A digest gives 16 limbs: bytes `2i, 2i+1` as u16 LE.

| index | |
|---|---|
| 0..16 | r |
| 16..32 | bond_root |
| 32..48 | tag |
| 48, 49 | epoch, low and high 16 bits |
| 50..66 | context |

Every statement has public values; there is no value to refuse. The context is in no constraint: it enters the transcript, so another context gives other challenges.

## 4. Statement as polynomials

A table of 8192 rows and 377 columns over F_p. 256 slots of 32 rows; a slot computes one `BK`. `[cur]` is a row, `[next]` the row after it (after 8191 comes 0; no constraint is active across that step).

### 4.1 Columns

| columns | name | meaning |
|---|---|---|
| 32l + i, l<4, i<32 | b[l][i] | bits |
| 128 + 32l + i | d[l][i] | bits |
| 256 + 2l + h, h<2 | a[l][h] | 16-bit limbs (h=0 low) |
| 264 + 2l + h | c[l][h] | limbs |
| 272 + 2l + h | k[l][h] | carries: 0, 1 or 2 |
| 280 + 2w + h, w<16 | m[w][h] | message words, limbs |
| 312 + j, j<16 | nk[j] | chain value, the key of the next CHAIN slot |
| 328 | dir | path bit: on row 0 of the NODE slot of level l, bit l of the bond's position (1: the digest below goes into words 8..16) |
| 329 + j, j<16 | s[j] | the secret, the same in all rows |
| 345 + j, j<16 | hold[j] | L[i][0], kept while L[i][1] is computed |
| 361 + j, j<16 | xc[j] | carries of x[i][0] + s |

### 4.2 Slots

| slot | computes |
|---|---|
| 3i, i < 77 | LEAF0(i) = Leaf(x[i][0], i, 0) |
| 3i + 1 | LEAF1(i) = Leaf(x[i][1], i, 1) |
| 3i + 2 | CHAIN(i) = BK(h_i, L[i][0] then L[i][1]) |
| 231 | BOND |
| 232 + l, l < 20 | NODE, level l |
| 252 | TAG |
| 253, 254, 255 | not used: a BK with key K_leaf of any message |

In a slot: row 0 holds the bits of message words 0..8 (word w in columns 32w..32w+32), row 1 of words 8..16 (word w in the 32 columns from 32(w-8) on). Row 2 is BLAKE3's starting state, rows 3..31 the state after each of 28 half-rounds, row 31 the digest: words 0..3 as limbs in a, 4..7 in c, bits of words 0..3 in d, and in b the bits of state words v0..v3 before the final xor.

A half-round does half of four G functions side by side: `a' = a+b+m; d' = (d^a') >>> r1; c' = c+d'; b' = (b^c') >>> r2`, (r1,r2) = (16,12) in half-rounds 0 and 2 of a round, (8,7) in 1 and 3. Half-rounds 0, 1 are the column step, 2, 3 the diagonal step. Lane l stores the outputs of the l-th G. So after a column step lane l holds v[l], v[4+l], v[8+l], v[12+l]; after a diagonal step v[l], v[4+(l+1)%4], v[8+(l+2)%4], v[12+(l+3)%4]. Row 2 is stored the second way.

    PERM  = 2 6 3 10 7 0 4 13 1 11 12 5 9 14 15 8      (new word i = old word PERM[i])
    TAKES = [0 2 4 6] [1 3 5 7] [8 10 12 14] [9 11 13 15]  (word used by lane l in half-round h)
    IV    = 6A09E667 BB67AE85 3C6EF372 A54FF53A
    TAIL  = 0, 0, 64, 27      (counter, counter, length, CHUNK_START+CHUNK_END+ROOT+KEYED_HASH)

The message is permuted after each of the 7 rounds, the last included. `AFTER[w]` is the place of original word w after seven permutations.

### 4.3 Selectors

Fixed columns known to both sides, 1 at the listed rows, else 0. The first nine have period 32, the others 8192. `(s, r)` is row `32s + r`; i runs over 0..77, l over the 20 levels 0..20.

| name | rows |
|---|---|
| R0, R1, R2 | 0; 1; 2 |
| H0, H1, H2, H3 | Hj: r in 2..30 with (r-2) mod 4 = j |
| KEEP_M | 0..31 except those of H3 |
| FIN | 30 |
| K_LEAF | (3i, 2), (3i+1, 2), (253, 2), (254, 2), (255, 2) |
| K_CHAIN | (3i+2, 2) |
| K_BOND, K_NODE, K_TAG | (231, 2); (232+l, 2), l < 20; (252, 2) |
| LEAF_R1 | (3i, 1), (3i+1, 1) |
| LEAF_I | value i at (3i, 1) and (3i+1, 1) |
| LEAF_B | value 1 at (3i+1, 1) |
| LEAF0_END, LEAF1_END | (3i, 31); (3i+1, 31) |
| KEEP_HOLD | (3i+1, r), r in 0..31 |
| CHAIN_END | (3i+2, 31) |
| LAST_CHAIN | (230, 31) |
| KEEP_NK | all except (3i+2, 31) and 8191 |
| KEEP_S | all except 8191 |
| FIRST | 0 |
| BOND_R1, BOND_END | (231, 1); (231, 31) |
| NODE_END | (232+l, 31), l < 19 |
| TREE_END | (251, 31) |
| TAG_R1, TAG_END | (252, 1); (252, 31) |

The value of a selector with period n at a point z in E is that of the polynomial S of degree < n with `S(g(log n)^r) = value at row r`, taken at `z^(8192/n)`:

    S(y) = (y^n - 1)/n * sum over r of value_r * w^r / (y - w^r),   w = g(log2 n)

### 4.4 Constraints

966, in this order. **Order and sign matter**: they are combined with powers of a challenge (section 7.6). Each is a polynomial of degree at most 3 in the columns and selectors that must be 0 on all rows. `pack_h(x) = sum_{i<16} 2^i x[16h+i]`, `x xor y = x + y - 2xy`, `limb_h(W)` = bits 16h..16h+15 of W. Plain names are [cur], primed [next]. "For l, h" means h runs fastest.

**A. Ranges.**

1. (256) for i in 0..256: `col_i (col_i - 1)`
2. (17) `dir (dir - 1)`; then for j in 0..16: `xc[j] (xc[j] - 1)`
3. (8) for i in 0..8: `K (K-1)(K-2)`, K = column 272+i

*Every bit is a bit and every carry 0, 1 or 2, on all rows, so later sums cannot wrap.*

**B. Message.**

4. (32) for w in 0..16, h: `R * (m[w][h] - pack_h(bits))`, R = R0 and bits = the 32 columns from 32w on for w < 8; R1 and the 32 columns from 32(w-8) on for w >= 8
5. (64) for w, h: `KEEP_M (m'[w][h] - m[w][h])`, then `H3 (m'[w][h] - m[PERM[w]][h])`

*Words are true 32-bit numbers, and the same message is used in all rounds.*

**C. Starting state.** For l in 0..4, h (12 each, 96 in all), with q = 4 + (l+1)%4:

6. for the pairs (K_LEAF, K_leaf), (K_BOND, K_bond), (K_NODE, K_node), (K_TAG, K_tag), key words W_0, ..., W_7 read LE: `sel (a[l][h] - limb_h(W_l))`, then `sel (pack_h(b[l]) - limb_h(W_q))`
7. `K_CHAIN (a[l][h] - nk[2l+h])`; `K_CHAIN (pack_h(b[l]) - nk[2q+h])`
8. `R2 (c[l][h] - limb_h(IV[(l+2)%4]))`; `R2 (pack_h(d[l]) - limb_h(TAIL[(l+3)%4]))`

*The key says what is hashed; for the chain it is the value before.*

**D. Half-rounds.** For j in 0..4, l in 0..4; H = Hj. Inputs come from lanes B=l+3, C=l+2, D=l+1 (mod 4) if j=0; B=l+1, C=l+2, D=l+3 if j=2; B=C=D=l otherwise. `w = TAKES[j][l]`. For each of h = 0, 1 three constraints:

9. `H (a'[l][h] - pack_h(A))`, `A[i] = d[D][i] xor d'[l][(i - r1) mod 32]`
10. `H (c'[l][h] - pack_h(C*))`, `C*[i] = b[B][i] xor b'[l][(i - r2) mod 32]`
11. `H (a[l][h] + pack_h(b[B]) + m[w][h] + (k'[l][0] if h=1) - a'[l][h] - 2^16 k'[l][h])`

then, with `u_h = c[C][h] + pack_h(d'[l]) - c'[l][h]` and `t = 2^16 u_1 + u_0`:

12. `H (u_0 (u_0 - 2^16))`; `H (t (t - 2^32))` (2^32 taken mod p)

*9 and 10 recover a' and c' bit by bit from the two xors, which also proves them 16-bit. 11 is addition with carries. 12 says the low half carries 0 or 1 and the whole sum is off by 0 or 2^32; as all limbs are below 2^16, no other solution exists mod p.*

**E. Digest.** For j in 0..4, h:

13. `FIN (a[j][h] - pack_h(b'[j]))`
14. `FIN (c[(j+2)%4][h] - pack_h(b'[j] xor d'[j]))`
15. `FIN (a'[j][h] - pack_h(d'[j]))`
16. `FIN (c'[j][h] - pack_h(b[(j+3)%4] xor d[(j+1)%4]))`

*Digest word i is v[i] xor v[i+8].*

**F. Links.** For x in 0..16 (17 each, 272 in all): x is the outer loop, and for each x come all 17 in the order written here, in a line with two the left one first. `dig = column 256+x`. `was(y) = m[AFTER[y div 2]][y mod 2]`. `M(y) = column 280+y` of [cur], `M'(y)` of [next]. `side = (1 - dir')(M'(x) - dig) + dir' (M'(16+x) - dig)`.

17. `KEEP_S (s'[x] - s[x])` *one secret in the whole table*
18. `FIRST (nk[x] - limb_{x mod 2}(word x div 2 of K_chain))`
19. `KEEP_NK (nk'[x] - nk[x])`
20. `CHAIN_END (nk'[x] - dig)` *the next key is the chain value just made*
21. `LAST_CHAIN (dig - pub[x])` *the end is r*
22. `LEAF0_END (M'(x) + 2^16 xc'[x] - was(x) - s[x])` *x[i][1] = x[i][0] + s, limb by limb. All four are below 2^16 and xc is a bit, so this is true over the integers and x[i][1] is the sum mod 2^16*
23. `LEAF0_END (hold'[x] - dig)`
24. `KEEP_HOLD (hold'[x] - hold[x])`
25. `LEAF1_END (M'(x) - hold[x])`; `LEAF1_END (M'(16+x) - dig)` *both leaves are the message of CHAIN(i)*
26. `BOND_R1 (M(x) - s[x])`; `BOND_R1 M(16+x)` *also proves that every s[x] is below 2^16: message limbs are packed bits*
27. `TAG_R1 (M(x) - s[x])`
28. `BOND_END side`; `NODE_END side` *each level feeds the next, on the side the bit says*
29. `TREE_END (dig - pub[16+x])`; `TAG_END (dig - pub[32+x])`

**G. Rest of the messages.**

30. `LEAF_R1 (M(16) - LEAF_I)`; `LEAF_R1 (M(18) - LEAF_B)`; `LEAF_R1 M(17)`
31. (13) for y in 19..32: `LEAF_R1 M(y)`
32. (2) for h: `TAG_R1 (M(16+h) - pub[48+h])` *epoch*
33. (31) for i in 1..32: `TAG_R1 b[1][i]` *row 1 has the bits of words 8 and up; word 9 is the slot, so j < 2*
34. (12) for y in 20..32: `TAG_R1 M(y)`

Count: 256+17+8+32+64+96+128+32+272+3+13+2+31+12 = 966.

### 4.5 Cells that are free, and why that is harmless

No constraint but the ranges of 4.4 A reads them. A second verifier does nothing about it; it is stated because an unconstrained cell is where one looks for a mistake.

| column | free in | where it is read |
|---|---|---|
| a, c (all 16 limbs) | rows 0, 1 of every slot | rows 2..32 |
| k (0, 1 or 2) | rows 0, 1, 2, 31 of every slot | rows 3..31, as k' of the half-round before (11) |
| dir (0 or 1) | every row except row 0 of a NODE slot | row 0 of a NODE slot, as dir' of the row before (28) |
| xc (0 or 1) | every row except row 0 of a LEAF1 slot | row 0 of a LEAF1 slot, as xc' (22) |
| hold | every slot but the LEAF1 slots | LEAF1 slots (23 to 25) |

Slots 253 to 255 hash any message; nothing takes their digest. The chain value stays r after slot 230, by 19, and is not read again. Tests: `every_cell_and_every_constraint_matters` changes every cell by itself, `unused_cells_together` fills all free ones at once with random values.

## 5. Proof bytes [P3]

Encoding is postcard 1.x: a list is its length as an unsigned LEB128 number followed by the items; an option is one byte 0 (nothing) or 1 (then the value); digests are 32 bytes; field elements as in section 2; structures are their fields in order without any marker.

| # | field | content | exact shape |
|---|---|---|---|
| 1 | trace root | list of digests | 1 |
| 2 | quotient root | list of digests | 1 |
| 3 | mask root | option of list of digests | present, 1 |
| 4 | trace at zeta | list of E | 377 |
| 5 | trace at zeta*g(13) | option of list of E | present, 377 |
| 6, 7 | (unused) | two options of lists of E | both absent |
| 8 | quotient chunks at zeta | list of lists of E | 8 of 5 |
| 9 | mask at zeta | option of list of E | present, 5 |
| 10 | extra columns | list(tree) of list(matrix) of list(point) of list of E | mask tree: 1,1,5; trace tree: 1,2,5; quotient tree: 8,1,5 |
| 11 | batch witness | F | |
| 12 | fold roots | list of lists of digests | 4 of 1 |
| 13 | fold witnesses | list of F | 4 |
| 14 | input openings | list(tree) of { rows, salts, hashes } | 3, below |
| 15 | fold openings | list(round) of { siblings, salts, hashes } | 4, below |
| 16 | final polynomial | list of E, constant first | 8 |
| 17 | query witness | F | |
| 18 | height | LEB128 | 14 |
| 19 | (unused witness) | F | 0 |

Trees are always in the order mask, trace, quotient. For 14: `rows` is list(44 queries) of list(matrix) of list of F with row widths mask [10], trace [382], quotient [10 x 8]; `salts` is list(44) of list(matrix) of list of 5 F; `hashes` is a list of digests whose number follows from 7.4. For 15: `siblings` is list(44) of list of E, 7 of them in rounds 0, 1, 2 and 3 in round 3; `salts` is list(44) of list(1) of list of 5 F; `hashes` as before.

Refuse with `ENCODING`: bytes run out; bytes left over; an option byte above 1; a field element not below p; a LEB128 number not in its shortest form or above 2^64-1; a list length above the bytes that remain; a list of roots (1, 2, 3, and each inner list of 12) whose length is not a power of two; field 7 present without 6, field 6 present but empty, or both present with different lengths.

## 6. Transcript [P3]

State: byte buffers `in` and `out`.

    start:        in = tagged("selfname-arm-proof-v1"), 32 bytes; out empty            (BHRAM)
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
      0000000000000000000000000000000c8d1f5330199d5ccd422efc00477e88ba342a6ecf7d88c4145c1834759c66f68e
      0000006000000008000000000000000e00000008000000000000000d0000000800000000000001790000000800000000
      0000000000000008000000000000001f0000000800000000000000080000000800000000000000010000000800000000
      0000000080
    PCS (269 bytes)
      0170332d6672692d70637300000000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000aff91a5babc0fe5d5b140f073e0b4dc2f97b51d8b3617ccef1d1ffb1280bcfeef
      000000a80000000800000000000000030000000800000000000000010000000800000000000000010000000800000000
      000000010000000800000000000000020000000800000000000000080000000800000000000000010000000800000000
      000000010000000800000000000000010000000800000000000000010000000800000000000000010000000800000000
      0000000100000008000000000000000100000008000000000000000180
    FRI (173 bytes)
      0170332d6672690000000000000000000000000000000000000000000000000000000000000000000000000000000000
      0000000000000000000000000000000680581a87dd7f3176992fa5aa83f015e8e63e9af90b8c37dd2b24d8914982d4b0
      000000480000000800000000000000040000000800000000000000030000000800000000000000030000000800000000
      0000000300000008000000000000000300000008000000000000000280

(Derivation, for the curious: version byte 1, name padded with zeros to 62 bytes, name length; Keccak-256 of a text listing the steps; length of the label, u32 BE; the label, each number as length 8, u32 BE, and u64 BE; byte 0x80. `spec_check.py` contains it.)

## 7. Verification

In this order; stop at the first failure.

**7.1 Form.**
1. more than 225,280 bytes: `SIZE`. 2. Parse: `ENCODING`. 3. More than one root in any of fields 1, 2, 3, 12: `SHAPE`. 4. Height is not 14: `HEIGHT`. 5. Anything else in section 5 with another shape, or field 19 not 0: `SHAPE`. (Only the number of `hashes` in 14 and 15 is not known yet; a wrong count is `SHAPE` in 7.4.)

*Height: the prover states it, but the selectors describe exactly 2^13 rows. 14 = 13 + 1 for the masking rows. Roots: Plonky3 0.8.0 accepts further roots and never looks at them; BHRAM refuses them.*

**7.2 Challenges.**

    absorb seed STARK; absorb trace root (32 raw bytes); absorb the 66 public values
    alpha = challenge E
    absorb quotient root, absorb mask root
    zeta = challenge E
    absorb seed PCS; absorb the claimed values, in this order:
        mask at zeta (field 9) then its 5 extra values
        trace at zeta (4) then extra; trace at zeta*g(13) (5) then extra
        quotient chunk i at zeta (8) then extra, i in 0..8
    work(batch witness, 16)
    gamma = challenge E
    absorb seed FRI
    for r in 0..4: absorb fold root r; work(fold witness r, 12); beta_r = challenge E
    absorb the final polynomial (8 elements)
    work(query witness, 20)
    q_0, ..., q_43 = 18 bits each

If `zeta^8192 = 1`: `BAD_CHALLENGE`, before anything after zeta (no way to cause it is known).

*The work before gamma and each beta_r makes trying again for a lucky challenge expensive.*

**7.3 Domains.** Every committed column is a polynomial of degree < 2^14, given at the 2^18 points `x_i = 31 * g(18)^rev(i, 18)`; row i of a tree is the row of values at `x_i`.

**7.4 Trees.** Binary, `node = BLAKE3(left || right)`. The leaf at i is BLAKE3 of, for each matrix in order, its row then its salt, as byte forms. (Leaves are 60, 1548, 480, 180 and 100 bytes long, never 64, so none can pass for a node.) To check opened leaves at indices I (with repeats) against a root in a tree of depth D:

- equal indices must have equal rows and salts, else fail;
- level by level from the leaves: take the present nodes' parents in ascending order; for each, its two children left to right; a child that is not itself present is the next unused digest of `hashes`;
- `hashes` must be used up exactly, else `SHAPE`. How many are needed follows from I alone, so this is decided before any root is compared: a tree with a wrong row and a wrong count gives `SHAPE`;
- the last node must equal the root, else fail.

Of several trees, each is checked completely before the next: a wrong root in the mask tree is reported even if a later tree has a wrong count.

Check the three input trees with D = 18, I = the q_j. Failure is `INPUT_TREE`.

**7.5 Low degree.** Number all claimed values of 7.2 from 0 in the order absorbed (10 + 382 + 382 + 80 = 854). For query index i, with x = x_i:

    f = sum over openings (point z, values v_n numbered n = s, s+1, ...; opened row entries u_n of the same matrix)
        of ( sum_n gamma^n (v_n - u_n) ) / (z - x)

(The trace row is used twice, for zeta and for zeta*g(13), with different numbers.) A zero denominator is `BAD_CHALLENGE`. Then for r = 0, 1, 2, 3, with n = 2^e siblings-and-self and a tree of depth h:

| r | e | n | h |
|---|---|---|---|
| 0 | 3 | 8 | 15 |
| 1 | 3 | 8 | 12 |
| 2 | 3 | 8 | 9 |
| 3 | 2 | 4 | 7 |

    put f at place (i mod n) among the n-1 siblings of this query, the others in order: y_0, ..., y_{n-1}
    i = floor(i / n)
    f = value at beta_r of the polynomial of degree < n that is y_j at  g(h+e)^rev(i, h) * g(e)^rev(j, e)

After the four rounds: `f` must equal the final polynomial at `g(18)^rev(i, 18)` (g(18) and 18 as at the start, although i is now below 2^7), else `FINAL_POLYNOMIAL`. All 44 queries are checked before going on.

Then each fold tree r: depth h, leaves at the reduced indices i of that round, leaf = BLAKE3(y_0, ..., y_{n-1} as byte forms || 5 salts), 180 bytes for n = 8 and 100 for n = 4 (round 3); equal indices must have equal y and salt. Failure is `FOLD_TREE`.

**7.6 Constraints.** Quotient chunk j lives on the coset `s_j * <g(13)>`, `s_j = 31 * g(16)^j`, with vanishing polynomial `Z_j(X) = (X/s_j)^8192 - 1`. With `Q_j = sum_{n<5} (chunk j)[n] * X^n` (X the generator of E, chunk entries themselves in E):

    Q = sum_j Q_j * prod_{k != j} Z_k(zeta) / Z_k(s_j)

Evaluate the 966 constraints C_1, ..., C_966 of section 4 with [cur] = field 4, [next] = field 5 and the selectors at zeta, and combine `C = C_1 alpha^965 + C_2 alpha^964 + ... + C_966`. Require `C = Q * (zeta^8192 - 1)`, else `CONSTRAINTS`. Otherwise `ACCEPT`.

## 8. What the prover adds for secrecy

Not checkable by a verifier, listed so that nobody mistakes it for noise. Every committed column carries as many random rows as real ones (hence degree 2^14). Every tree has 5 extra random columns per matrix and 5 random salts per leaf. The mask tree is one random polynomial over E that joins the batch in 7.5. The quotient chunks are masked by random multiples of their vanishing polynomials that cancel in Q. Plonky3 follows ePrint 2024/1037.

## 9. What differs from the private pool's proof

| | pool | this |
|---|---|---|
| table | 2048 x 333, 64 slots | 8192 x 377, 256 slots |
| constraints, public values | 823, 102 | 966, 66 |
| start of the transcript, three seeds | | other constants |
| rate, points | 1/32, 2^17 | 1/16, 2^18 |
| queries | 36 | 44 |
| work: batch, folds, queries | 14, 8, 20 | 16, 12, 20 bits |
| folding | 3 rounds by 8 | 3 by 8, one by 4 |
| most bytes | 174,080 | 225,280 |
| a refusal for the statement | VALUE_RANGE | none |

## 10. Vectors

`docs/selfname-vectors/vectors.json`: `hashes` (keys and one hash each), `note` (record to context), `proofs` (a file, its statement and the answer) and `changes`: the first proof with one replacement (`at`, `remove`, `insert` in hex, then `zeros` zero bytes) and, if given, another statement. Each names the first reason in the order of section 7. The invalid proofs are made by a prover that follows all rules but the one named. `BAD_CHALLENGE` has no vector: nobody knows how to cause it.

    pip install blake3
    python3 -I crates/bhram-selfname/tools/spec_check.py docs/selfname-vectors
