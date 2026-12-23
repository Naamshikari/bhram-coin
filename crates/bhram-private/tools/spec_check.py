#!/usr/bin/env python3
"""Checks docs/PRIVATE-SPEC.md against the test vectors.

A verifier written line by line from the specification, in the plainest
form, by the author of the specification. Its purpose is to prove that the
document is complete and says what the program does. It is NOT the second,
independent verifier: whoever writes that one must not read this file.

    pip install blake3
    python3 -I spec_check.py ../../../docs/private-vectors [write-traces]
"""
import json, os, re, sys
from blake3 import blake3

P = 0x78000001
R = 1 << 32
RI = pow(R, -1, P)
W5 = 2
ROOTS = lambda k: pow(0x1A427A41, 1 << (27 - k), P)


class Refuse(Exception):
    pass


# ---- section 2: fields ----
def eadd(a, b): return tuple((x + y) % P for x, y in zip(a, b))
def esub(a, b): return tuple((x - y) % P for x, y in zip(a, b))
def emul(a, b):
    t = [0] * 9
    for i, x in enumerate(a):
        if x:
            for j, y in enumerate(b):
                t[i + j] += x * y
    return tuple((t[i] + W5 * (t[i + 5] if i < 4 else 0)) % P for i in range(5))
def escale(a, k): return tuple(x * k % P for x in a)
def lift(x): return (x % P, 0, 0, 0, 0)
ZERO, ONE = lift(0), lift(1)
def epow(a, n):
    r = ONE
    while n:
        if n & 1: r = emul(r, a)
        a = emul(a, a)
        n >>= 1
    return r
def einv(a): return epow(a, P**5 - 2)
def batch_inv(v):
    acc, pre = ONE, []
    for x in v:
        pre.append(acc)
        acc = emul(acc, x)
    acc = einv(acc)
    out = [None] * len(v)
    for i in reversed(range(len(v))):
        out[i] = emul(acc, pre[i])
        acc = emul(acc, v[i])
    return out


class E:
    """Extension element with operators, for writing constraints."""
    __slots__ = ("v",)
    def __init__(s, v): s.v = v if isinstance(v, tuple) else lift(v)
    def __add__(s, o): return E(eadd(s.v, E.of(o).v))
    __radd__ = __add__
    def __sub__(s, o): return E(esub(s.v, E.of(o).v))
    def __rsub__(s, o): return E(esub(E.of(o).v, s.v))
    def __mul__(s, o): return E(escale(s.v, o)) if isinstance(o, int) else E(emul(s.v, o.v))
    __rmul__ = __mul__
    @staticmethod
    def of(o): return o if isinstance(o, E) else E(o)


# ---- Keccak-256, for the seeds ----
def keccak256(data):
    M = (1 << 64) - 1
    rot = lambda x, n: ((x << n) | (x >> (64 - n))) & M if n else x
    A = [[0] * 5 for _ in range(5)]
    data = bytearray(data) + b"\x01"
    data += bytes(-len(data) % 136)
    data[-1] |= 0x80
    for off in range(0, len(data), 136):
        for i in range(17):
            A[i % 5][i // 5] ^= int.from_bytes(data[off + 8 * i:off + 8 * i + 8], "little")
        r = 1
        for _ in range(24):
            C = [A[x][0] ^ A[x][1] ^ A[x][2] ^ A[x][3] ^ A[x][4] for x in range(5)]
            D = [C[(x - 1) % 5] ^ rot(C[(x + 1) % 5], 1) for x in range(5)]
            A = [[A[x][y] ^ D[x] for y in range(5)] for x in range(5)]
            x, y, cur = 1, 0, A[1][0]
            for t in range(24):
                x, y = y, (2 * x + 3 * y) % 5
                cur, A[x][y] = A[x][y], rot(cur, (t + 1) * (t + 2) // 2 % 64)
            A = [[A[x][y] ^ (~A[(x + 1) % 5][y] & A[(x + 2) % 5][y] & M) for y in range(5)] for x in range(5)]
            for j in range(7):
                r = ((r << 1) ^ ((r >> 7) * 0x71)) % 256
                if r & 2: A[0][0] ^= 1 << ((1 << j) - 1)
    return b"".join(A[i % 5][i // 5].to_bytes(8, "little") for i in range(4))


# ---- section 6: transcript ----
class Transcript:
    def __init__(s, start): s.inp, s.out = bytearray(start), bytearray()
    def absorb(s, b):
        if b:
            s.out = bytearray()
            s.inp += b
    def byte(s):
        if not s.out:
            d = blake3(bytes(s.inp)).digest()
            s.inp, s.out = bytearray(d), bytearray(d)
        return s.out.pop()
    def word(s): return int.from_bytes(bytes(s.byte() for _ in range(4)), "little")
    def base(s):
        while True:
            v = s.word() & 0x7FFFFFFF
            if v < P: return v
    def ext(s): return tuple(s.base() for _ in range(5))
    def bits(s, n): return s.word() & ((1 << n) - 1)
    def work(s, witness, n):
        s.byte()
        s.fe(witness)
        if s.bits(n): raise Refuse("GRINDING")
    def fe(s, v): s.absorb((v * R % P).to_bytes(4, "little"))
    def exts(s, vs):
        for e in vs:
            for c in e: s.fe(c)
    def seed(s, b):
        s.fe(len(b))
        for i in range(0, len(b), 3): s.fe(int.from_bytes(b[i:i + 3], "little"))


BASE = "Algebra(2013265921^1;%s)" % keccak256(b"p3-scalar-basis-v1").hex()
EXT = "Algebra(2013265921^5;%s)" % keccak256(b"p3-power-basis-v1:X^5-2").hex()
def step(h, kind, label, length, tag): return f"{h} {kind} {len(label)} {label} {length} {tag}"
def seed(name, steps, instance):
    n = len(steps)
    width = len(str(n - 1))
    text = f"Plonky3 Fiat-Shamir Transcript ({n} interactions)\n"
    text += "".join(f"{i:0{width}d} {s}\n" for i, s in enumerate(steps))
    label = b"".join((8).to_bytes(4, "big") + v.to_bytes(8, "big") for v in instance)
    pid = bytes([1]) + name + bytes(62 - len(name)) + bytes([len(name)])
    return pid + keccak256(text.encode()) + len(label).to_bytes(4, "big") + label + b"\x80"
A = "Atomic"
def seed_stark(p): return seed(b"p3-uni-stark", [
    step(A, "Message", "trace_commitment", "Scalar", "Opaque"),
    step(A, "Public", "public_values", f"Fixed({p.public})", BASE),
    step(A, "Challenge", "alpha", "Scalar", EXT),
    step(A, "Message", "quotient_commitment", "Scalar", "Opaque"),
    step(A, "Message", "random_commitment", "Scalar", "Opaque"),
    step(A, "Challenge", "zeta", "Scalar", EXT),
    step("Begin", "Protocol", "opening_argument", "None", "Marker"),
    step("End", "Protocol", "opening_argument", "None", "Marker"),
], [p.log + 1, p.log, p.width, 0, p.periodic, 8, 1, 0])
def seed_pcs(p): return seed(b"p3-fri-pcs",
    [step(A, "Message", "claimed_evaluations", f"Fixed({w})", EXT) for w in (10, p.width + 5, p.width + 5, *[10] * 8)] + [
    step(A, "Pow", "batch_pow", "Fixed(14)", BASE),
    step(A, "Challenge", "alpha", "Scalar", EXT),
    step("Begin", "Protocol", "low_degree_test", "None", "Marker"),
    step("End", "Protocol", "low_degree_test", "None", "Marker"),
], [3, 1, 1, 1, 2, 8, *[1] * 8])
def seed_fri(p): return seed(b"p3-fri", [
    step(A, "Message", "commit_phase_commitment", "Scalar", "Opaque"),
    step(A, "Pow", "commit_pow", "Fixed(8)", BASE),
    step(A, "Challenge", "fold_challenge", "Scalar", EXT)] * p.folds + [
    step(A, "Message", "final_poly", f"Fixed({1 << p.final})", EXT),
    step(A, "Pow", "query_pow", f"Fixed({p.work})", BASE),
    step(A, "Challenge", "query_indices", f"Fixed({p.queries})", f"Bits({p.log + 6})"),
], [5, 3] + [3] * p.folds)


class Kind:
    """The numbers in which the circuits differ (section 12.3)."""
    def __init__(s, tag, log, width, periodic, public, queries, work, folds, final, size, table, rules):
        s.tag, s.log, s.width, s.periodic, s.public = tag, log, width, periodic, public
        s.queries, s.work, s.folds, s.final, s.size = queries, work, folds, final, size
        s.table, s.rules, s.rows = table, rules, 1 << log


# ---- section 5: proof bytes ----
class Bytes:
    def __init__(s, b): s.b, s.i = b, 0
    def take(s, n):
        if s.i + n > len(s.b): raise Refuse("ENCODING")
        s.i += n
        return s.b[s.i - n:s.i]
    def count(s):
        v = shift = 0
        while True:
            c = s.take(1)[0]
            v |= (c & 127) << shift
            if c < 128:
                if (shift and c == 0) or v >> 64: raise Refuse("ENCODING")
                return v
            shift += 7
            if shift > 63: raise Refuse("ENCODING")
    def some(s):
        t = s.take(1)[0]
        if t > 1: raise Refuse("ENCODING")
        return t == 1
    def f(s):
        v = int.from_bytes(s.take(4), "little")
        if v >= P: raise Refuse("ENCODING")
        return v * RI % P
    def e(s): return tuple(s.f() for _ in range(5))
    def digest(s): return s.take(32)
    def list(s, item):
        n = s.count()
        if n > len(s.b) - s.i: raise Refuse("ENCODING")
        return [item() for _ in range(n)]
    def opt(s, item): return item() if s.some() else None


def parse(raw):
    r = Bytes(raw)
    def cap():
        c = r.list(r.digest)
        if not c or len(c) & (len(c) - 1): raise Refuse("ENCODING")
        return c
    L = r.list
    p = {}
    p["trace"], p["quotient"], p["random"] = cap(), cap(), r.opt(cap)
    p["local"] = L(r.e)
    p["next"] = r.opt(lambda: L(r.e))
    p["pre"], p["pre2"] = r.opt(lambda: L(r.e)), r.opt(lambda: L(r.e))
    p["chunks"] = L(lambda: L(r.e))
    p["mask"] = r.opt(lambda: L(r.e))
    if p["pre"] == [] or (p["pre2"] is not None and (p["pre"] is None or len(p["pre"]) != len(p["pre2"]))):
        raise Refuse("ENCODING")
    p["extra"] = L(lambda: L(lambda: L(lambda: L(r.e))))
    p["batch_pow"] = r.f()
    p["folds"] = L(cap)
    p["fold_pow"] = L(r.f)
    tree = lambda: (L(lambda: L(lambda: L(r.f))), L(r.digest))
    p["inputs"] = L(lambda: (L(lambda: L(lambda: L(r.f))), tree()))
    p["steps"] = L(lambda: (L(lambda: L(r.e)), tree()))
    p["final"] = L(r.e)
    p["query_pow"] = r.f()
    p["height"] = r.count()
    p["point_pow"] = r.f()
    if r.i != len(raw): raise Refuse("ENCODING")
    return p


def shape(ok):
    if not ok: raise Refuse("SHAPE")
def lens(v, *n):
    """v is a list of n[0] lists of n[1] ... elements."""
    shape(isinstance(v, (list, tuple)) and len(v) == n[0])
    if len(n) > 1:
        for x in v: lens(x, *n[1:])

def check_shape(k, p):
    widths, q = [[10], [k.width + 5], [10] * 8], k.queries
    shape(p["random"] is not None and p["next"] is not None and p["mask"] is not None)
    shape(p["pre"] is None and p["pre2"] is None)
    for c in [p["trace"], p["quotient"], p["random"], *p["folds"]]: shape(len(c) == 1)
    if p["height"] != k.log + 1: raise Refuse("HEIGHT")
    lens(p["local"], k.width); lens(p["next"], k.width); lens(p["chunks"], 8, 5); lens(p["mask"], 5)
    shape(len(p["extra"]) == 3)
    lens(p["extra"][0], 1, 1, 5); lens(p["extra"][1], 1, 2, 5); lens(p["extra"][2], 8, 1, 5)
    shape(p["point_pow"] == 0 and len(p["fold_pow"]) == k.folds)
    lens(p["folds"], k.folds); lens(p["steps"], k.folds); lens(p["final"], 1 << k.final); lens(p["inputs"], 3)
    for sib, (salt, _) in p["steps"]:
        lens(sib, q, 7); lens(salt, q, 1, 5)
    for (rows, (salt, _)), w in zip(p["inputs"], widths):
        lens(rows, q, len(w)); lens(salt, q, len(w), 5)
        for row in rows:
            for m, n in zip(row, w): shape(len(m) == n)


# ---- section 7.4: trees ----
def fbytes(vs): return b"".join((v * R % P).to_bytes(4, "little") for v in vs)
class Trace:
    """7.7: what the checks computed. `items` is None when nobody asks."""
    items = None
    formed = False
def note(*parts):
    if Trace.items is not None: Trace.items += parts
def ebytes(x): return fbytes(x)
def tree_check(root, depth, idx, leaves, hashes, why):
    level = {}
    note(*[blake3(l).digest() for l in leaves])
    for i, leaf in zip(idx, leaves):
        if level.setdefault(i, leaf) != leaf: raise Refuse(why)
    level = {i: blake3(l).digest() for i, l in level.items()}
    it = 0
    for _ in range(depth):
        up = {}
        for i in sorted({k >> 1 for k in level}):
            kids = []
            for k in (2 * i, 2 * i + 1):
                if k in level: kids.append(level[k])
                else:
                    shape(it < len(hashes))
                    kids.append(hashes[it]); it += 1
            up[i] = blake3(kids[0] + kids[1]).digest()
        level = up
    shape(it == len(hashes))
    note(level[0])
    if level[0] != root: raise Refuse(why)


def rev(i, n): return int(format(i, f"0{n}b")[::-1], 2)


def verify(st, raw):
    if len(raw) > PAYMENT.size: raise Refuse("SIZE")
    if st["in"] >> 49 or st["out"] >> 49: raise Refuse("VALUE_RANGE")
    check(PAYMENT, publics(st), raw)


def check(kind, pub, raw):
    if len(raw) > kind.size: raise Refuse("SIZE")
    depth = kind.log + 6
    p = parse(raw)
    check_shape(kind, p)
    Trace.formed = True
    t = Transcript(tagged(kind.tag))
    t.seed(seed_stark(kind))
    t.absorb(p["trace"][0])
    for v in pub: t.fe(v)
    alpha = t.ext()
    note(ebytes(alpha))
    t.absorb(p["quotient"][0]); t.absorb(p["random"][0])
    zeta = t.ext()
    note(ebytes(zeta))
    if epow(zeta, kind.rows) == ONE: raise Refuse("BAD_CHALLENGE")
    g11 = ROOTS(kind.log)
    znext = escale(zeta, g11)
    x = p["extra"]
    # per tree: per matrix: (point, claimed values)
    claims = [[[(zeta, p["mask"] + x[0][0][0])]],
              [[(zeta, p["local"] + x[1][0][0]), (znext, p["next"] + x[1][0][1])]],
              [[(zeta, p["chunks"][i] + x[2][i][0])] for i in range(8)]]
    t.seed(seed_pcs(kind))
    for tree in claims:
        for m in tree:
            for _, vals in m: t.exts(vals)
    t.work(p["batch_pow"], 14)
    batch = t.ext()
    note(ebytes(batch))
    t.seed(seed_fri(kind))
    betas = []
    for c, w in zip(p["folds"], p["fold_pow"]):
        t.absorb(c[0]); t.work(w, 8); betas.append(t.ext()); note(ebytes(betas[-1]))
    t.exts(p["final"])
    t.work(p["query_pow"], kind.work)
    idx = [t.bits(depth) for _ in range(kind.queries)]
    note(*[i.to_bytes(4, "little") for i in idx])
    finals = True

    for (rows, (salt, hashes)), root in zip(p["inputs"], (p["random"], p["trace"], p["quotient"])):
        leaves = [b"".join(fbytes(m) + fbytes(s) for m, s in zip(row, sl)) for row, sl in zip(rows, salt)]
        tree_check(root[0], depth, idx, leaves, hashes, "INPUT_TREE")

    pw, at_z = [ONE], []
    total = sum(len(v) for tr in claims for m in tr for _, v in m)
    while len(pw) < total: pw.append(emul(pw[-1], batch))
    k = 0
    for tr in claims:
        for m in tr:
            for z, vals in m:
                s = ZERO
                for i, v in enumerate(vals): s = eadd(s, emul(pw[k + i], v))
                at_z.append((k, s)); k += len(vals)
    g17 = ROOTS(depth)
    xs = [31 * pow(g17, rev(i, depth), P) % P for i in idx]
    dens = [esub(z, lift(xx)) for xx in xs for z in (zeta, znext)]
    if ZERO in dens: raise Refuse("BAD_CHALLENGE")
    inv = batch_inv(dens)
    fold_rows = [[] for _ in range(kind.folds)]
    for q, i in enumerate(idx):
        cur, c = ZERO, 0
        for tr, (rows, _) in zip(claims, p["inputs"]):
            for m, row in zip(tr, rows[q]):
                for z, vals in m:
                    k, s = at_z[c]; c += 1
                    acc = [0] * 5
                    for a, v in zip(pw[k:k + len(row)], row):
                        for j in range(5): acc[j] += a[j] * v
                    d = esub(s, tuple(a % P for a in acc))
                    cur = eadd(cur, emul(d, inv[2 * q + (z is znext)]))
        note(ebytes(cur))
        for r in range(kind.folds):
            sib = list(p["steps"][r][0][q])
            sib.insert(i % 8, cur)
            i >>= 3
            fold_rows[r].append((i, sib))
            h = depth - 3 - 3 * r
            start = pow(ROOTS(h + 3), rev(i, h), P)
            pts = [start * pow(ROOTS(3), rev(j, 3), P) % P for j in range(8)]
            cur = ZERO
            for j in range(8):
                term, den = sib[j], 1
                for l in range(8):
                    if l != j:
                        term = emul(term, esub(betas[r], lift(pts[l])))
                        den = den * (pts[j] - pts[l]) % P
                cur = eadd(cur, escale(term, pow(den, -1, P)))
            note(ebytes(cur))
        x_end = pow(g17, rev(i, depth), P)
        want = ZERO
        for c in reversed(p["final"]): want = eadd(escale(want, x_end), c)
        finals = finals and want == cur
    if not finals: raise Refuse("FINAL_POLYNOMIAL")
    for r in range(kind.folds):
        salt, hashes = p["steps"][r][1]
        leaves = [fbytes([c for e in row for c in e] + sl[0]) for (_, row), sl in zip(fold_rows[r], salt)]
        tree_check(p["folds"][r][0], depth - 3 - 3 * r, [i for i, _ in fold_rows[r]], leaves, hashes, "FOLD_TREE")

    # quotient from its eight chunks
    g14 = ROOTS(kind.log + 3)
    shifts = [31 * pow(g14, i, P) % P for i in range(8)]
    van = lambda i, pt: esub(escale(epow(pt, kind.rows), pow(shifts[i], -kind.rows, P)), ONE)
    quotient = ZERO
    for i in range(8):
        f = ONE
        for j in range(8):
            if j != i:
                f = emul(f, emul(van(j, zeta), einv(van(j, lift(shifts[i])))))
        v = ZERO
        for b, c in enumerate(p["chunks"][i]):
            v = eadd(v, emul(c, tuple(int(n == b) for n in range(5))))
        quotient = eadd(quotient, emul(f, v))
    acc = ZERO
    for c in kind.rules([E(v) for v in p["local"]], [E(v) for v in p["next"]], selectors_at(kind, zeta), pub):
        acc = eadd(emul(acc, alpha), c.v)
    right = emul(quotient, esub(epow(zeta, kind.rows), ONE))
    note(ebytes(acc), ebytes(right))
    if acc != right: raise Refuse("CONSTRAINTS")


# ---- section 3: public values ----
def tagged(tag, *parts):
    import hashlib
    h = hashlib.sha3_256(b"BHRAM2")
    for b in [b"bhram-testnet-4", tag.encode(), *parts]:
        h.update(len(b).to_bytes(8, "little")); h.update(b)
    return h.digest()
def limbs(d): return [int.from_bytes(d[i:i + 2], "little") for i in range(0, 32, 2)]
def publics(s):
    v = limbs(s["root"])
    for d in s["nf"] + s["cm"]: v += limbs(d)
    v += [s["tree"] & 0xFFFF, s["tree"] >> 16]
    for a in (s["in"], s["out"]): v += [a % 2**25, a >> 25]
    return v + limbs(s["context"])


# ---- section 4: constraints ----
SLOT = "R0 R1 R2 H0 H1 H2 H3 KEEP_M FIN IN_SLOT".split()
WHOLE = ("K_OWNER K_NOTE K_NULL K_NODE OWNER_END NOTE_END NULL_END NODE_END PATH TREE_END NULL_R1 INPUT_R1 "
         "NOTE_R1 SIGN FIRST LAST NULL0 NULL1 OUT0 OUT1 KEEP_NK KEEP_REAL").split()
def slot_table(names):
    s = {n: {} for n in SLOT + names}
    s["R0"][0] = s["R1"][1] = s["R2"][2] = s["FIN"][30] = 1
    for r in range(31):
        s["IN_SLOT"][r] = 1
        if 2 <= r < 30: s["H%d" % ((r - 2) % 4)][r] = 1
        if r not in s["H3"]: s["KEEP_M"][r] = 1
    return s
def selector_table():
    s = slot_table(WHOLE)
    for r in range(2048): s["KEEP_NK"][r] = s["KEEP_REAL"][r] = 1
    for i in (0, 1):
        o = 31 * i
        at = lambda slot, r: 32 * slot + r
        s["K_OWNER"][at(o, 2)] = s["OWNER_END"][at(o, 31)] = 1
        s["KEEP_NK"][at(o, 31)] = 0
        n = o + 1
        s["K_NOTE"][at(n, 2)] = s["NOTE_END"][at(n, 31)] = 1
        s["INPUT_R1"][at(n, 1)] = s["NOTE_R1"][at(n, 1)] = s["SIGN"][at(n, 1)] = 1
        n = o + 2
        s["K_NULL"][at(n, 2)] = s["NULL_R1"][at(n, 1)] = s["NULL_END"][at(n, 31)] = 1
        s["PATH"][at(n, 31)] = s["NULL%d" % i][at(n, 31)] = 1
        for l in range(28):
            n = o + 3 + l
            s["K_NODE"][at(n, 2)] = 1
            if l < 27:
                s["NODE_END"][at(n, 31)] = 1
                s["PATH"][at(n, 31)] = 2 ** (l + 1)
            else:
                s["TREE_END"][at(n, 31)] = 1
                s["KEEP_REAL"][at(n, 31)] = 0
        n = 62 + i
        s["K_NOTE"][at(n, 2)] = s["NOTE_R1"][at(n, 1)] = s["OUT%d" % i][at(n, 31)] = 1
        s["SIGN"][at(n, 1)] = P - 1
    s["FIRST"][0] = s["LAST"][2047] = 1
    s["KEEP_NK"][2047] = s["KEEP_REAL"][2047] = 0
    return s
def selectors_at(kind, zeta):
    out = {}
    whole = [n for n in kind.table if n not in SLOT]
    for names, n in ((SLOT, 32), (whole, kind.rows)):
        z = epow(zeta, kind.rows // n)
        g = ROOTS(n.bit_length() - 1)
        pts = [pow(g, i, P) for i in range(n)]
        inv = batch_inv([esub(z, lift(x)) for x in pts])
        scale = escale(esub(epow(z, n), ONE), pow(n, -1, P))
        for name in names:
            v = ZERO
            for r, c in kind.table[name].items(): v = eadd(v, escale(inv[r], pts[r] * c % P))
            out[name] = E(emul(v, scale))
    return out

IV = [0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A]
TAIL = [0, 0, 64, 27]
PERM = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8]
TAKES = [[0, 2, 4, 6], [1, 3, 5, 7], [8, 10, 12, 14], [9, 11, 13, 15]]
def after():
    at = list(range(16))
    for _ in range(7): at = [at[PERM[i]] for i in range(16)]
    return [at.index(w) for w in range(16)]
AFTER = after()
def key(tag, version=1):
    d = blake3(b"", derive_key_context=f"BHRAM2 bhram-testnet-4 private pool v{version} {tag}").digest()
    return [int.from_bytes(d[i:i + 4], "little") for i in range(0, 32, 4)]

def compression(c, n, s, flags, keys, own):
    """4.4 A to E. `keys`: selector and key words, in order."""
    B, D = (lambda row, l, i: row[32 * l + i]), (lambda row, l, i: row[128 + 32 * l + i])
    A_, C_, K, M, NK = 256, 264, 272, 280, 312
    limb = lambda w, h: (w >> 16 * h) & 0xFFFF
    def pack(h, bit): 
        v = ZERO
        for i in range(16): v = eadd(v, escale(bit(16 * h + i).v, 1 << i))
        return E(v)
    xor = lambda x, y: x + y - 2 * (x * y)
    for i in range(256): yield c[i] * (c[i] - 1)
    for i in flags: yield c[i] * (c[i] - 1)
    for i in range(8): yield c[K + i] * (c[K + i] - 1) * (c[K + i] - 2)
    for w in range(16):
        for h in (0, 1):
            yield s["R0" if w < 8 else "R1"] * (c[M + 2 * w + h] - pack(h, lambda i: c[32 * (w % 8) + i]))
    for w in range(16):
        for h in (0, 1):
            yield s["KEEP_M"] * (n[M + 2 * w + h] - c[M + 2 * w + h])
            yield s["H3"] * (n[M + 2 * w + h] - c[M + 2 * PERM[w] + h])
    for l in range(4):
        for h in (0, 1):
            b, d, kb = pack(h, lambda i: B(c, l, i)), pack(h, lambda i: D(c, l, i)), 4 + (l + 1) % 4
            for name, k in keys:
                yield s[name] * (c[A_ + 2 * l + h] - limb(k[l], h))
                yield s[name] * (b - limb(k[kb], h))
            if own:
                yield s[own] * (c[A_ + 2 * l + h] - c[NK + 2 * l + h])
                yield s[own] * (b - c[NK + 2 * kb + h])
            yield s["R2"] * (c[C_ + 2 * l + h] - limb(IV[(l + 2) % 4], h))
            yield s["R2"] * (d - limb(TAIL[(l + 3) % 4], h))
    for hr in range(4):
        r1, r2 = ((16, 12), (8, 7))[hr % 2]
        for l in range(4):
            sh = {0: (3, 2, 1), 2: (1, 2, 3)}.get(hr, (0, 0, 0))
            lb, lc, ld = ((l + x) % 4 for x in sh)
            w = TAKES[hr][l]
            a_new = lambda i: xor(D(c, ld, i), D(n, l, (i - r1) % 32))
            c_new = lambda i: xor(B(c, lb, i), B(n, l, (i - r2) % 32))
            for h in (0, 1):
                yield s["H%d" % hr] * (n[A_ + 2 * l + h] - pack(h, a_new))
                yield s["H%d" % hr] * (n[C_ + 2 * l + h] - pack(h, c_new))
                t = c[A_ + 2 * l + h] + pack(h, lambda i: B(c, lb, i)) + c[M + 2 * w + h]
                if h: t = t + n[K + 2 * l]
                yield s["H%d" % hr] * (t - n[A_ + 2 * l + h] - 65536 * n[K + 2 * l + h])
            diff = [c[C_ + 2 * lc + h] + pack(h, lambda i: D(n, l, i)) - n[C_ + 2 * l + h] for h in (0, 1)]
            all_ = 65536 * diff[1] + diff[0]
            yield s["H%d" % hr] * (diff[0] * (diff[0] - 65536))
            yield s["H%d" % hr] * (all_ * (all_ - (1 << 32) % P))
    for j in range(4):
        for h in (0, 1):
            f = s["FIN"]
            yield f * (c[A_ + 2 * j + h] - pack(h, lambda i: B(n, j, i)))
            yield f * (c[C_ + 2 * ((j + 2) % 4) + h] - pack(h, lambda i: xor(B(n, j, i), D(n, j, i))))
            yield f * (n[A_ + 2 * j + h] - pack(h, lambda i: D(n, j, i)))
            yield f * (n[C_ + 2 * j + h] - pack(h, lambda i: xor(B(c, (j + 3) % 4, i), D(c, (j + 1) % 4, i))))

def constraints(c, n, s, pub):
    A_, K, M, NK = 256, 272, 280, 312
    DIR, POS, LO, HI, REAL = 328, 329, 330, 331, 332
    keys = [("K_OWNER", key("owner")), ("K_NOTE", key("note")), ("K_NODE", key("node"))]
    yield from compression(c, n, s, (DIR, REAL), keys, "K_NULL")
    B = lambda row, l, i: row[32 * l + i]
    dig = lambda l: c[A_ + l]
    was = lambda l: c[M + 2 * AFTER[l // 2] + l % 2]
    for l in range(16):
        yield s["OWNER_END"] * (n[M + l] - dig(l))
        yield s["OWNER_END"] * (n[NK + l] - was(16 + l))
        yield s["KEEP_NK"] * (n[NK + l] - c[NK + l])
        yield s["NOTE_END"] * (n[M + l] - dig(l))
        side = lambda x: (1 - n[DIR]) * (n[M + l] - x) + n[DIR] * (n[M + 16 + l] - x)
        yield s["NULL_END"] * side(was(l))
        yield s["NODE_END"] * side(dig(l))
        yield s["TREE_END"] * (c[REAL] * (pub[l] - dig(l)))
        for name, base in (("NULL0", 16), ("NULL1", 32), ("OUT0", 48), ("OUT1", 64)):
            yield s[name] * (dig(l) - pub[base + l])
    for i in range(28, 32): yield s["NULL_R1"] * B(c, 0, i)
    yield s["IN_SLOT"] * (n[POS] - c[POS])
    yield s["NULL_END"] * (n[POS] - (was(16) + 65536 * was(17))) + s["NODE_END"] * (n[POS] - c[POS]) + s["PATH"] * n[DIR]
    yield s["TREE_END"] * c[POS]
    for h in (0, 1): yield s["NULL_R1"] * (c[M + 18 + h] - pub[80 + h])
    for l in range(20, 32): yield s["NULL_R1"] * c[M + l]
    for i in range(49, 64): yield s["NOTE_R1"] * c[i]
    for col, lo, hi in ((LO, 0, 25), (HI, 25, 49)):
        v = E(0)
        for i in range(lo, hi): v = v + (1 << (i - lo)) * c[i]
        yield s["INPUT_R1"] * ((1 - c[REAL]) * v)
        yield s["FIRST"] * c[col]
        yield (1 - s["LAST"]) * (n[col] - c[col]) - s["SIGN"] * v
    yield s["KEEP_REAL"] * (n[REAL] - c[REAL])
    carry = c[K] + c[K + 1] - 2
    yield s["LAST"] * (c[LO] + (pub[82] - pub[84]) - (1 << 25) * carry)
    yield s["LAST"] * (c[HI] + (pub[83] - pub[85]) + carry)

PAYMENT = Kind("pool-proof-v1", 11, 333, 32, 102, 36, 20, 3, 3, 174080, selector_table(), constraints)


# ---- section 12: the two halves ----
def spend_table():
    s = slot_table("K_TAP K_TAG K_NOTE K_NODE TAP_R1 TAG_R1 NOTE_R1 T0 T1 C0 C1 TAG_END CLIMB TREE_END "
                   "KEEP_B KEEP_IN".split())
    for r in range(2047):
        s["KEEP_B"][r] = 1
        if r != 991: s["KEEP_IN"][r] = 1
    for i in (0, 1):
        at = lambda slot, r: 32 * (31 * i + slot) + r
        for name, slot, r in (("K_TAP", 0, 2), ("TAP_R1", 0, 1), ("C%d" % i, 0, 31), ("K_TAG", 1, 2),
                              ("TAG_R1", 1, 1), ("T%d" % i, 1, 1), ("TAG_END", 1, 31), ("K_NOTE", 2, 2),
                              ("NOTE_R1", 2, 1), ("CLIMB", 2, 31), ("TREE_END", 30, 31)):
            s[name][at(slot, r)] = 1
        for l in range(28):
            s["K_NODE"][at(3 + l, 2)] = 1
            if l < 27: s["CLIMB"][at(3 + l, 31)] = 1
    return s
def spend_rules(c, n, s, pub):
    A_, M, BL, DIR, REAL, V = 256, 280, 312, 328, 329, 330
    keys = [("K_TAP", key("tap", 2)), ("K_TAG", key("tag", 2)), ("K_NOTE", key("note")), ("K_NODE", key("node"))]
    yield from compression(c, n, s, (DIR, REAL), keys, None)
    for l in range(16):
        yield s["KEEP_B"] * (n[BL + l] - c[BL + l])
        yield s["TAP_R1"] * (c[M + l] - c[BL + l])
        yield s["TAG_R1"] * (c[M + 16 + l] - c[BL + l])
        yield s["T0"] * (c[M + l] - pub[16 + l])
        yield s["T1"] * (c[M + l] - pub[32 + l])
        yield s["C0"] * (c[A_ + l] - pub[48 + l])
        yield s["C1"] * (c[A_ + l] - pub[64 + l])
        yield s["TAG_END"] * (n[M + l] - c[A_ + l])
        yield s["CLIMB"] * ((1 - n[DIR]) * (n[M + l] - c[A_ + l]) + n[DIR] * (n[M + 16 + l] - c[A_ + l]))
        yield s["TREE_END"] * (c[REAL] * (pub[l] - c[A_ + l]))
    for l in range(4):
        yield (s["TAP_R1"] + s["NOTE_R1"]) * (c[M + 16 + l] - c[V + l])
        yield s["KEEP_IN"] * (n[V + l] - c[V + l])
    for i in range(49, 64): yield s["NOTE_R1"] * c[i]
    yield s["NOTE_R1"] * ((1 - c[REAL]) * (c[M + 16] + c[M + 17] + c[M + 18] + c[M + 19]))
    yield s["KEEP_IN"] * (n[REAL] - c[REAL])

def tap_table():
    s = slot_table("K_TAP K_NOTE END0 END1 END2 END3 SIGN FIRST LAST".split())
    for i in range(4):
        s["K_TAP" if i < 2 else "K_NOTE"][32 * i + 2] = 1
        s["SIGN"][32 * i + 1] = 1 if i < 2 else P - 1
        s["END%d" % i][32 * i + 31] = 1
    s["FIRST"][0] = s["LAST"][127] = 1
    return s
def tap_rules(c, n, s, pub):
    A_, K, LO, HI = 256, 272, 312, 313
    yield from compression(c, n, s, (), [("K_TAP", key("tap", 2)), ("K_NOTE", key("note"))], None)
    for l in range(16):
        for i in range(4): yield s["END%d" % i] * (c[A_ + l] - pub[16 * i + l])
    for i in range(49, 64): yield s["R1"] * c[i]
    for col, lo, hi in ((LO, 0, 25), (HI, 25, 49)):
        v = E(0)
        for i in range(lo, hi): v = v + (1 << (i - lo)) * c[i]
        yield s["FIRST"] * c[col]
        yield (1 - s["LAST"]) * (n[col] - c[col]) - s["SIGN"] * v
    carry = c[K] + c[K + 1] - 2
    yield s["LAST"] * (c[LO] + (pub[64] - pub[66]) - (1 << 25) * carry)
    yield s["LAST"] * (c[HI] + (pub[65] - pub[67]) + carry)

SPEND = Kind("pool-spend-half-v2", 11, 334, 26, 80, 36, 20, 3, 3, 174080, spend_table(), spend_rules)
TAP = Kind("pool-tap-half-v2", 7, 314, 19, 84, 40, 12, 2, 2, 153600, tap_table(), tap_rules)

def verify_half(half, v, raw):
    h, two = bytes.fromhex, lambda k: [limbs(bytes.fromhex(x)) for x in v[k]]
    t, c, cm = two("numbers"), two("taps"), two("commitments")
    if half == "spend": return check(SPEND, limbs(h(v["root"])) + t[0] + t[1] + c[0] + c[1], raw)
    a, b = int(v["value_in"]), int(v["value_out"])
    if a >> 49 or b >> 49: raise Refuse("VALUE_RANGE")
    check(TAP, c[0] + c[1] + cm[0] + cm[1] + [a % 2**25, a >> 25, b % 2**25, b >> 25] + limbs(h(v["context"])), raw)

def halves(d):
    idx = json.load(open(os.path.join(d, "vectors.json")))
    for t, k in idx["keys"].items():
        assert blake3(b"", derive_key_context=f"BHRAM2 bhram-testnet-4 private pool v2 {t}").digest().hex() == k
    count = bad = 0
    for v in idx["proofs"]:
        raw = open(os.path.join(d, v["file"]), "rb").read()
        cases = [(v["file"], raw, v["expect"])]
        for c in idx["damage"][v["half"]]:
            if c["file"] == v["file"]:
                at = c["at"]
                cases.append((f"{v['file']} byte {at}", raw[:at] + bytes([raw[at] ^ c["xor"]]) + raw[at + 1:], c["expect"]))
        for name, b, expect in cases:
            count += 1
            try: got = verify_half(v["half"], v["statement"], b) or "ACCEPT"
            except Refuse as e: got = str(e)
            if got != expect:
                bad += 1
                print(f"DISAGREE {name}: vector says {expect}, specification gives {got}")
    print(f"halves: {count} vectors, {bad} disagreements")
    return bad


NUMBERS = {"BAD_CHALLENGE": 1, "SHAPE": 2, "INPUT_TREE": 3, "FINAL_POLYNOMIAL": 4, "FOLD_TREE": 5,
           "CONSTRAINTS": 6, "GRINDING": 7, "ACCEPT": 255}
def traced(run):
    """Items and check number of one proof."""
    Trace.items, Trace.formed = [], False
    try:
        run()
        why = "ACCEPT"
    except Refuse as e: why = str(e)
    items, n = b"".join(Trace.items), NUMBERS[why] if Trace.formed else 0
    Trace.items = None
    return items + bytes([n]), n
def digest(start, key, statement, parts):
    import hashlib
    return hashlib.sha3_256(start + key + len(statement).to_bytes(4, "little") + statement + b"".join(parts)).hexdigest()
def statement_bytes(s):
    n = lambda v, k: int(v).to_bytes(k, "little")
    h = bytes.fromhex
    two = lambda k: b"".join(h(x) for x in s[k])
    out = h(s["root"]) + n(s.get("tree", 0), 4) + two("numbers" if "numbers" in s else "nullifiers") + two("commitments")
    out += n(s["value_in"], 8) + n(s["value_out"], 8) + h(s["context"])
    return out + (two("taps") if "taps" in s else b"")

PAIRS = [("spend-1", "tap-1"), ("spend-2", "tap-2"), ("spend-1", "tap-2"), ("spend-2", "tap-1"),
         ("tap-1", "spend-1"), ("spend-membership", "tap-1"), ("spend-1", "tap-balance")]
def traces(d, write):
    """7.7 against trace.json, 12.5 against halves/trace.json."""
    key, bad = bytes(range(32)), 0
    load = lambda *f: open(os.path.join(d, *f), "rb").read()
    want = json.loads(load("trace.json"))["traces"]
    for v, w in zip(json.loads(load("vectors.json"))["proofs"], want, strict=True):
        part, n = traced(lambda: verify(read(v["statement"]), load(v["file"])))
        got = {"file": v["file"], "check": n, "digest": digest(b"BHRAM2 pool trace v1", key, statement_bytes(v["statement"]), [part])}
        if got != w:
            bad += 1
            print("DISAGREE trace", got, w)
    proofs = {v["file"]: v for v in json.loads(load("halves", "vectors.json"))["proofs"]}
    rows = []
    for a, b in PAIRS:
        a, b = a + ".proof", b + ".proof"
        s = proofs[a]["statement"]
        parts, numbers = [], [None, None]
        for i, (half, f) in enumerate((("spend", a), ("tap", b))):
            part, numbers[i] = traced(lambda: verify_half(half, s, load("halves", f)))
            parts.append(part)
            if numbers[i] != 255: break
        st = statement_bytes(s)
        rows.append({"spend": a, "tap": b, "statement": st.hex(), "checks": numbers,
                     "digest": digest(b"BHRAM2 pool trace v2", key, st, parts)})
    got = {"key": key.hex(), "traces": rows}
    path = os.path.join(d, "halves", "trace.json")
    if write:
        with open(path, "w") as f: f.write(json.dumps(got, indent=2) + "\n")
    elif json.loads(load("halves", "trace.json")) != got:
        bad += 1
        print("DISAGREE halves/trace.json")
    print(f"traces: {len(want)} and {len(rows)}, {bad} disagreements")
    return bad

def read(s):
    h = bytes.fromhex
    return {"root": h(s["root"]), "tree": s["tree"], "nf": [h(x) for x in s["nullifiers"]],
            "cm": [h(x) for x in s["commitments"]], "in": int(s["value_in"]), "out": int(s["value_out"]),
            "context": h(s["context"])}
def answer(st, raw):
    try:
        verify(st, raw)
        return "ACCEPT"
    except Refuse as e: return str(e)

def h_in_text(d, name):
    """The constant as printed in section 6, so that a change of the
    parameters cannot leave an old one in the document."""
    text = open(os.path.join(d, "..", "PRIVATE-SPEC.md")).read()
    return "".join(re.search(r"^ +" + name + r" \(\d+ bytes\)\n((?:\s+[0-9a-f]+\n)+)", text, re.M)[1].split())

def main(d):
    idx = json.load(open(os.path.join(d, "vectors.json")))
    load = lambda f: open(os.path.join(d, f), "rb").read()
    for t, v in idx["hashes"].items():
        assert blake3(b"", derive_key_context=f"BHRAM2 bhram-testnet-4 private pool v1 {t}").digest().hex() == v["key"]
        assert blake3(bytes(range(64)), key=bytes.fromhex(v["key"])).digest().hex() == v["hash_of_bytes_0_to_63"]
    cases = [(v["file"], read(v["statement"]), load(v["file"]), v["expect"]) for v in idx["proofs"]]
    base = cases[0]
    for v in idx["changes"]:
        raw = base[2]
        if "change" in v:
            c = v["change"]
            raw = raw[:c["at"]] + bytes.fromhex(c["insert"]) + bytes(c.get("zeros", 0)) + raw[c["at"] + c["remove"]:]
        cases.append((v["name"], read(v["statement"]) if "statement" in v else base[1], raw, v["expect"]))
    bad = 0
    for name, st, raw, expect in cases:
        got = answer(st, raw)
        if got != expect:
            bad += 1
            print(f"DISAGREE {name}: vector says {expect}, specification gives {got}")
    print(f"{len(cases)} vectors, {bad} disagreements")
    for n, b in (
            (half + n, f(k)) for half, k in (("", PAYMENT), ("SPEND ", SPEND), ("TAP ", TAP))
            for n, f in (("STARK", seed_stark), ("PCS", seed_pcs), ("FRI", seed_fri))):
        print(n, len(b), b.hex())
        if h_in_text(d, n) != b.hex():
            bad += 1
            print(f"DISAGREE seed {n}: the text prints another constant")
    return bad + halves(os.path.join(d, "halves")) + traces(d, "write-traces" in sys.argv)

if __name__ == "__main__": sys.exit(1 if main(sys.argv[1]) else 0)
