# Merging proofs: specification (draft, growing with the code)

Written so that someone who has not seen `crates/bhram-recursion` can write a second verifier that gives the same answer to every byte string. Sections marked *draft* may still change; each change is listed at the end. Byte forms and vectors follow once the encoding of proofs is fixed (section 8).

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

## 3. Trees and transcript

All hashing is plain BLAKE3 (32-byte output) of whole 64-bit words (8 bytes LE each), at most 128 words (one chunk) per call, so that a circuit runs it as a chain of compressions.

- `leaf(salt, column) = BLAKE3(salt (4 words) || column)`; `node(l, r) = BLAKE3(l || r)`. A node hashes exactly 8 words; columns never have 4 words, so a leaf never does.
- An opening of a tree of depth D at distinct ascending indices I comes with siblings. Checking goes level by level from the leaves: walk the present nodes in ascending order; if the node's sibling is the next present node, pair them; otherwise take the next unused sibling digest. Parents go up as the next level's present nodes. Every sibling must be used exactly once, and the last node must equal the root.
- `pad(bytes)` = one word with the byte length, then the bytes zero-padded to whole words. The transcript starts with the state `s = BLAKE3(pad(domain) || pad(statement))` (4 words).
- `tag(label, n) = label | n << 8`. Absorbing n words: `s = BLAKE3(s || tag(label, n) || words)`; more than 123 words go in consecutive pieces of 123 (the last shorter), each absorbed so; zero words is one absorb with n = 0.
- Squeeze: `s = BLAKE3(s || tag('C', 0))`. A challenge in F is `(s0, s1, s2)` of a fresh squeeze. Indices: one squeeze gives four, s0 to s3 in order, each masked to its low bits; an absorb or a challenge in F discards the unused ones.
- Grinding by g bits: a nonce is valid if word 0 of `BLAKE3(s || tag('W', 1) || nonce)` has at least g trailing zero bits; then absorb `('W', [nonce])`. A prover takes the smallest; a verifier accepts any valid one.
- A digest or root is absorbed as its 4 words; elements of F as their 3 words each, a vector of them in one absorb.

## 4. Commitment and linear claims (draft)

A *shape* is `log_len` m and levels `(kappa_l, d_l, t_l, g_l)`. `m_l = m - sum_{i<=l} kappa_i`. Level l's code has the `n_l = t_l 2^{d_l}` points omega(0..n_l), at least twice `2^{m_l}`, in t_l *strata* of 2^{d_l} consecutive points; its Merkle tree has `2^{D_l}` leaves, `D_l = ceil(log2 n_l)`, those beyond n_l being 32 zero bytes.

Weights are given as *terms*: a coefficient and one factor `(a_b, c_b)` per variable b (bit b of the index), meaning the vector `coef * prod_b (a_b + c_b p_b)`. Folding the top variable at th multiplies coef by `a + c th` and removes that factor. `eq(r)` has factors `(1 + r_b, 1)`; the basis vector at point x over m variables has factors `(1, 1 + omega(x >> b))`.

A *sum round* on vectors w, f over the top variable: the prover sends `(e0, e2)` of the quadratic `g(X) = sum_i (w_lo + X(w_lo + w_hi))(f_lo + X(f_lo + f_hi))`; then `e1 = claim + e2`; draw th; `claim = e0 + e1 th + e2 th^2`; both vectors become `lo + th (lo + hi)`.

Proof of `<W, T> = claim`:
1. Level 0 table: row i holds `T[i 2^{m_0} + j]`. Each row is encoded on the level's points; column x holds the rows' values at x (one word each); its leaf has a 32-byte salt. Absorb the root `('R', root)`.
2. For each level l:
   1. kappa_l sum rounds (absorb `('r', e0 || e2)`, then th).
   2. (Shapes allow columns of at most 124 words, never 4.) If l is not the last: the folded row f is cut into 2^{kappa_{l+1}} rows; each is encoded per word of F (component e of row i is K row 3i + e), committed, and the root absorbed `('R', root)`. If l is last: absorb `('f', f)` (the row in the clear).
   3. Grind g_l bits.
   4. One index in each stratum: `x_j = j 2^{d_l} + (index below 2^{d_l})`, j < t_l. Open them (ascending).
   5. For each query x, in query order, the folded column `V = sum_i eq(th, i) U_i(x)`, with eq over this level's challenges (the first fixed the top bit of i).
   6. Draw gamma; for the j-th query (j from 1): `claim += gamma^j V_j` and add the basis term at x_j over m_l variables with coefficient gamma^j. The last level does the same.
3. m_J sum rounds on the last row.
4. Accept iff `claim = W~(pt) * f~(pt)`, where pt holds all challenges (bit b at pt[b]) and `W~(pt)` is the sum of all terms at pt, plus the extension of any deferred weights.

## 5. Product constraints (draft)

A circuit: witness of 2^m words z; `z[base] = 1` and `z[base+1..=base+P]` public; 2^c constraints `sum_{i<Q} (A_i z)_g (B_i z)_g = (C z)_g` with sparse matrices over K and 1 <= Q <= 8 pairs.

1. Commit z (section 4, step 1), absorb root.
2. Draw tau in F^c (tau[b] for bit b, drawn in order b = 0, 1, ...).
3. c cubic rounds on `sum_g eq(tau, g)(sum_i a_ig b_ig + c_g)`, starting from claim 0: send `(e0, e2, e3)`, `e1 = claim + e2 + e3`, absorb `('z', ...)`, draw th, `claim = g(th)`.
4. Send `a'_0, b'_0, a'_1, ..., b'_{Q-1}, c'`; refuse unless `claim = eq(tau, rho)(sum a'_i b'_i + c')`, rho the round challenges in bit order. Absorb `('o', ...)`.
5. Draw alpha. The coefficients are `alpha, alpha^2, ..., alpha^{2Q}` for the opened values in order and 1 for c'. The glue's linear value is the sum of coefficient times value; its deferred weights `Gamma = eq(rho, .)^T (sum of coefficient times matrix)`.

## 6. Bit constraints in blocks (draft)

The table is 2^b blocks of 256 words; word j of block u is word `256 u + j`. A *form* is a list of `(word j, shift s, mask m)`; its value on a block is the XOR of `shift(W[j], s) & m`, where shift is left by s for s >= 0 and right by -s otherwise. A *triple* gives three forms (A, B, C) for each constraint word j' < 256. Constraint `(i, j')`: bit i of A, AND bit i of B, equals bit i of C. Every block must satisfy it, and the all-zero block does.

The hash region is the table without its last `2^-s` part (s = 0: the whole table); only its blocks must satisfy the triple, and `ind(y)` is 1 on it and 0 elsewhere. The extension of `eq(r, .) ind(.)` at y is `prod_low e_b (prod_top e_b + prod_top r_b y_b)` with `e_b = 1 + r_b + y_b`, the top s coordinates being the high bits.

Points: `L_i(Z) = sigma_6(Z) / (Z + omega(i))` for i < 64 (1 at omega(i), 0 at the other first 64 points). For a word w, `L(Z)[w] = sum of L_i(Z) over the set bits i of w`. y = j' + 256 u has b + 8 bits.

1. Draw r in F^(b+8).
2. The prover sends `R_0..R_62`: the polynomial `P(Z) = sum_y eq(r, y) ind(y) (L(Z)[A_y] L(Z)[B_y] + L(Z)[C_y])` divided by sigma_6, in monomials. Absorb `('q', R)`. Draw z; refuse if `sigma_6(z) = 0`. `claim = sigma_6(z) R(z)`.
3. b + 8 cubic rounds (as section 5, label 'z') on `sum_y eq(r, y) ind(y)(a_y b_y + c_y)` with `a_y = L(z)[A_y]` and so on; point y* in bit order.
4. Send `(a', b', c')`; refuse unless `claim = (eq ind)~(r, y*) (a' b' + c')`, the extension above. Absorb `('o', ...)`. Draw alpha. `claim = alpha a' + alpha^2 b' + c'`.
5. Split y* into its low 8 coordinates y_lo and high b coordinates y_hi. Define for each bit (i', j) of a block `N(i', j) = sum over forms` of the sides' coefficients (alpha, alpha^2, 1) times `eq(y_lo, j') L_i(z)`, for every term `(j, s, m)` of side A, B or C of row j' and every set bit i of m with `i' = i - s` in 0..64.
6. Eight sum rounds (label 'j') on `sum_j sum_i N(i, j) S_i(j)`, `S_i(j) = sum_u eq(y_hi, u) bit_i(W[256 u + j])`; point l in bit order.
7. Send `s_0..s_63` (absorb `('s', ...)`); refuse unless `claim = sum_i N~(i, l) s_i`.
8. Draw two challenges v, v'. Put `v_n = v` for n < 32 and v' otherwise, and `^n` for raising to the power 2^n. The linear claim on the words: value `sum_n v_n^n sum_i x^i s_i^n`, terms `v_n^n eq(p_n)` for n < 64, where `p_n` is (l, y_hi) with every coordinate raised `^n` (l on the low 8 variables).

## 7. One compression (draft)

`crates/bhram-recursion/src/block.rs` builds the triple. Two 32-bit values share a word (lane 0 in bits 0..32). Words: 0..8 the message before the swap, p; 8..12 chaining value (cv[2k], cv[2k+1]); 12..20 message; 20 counter; 21 (length, flags; bit 63 the swap bit s, which the compression does not read); 22..24 IV0..IV3; round r: 24 + 32 r .. 48 + 32 r majorities and carries in the order the G functions need them, then 8 words of the state; 248..256 the 64-byte output. Rows in that order: first the 8 swap rows `(s broadcast to all bits, p_k + p_{k+4}, m_k + p_k)` and `(..., m_{k+4} + p_{k+4})` for k < 4, the broadcast being the 64 terms `(21, i - 63, bit i)`; then for a three-way sum x + y + m, the majority row `(x + m, y + m, v + m)` and then the carry row; for two-way, the carry row. Carry row of s + y with carries c: `A = ((s + c) & MAIN) + ends`, `B = ((y + c) & MAIN) + ends`, `C = (c + (c >> 1)) & MAIN`, with MAIN all bits but 31 and 63, and ends = `((c >> 1) & bit 31) + ((c << 63) & bit 63)`. Equality rows `(f + w, f + w, 0)`. 240 rows; rows 240..256 empty. The exact forms are listed in the vectors (section 10, to come).

## 8. A whole circuit (draft)

Commit the table; absorb root; section 5 steps 2 to 5 (the glue's zero check and alpha); section 6; draw mu, then lambda. The linear claim: the glue's linear value plus lambda times the claim of section 6 plus `sum_{i<=P} mu^(i+1) z[base + i]` (z[base] read as 1); terms likewise (`mu^(i+1) eq(bits of base + i)`); deferred weights the glue's Gamma. Then section 4 from step 2. A circuit builder puts hash blocks from the start and the constant, the public words and the other glue words, in this order, at the start of the last part.

## 9. Soundness

`crates/bhram-recursion/tools/bits.py` and `Shape::rounds()` compute the error of each round, by unique decoding (BCIKS20, Theorem 4.1), as in docs/FOLD-STAGE2.md.

## 7. To come

Bit constraints for BLAKE3 blocks; the verifier as a circuit; accumulation of the deferred matrix claims; leaf (PRIVATE-SPEC.md 1a); merge, many-child merge, block proof; masks for zero knowledge; byte forms of proofs; vectors.

## Changes

- 23 Dec 2026: first draft (sections 1 to 6); sections 6 to 8 on bits, one compression and the whole circuit.
