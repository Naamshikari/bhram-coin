# Merging proofs: specification (draft, growing with the code)

Written so that someone who has not seen `crates/bhram-recursion` can write a second verifier that gives the same answer to every byte string. Nothing is final before the vectors (section 13) are out; each change is listed at the end.

Labels: integers little-endian; `||` concatenation.

## 1. Fields

- `K = F_2[x]/(x^64 + x^4 + x^3 + x + 1)`. A word (u64) is an element, bit i at x^i. Addition is XOR.
- `F = K[y]/(y^3 + y + 1)`, element `(c0, c1, c2)` = c0 + c1 y + c2 y^2, three words. Challenges lie in F.

## 2. Basis and points

- Cantor basis: `beta_0 = 1`; `beta_i` is the root of `X^2 + X = beta_{i-1}` with bit 0 clear (unique).
- Point number a: `omega(a) = sum of beta_i over the set bits i of a`.
- `sigma_0(X) = X`, `sigma_{j+1} = sigma_j^2 + sigma_j`. Then `sigma_j(omega(a)) = omega(a >> j)`.
- Basis polynomials: `X_p = product of sigma_j over the set bits j of p`. A row f of length 2^m is the polynomial `f^(X) = sum_p f[p] X_p`.
- Encoding at rate 2^-r: the values `f^(omega(x))` for `x < 2^(m+r)`.

## 3. Hashes and transcript

All hashing inside proofs is plain BLAKE3 (32-byte output = 4 words) of whole 64-bit words (8 bytes LE each), at most 128 words (one chunk) per call.

- `leaf(salt, column) = BLAKE3(salt (4 words) || column)`; `node(l, r) = BLAKE3(l || r)`. A node hashes exactly 8 words. A column never has 4 words, so a leaf never hashes 8.
- `tag(label, n) = label | n << 8`, label one ASCII byte. The state `s` is 4 words. Absorbing n words: `s = BLAKE3(s || tag(label, n) || words)`; more than 123 words go in consecutive pieces of 123 (the last may be shorter), each absorbed so with its own n.
- Squeeze: `s = BLAKE3(s || tag('C', 0))`. A challenge in F is `(s0, s1, s2)` of a fresh squeeze. Indices: one squeeze gives four words, s0 to s3 in order; an absorb or a challenge in F discards the unused ones.
- An element of F is absorbed as its 3 words, a list of them in one absorb.
- Domains, as words (8 ASCII bytes, LE): `PRF = "bhr-prf1"`, `FLD = "bhr-fld1"`, `STM = "bhr-stm1"`.

## 4. Systems and proofs

A *system* is what a verifier must know of a circuit besides its matrices:

- a *shape*: `log_len` m (12 to 30) and levels `(kappa_l, d_l, t_l, g_l)`, l = 0 .. J-1: 2^kappa rows folded, t strata of 2^d points, g bits of grinding. `m_l = m - (kappa_0 + ... + kappa_l)`. The code of level l has `n_l = t_l 2^{d_l} >= 2^{m_l + 1}` points omega(0 .. n_l). Its columns have `w_l` words, `w_0 = 2^kappa_0`, `w_l = 3 * 2^kappa_l` after; `w_l + 4 <= 128`, `w_l != 4`. Its tree has depth `D_l = ceil(log2 n_l)`; leaves from n_l on are 32 zero bytes;
- `log_c` (1 to 30): 2^log_c glue constraints; `Q` (1 to 8): products in one constraint;
- `store` (1 to m - 8): the last 2^-store part of the table starts at word `base = 2^m - 2^(m - store)` and holds the glue's words; before it are hash blocks of 256 words.

The table z has 2^m words with `z[base] = 1` and `z[base + 1 ..= base + 4]` the public words h.

**A proof is a list of words**, read from the front in the order in which this text says *read*. Its length follows from the system; refuse any other length. As bytes, a word is 8 bytes LE. Every u64 is a valid word. An element of F is read as 3 words.

Three ways to end a round, given `claim` and what was read, th being the challenge after it:

- *quadratic round*, label L: read `(e0, e2)`; absorb (L, both); draw th; `e1 = claim + e2`; `claim = e0 + e1 th + e2 th^2`.
- *cubic round*, label 'z': read `(e0, e2, e3)`; absorb; draw th; `e1 = claim + e2 + e3`; `claim = e0 + e1 th + e2 th^2 + e3 th^3`.

Rounds fix the highest remaining variable first. A *point* is written in bit order: coordinate b belongs to bit b of an index, so the first challenge is the last coordinate. `eq(p, x) = prod_b (1 + p_b + x_b)`.

## 5. Check of one proof

Input: system, circuit number id (one word), public words h, proof. Output: refusal, or two *open claims* about matrices (section 7) and the last transcript state.

`s = BLAKE3(PRF || id || h0 || h1 || h2 || h3)`. Read the root (4 words), absorb 'R'.

**Glue.** 1. Draw `tau` (log_c challenges, tau_0 first). 2. log_c cubic rounds from claim 0; point rho. 3. Read `a'_0, b'_0, ..., a'_{Q-1}, b'_{Q-1}, c'`; refuse (GLUE) unless `claim = eq(tau, rho) (sum a'_i b'_i + c')`. Absorb 'o'. 4. Draw alpha. `glue = alpha a'_0 + alpha^2 b'_0 + alpha^3 a'_1 + ... + alpha^{2Q} b'_{Q-1} + c'`.

**Bits of the hash blocks.** 5. Draw r (m challenges, r_0 first). 6. Read R_0 .. R_62, absorb 'q', draw zeta. `S = sigma_6(zeta)`; refuse (POINT) if S = 0. `claim = S * sum_i R_i zeta^i`. `L_i = S / (zeta + omega(i))`, i < 64. 7. m cubic rounds; point y. 8. Read `(a, b, c)`; refuse (BITS) unless `claim = I (a b + c)`, where with `cut = m - store`, `e_b = 1 + r_b + y_b`: `I = prod_{b < cut} e_b * (prod_{b >= cut} e_b + prod_{b >= cut} r_b y_b)`. Absorb 'o'. 9. Draw alpha'. `claim = alpha' a + alpha'^2 b + c`. 10. Eight quadratic rounds, label 'j'; point l; the claim left is `T`. 11. Read s_0 .. s_63, absorb 's'. 12. Draw v, v'. Put `v_n = v` for n < 32, else v'. `B = sum_{n<64} v_n^(2^n) sum_{i<64} x^i s_i^(2^n)` (x^i the word 1 << i).

**One linear claim on the table.** 13. Draw mu, then lambda. `claim = glue + mu + mu^2 h0 + mu^3 h1 + mu^4 h2 + mu^5 h3 + lambda B`.

**The levels.** For l = 0 .. J-1:

1. kappa_l quadratic rounds, label 'r', challenges th (in bit order).
2. If l < J-1: read the next root (4 words), absorb 'R'. Else read the row f (2^{m_l} elements of F), absorb 'f'.
3. Read a nonce; refuse (GRINDING) unless word 0 of `BLAKE3(s || tag('W', 1) || nonce)` has g_l trailing zero bits. Absorb 'W' (the nonce).
4. For j < t_l take an index word; its low d_l bits o_j give `x_j = j 2^{d_l} + o_j`.
5. For each j in order read a salt (4 words), the column U (w_l words) and d_l siblings (4 words each), and go up from `leaf(salt, U)`: at step k the current digest is the left child if bit k of o_j is 0. That gives one digest for each stratum. Then `D_l - d_l` steps join them: at each step, if their number is odd, read one more digest and append it; then pair them in order. The last one must be the root of level l (TREE).
6. `V_j = sum_i eq(th, i) U_i`, where U_i is word i for l = 0, and the element of words 3i, 3i+1, 3i+2 after.
7. Draw gamma; `claim += sum_j gamma^{j+1} V_j`.

Then m_{J-1} quadratic rounds, label 'r'. Let X be the point of all rounds of this part, m coordinates, bit order. Read `G` (one element of F). Refuse (TABLE) unless `claim = W f~(X_0 .. X_{m_{J-1} - 1})`, f~ the multilinear extension of the last row and W the sum of

- `mu^{i+1} eq(bits of base + i, X)` for i = 0 .. 4;
- `lambda sum_{n<64} v_n^(2^n) eq(p^(2^n), X)`, p = (l_0 .. l_7, y_8 .. y_{m-1}), the power taken in each coordinate;
- for every query (l, j): `gamma_l^{j+1} prod_{b < m_l} (1 + (1 + omega(x_j >> b)) X_b)`;
- G.

The open claims (each has weights in the four parts of section 7): 

| | columns | rows | m | id | value |
|---|---|---|---|---|---|
| glue | eq(X) | eq(rho) | powers of alpha | the circuit's number | G |
| triple | s_i on bits 0..6, eq(l) on bits 6..14 | L_i on bits 0..6, eq(y_0 .. y_7) on bits 6..14 | powers of alpha' | 0 | T |

## 6. The prover's side of section 5

z satisfies the glue `sum_{i<Q} (A_i z)_g (B_i z)_g = (C z)_g` for every g, and every block before `base` satisfies the triple. Row i of level 0's table is `z[i 2^{m_0} ..]`; the folded row, cut into 2^{kappa_{l+1}} rows of F, each split in three rows of K (component e of row i is row 3i + e), is level l+1's table. A row is encoded on the level's points. Rounds are the sum checks of: `eq(tau, g)(sum a_i b_i + c)`; `eq(r, y) ind(y) (L[A_y] L[B_y] + L[C_y])`, ind = 1 before `base`; `sum_{i'} N(i', j) S_i'(j)`; `<W, z>`. R is `sum_y eq(r, y) ind(y)(L(Z)[A_y] L(Z)[B_y] + L(Z)[C_y])` divided by sigma_6(Z), where `L_i(Z) = sigma_6(Z)/(Z + omega(i))` and `L(Z)[w]` is the sum of L_i(Z) over the set bits i of w. Nothing here binds a verifier.

## 7. The table of all matrices

One table M over K with four indices, low bits first: column (`cols` bits), row (`rows` bits), m (5 bits), id (3 bits). It is given as a list of entries `(m, row, column, k)` for each circuit, sorted, no two at the same place, k != 0.

- Circuit id >= 1: row g is constraint g, the column is the word's index; matrix m = 0 is C, 2i + 1 is A_i, 2i + 2 is B_i.
- Circuit 0 is the triple of the hash blocks: row `i + 64 j'` is bit i of constraint word j', column `i' + 64 j` bit i' of block word j; entries are 1; m = 0, 1, 2 is C, A, B.

A *form* is a list of `(word j, shift s, mask M)`; its value on a block is the XOR of `shift(W[j], s) & M`, left by s for s >= 0, right by -s otherwise. A row of the triple has three forms A, B, C and demands `A & B = C`.

*Weights of a claim* are a product of one factor for each part:

- columns and rows: `low(bits 0..6) * eq(p, the next bits)`, or only `eq(p, ...)` from bit 0; in both cases times the indicator that all bits beyond are 0;
- m: `prod_{k<5} (1 + (1 + a^(2^k)) m_k)`, that is a^m (*powers of a*), or `eq(p)`;
- id: `eq(p)`; for a known number p is its bits.

A claim is true if the sum of M times its weights is its value. *Deciding* claims means computing that sum for each and comparing (MATRIX).

The table's digest is plain BLAKE3 of: "bhr-tab1", cols, rows, number of circuits with circuit 0 (u64 LE each); for each circuit the number of entries (u64 LE), then per entry m (1 byte), row, column (u32 LE), k (u64 LE).

## 8. One compression as a block

`crates/bhram-recursion/src/block.rs` builds the triple. Two 32-bit values share a word (lane 0 in bits 0..32). Words: 0..8 the message before the swap, p; 8..12 chaining value (cv[2k], cv[2k+1]); 12..20 message; 20 counter; 21 (length, flags; bit 63 the swap bit s, which the compression does not read); 22..24 IV0..IV3; round r: 24 + 32 r .. 48 + 32 r majorities and carries in the order the G functions need them, then 8 words of the state; 248..256 the 64-byte output. Rows in that order: first the 8 swap rows `(s broadcast to all bits, p_k + p_{k+4}, m_k + p_k)` and `(..., m_{k+4} + p_{k+4})` for k < 4, the broadcast being the 64 terms `(21, i - 63, bit i)`; then for a three-way sum x + y + m, the majority row `(x + m, y + m, v + m)` and then the carry row; for two-way, the carry row. Carry row of s + y with carries c: `A = ((s + c) & MAIN) + ends`, `B = ((y + c) & MAIN) + ends`, `C = (c + (c >> 1)) & MAIN`, with MAIN all bits but 31 and 63, and ends = `((c >> 1) & bit 31) + ((c << 63) & bit 63)`. Equality rows `(f + w, f + w, 0)`. 240 rows; rows 240..256 empty. A verifier needs only the entries of circuit 0, which come with the vectors.

The glue of each block fixes words 8..12, 20, 21, 22, 23, and 0..8 unless a message word is at home there (it has no other place).

## 9. Folding claims

Input: claims c_0 .. c_{n-1} with values, and the last transcript states of the proofs they come from, in order.

`s = (FLD, 0, 0, 0)`. Absorb 'M': the states' words, then the values' words. Draw beta. `claim = sum_i beta^i value_i`. `cols + rows + 8` quadratic rounds, label 'r'; the point P in the index order of section 7 (columns lowest). Read V. Refuse (FOLD) unless `claim = V sum_i beta^i weights_i~(P)`. The new claim: weights eq(P) in all four parts, value V. It is the *accumulator* (P, V): `3 (cols + rows + 8) + 3` words.

## 10. Statements and circuits

`statement(id, layer, d, acc)`: `s = (STM, 0, 0, 0)`, absorb 'S': id, layer, d (4 words), and for a merge the words of P and V. The state is h. `layer` is the word `x^L` (K, reduced), L the layer.

- **Circuit 1, leaf.** The statement of one payment, kind 1, exactly docs/PRIVATE-SPEC.md sections 1 and 1a: rules 1 to 5, value_in and value_out below 2^49, and d = S1, the keyed hash of the 212 bytes. L = 0, no accumulator.
- **Circuit 2, merge of two leaves.** Has checked two proofs of circuit 1 (section 5) with h_i = statement(1, 1, d_i), and has folded their 4 claims.
- **Circuit 3, merge of two merges.** Has checked two proofs of circuits 2 or 3, each its own choice, both with the same layer word; has folded for each child its glue claim, its triple claim, and its accumulator, in this order: 6 claims.

For both merges: `d = node(d_0, d_1)`, layer = x times the children's, h = statement(own number, layer, d, new accumulator). Since x has order 2^64 - 1 in K and a leaf has layer 1, no proof stands below itself.

Circuits 2 and 3 share one system, circuit 1 has its own. `cols` and `rows` are the largest m and log_c of the two, at least 14.

**Parameters.** Leaf: m = 15, one level (6, 5, 133, 17), log_c = 13, Q = 8, store = 2. Merge: m = 22, levels (6, 12, 133, 17), (4, 8, 133, 17), (3, 5, 133, 17), log_c = 19, Q = 8, store = 4.

## 11. Record and last check

A record: id, L, d, accumulator (merges only), proof. Refuse unless id = 1 and L = 0, or id = 2 and L = 1, or id = 3 and 2 <= L < 64; and unless the accumulator and the proof have their exact lengths. Then h = statement(id, x^L, d, acc), section 5, and decide the glue claim, the triple claim and the accumulator (section 7).

The caller holds the 2^L payments and compares d with the root of the binary tree over their digests S1 (`node` at every step, order kept). An accepted record is never a reason to accept a payment (docs/FOLD-STAGE2.md, rule 1).

## 12. Soundness

`Shape::rounds()` and `tools/bits.py` compute the error of each round by unique decoding (BCIKS20, Theorem 4.1), as in docs/FOLD-STAGE2.md. Sum rounds, the skip (degree 126), alpha, beta, mu (degree at most 16) and the squaring step (degree 2^31 in v and in v') are each below 2^-160.

## 13. To come

Masks for zero knowledge (a leaf made as above may leak its witness: it must not leave the payer's machine); proofs for numbers of payments that are not a power of two; the block proof; vectors with the table of all matrices.

## Changes

- 23 Dec 2026: first draft; bits, one compression, whole circuit.
- 23 Dec 2026, second: the proof is one list of words; every query has its whole path in the stratum; the start binds the circuit's number and four public words; matrices are not evaluated but left as claims; sections 7 and 9 to 11 new.
