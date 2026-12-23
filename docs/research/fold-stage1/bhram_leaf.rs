//! bhram_leaf [seeded | johnson | cube | unique]: BHRAM's pool statement (PRIVATE-SPEC.md section 1) as the leaf of
//! note 000012's recursion, in place of the note's own payment. Two payments are proved, merged, moved and sealed,
//! with times (processor and wall), sizes and peak memory. Written for the fold study of BHRAM; not part of the note.
//!
//! The leaf proves, for two spent notes (each a real note or a dummy of value 0) and two made notes:
//! owner = BK(K_owner, ask || nk), cm = BK(K_note, owner || v || b), nf = BK(nk, cm || pos || tree || 0^24),
//! membership at depth 28 under the root unless dummy (and a dummy has v = 0), made notes cm' = BK(K_note, ...),
//! every value below 2^49, and v0 + v1 + value_in = v0' + v1' + value_out over the integers.
//! Its output is a keyed hash of the public values: root, tree, nullifiers, commitments, value_in, value_out, context.
use prover::{cx::*, hash::*, node::*, shape::Variant, verify::keyed};
use std::time::Instant;

const DEPTH: usize = 28;
/// The keys of PRIVATE-SPEC.md section 1, as in docs/private-vectors/vectors.json.
const K_OWNER: &str = "64ae336487c56e3c3ffbc4505a8fc1843d3b6bcb90e9e1c5078fc7ca4eb892a3";
const K_NOTE: &str = "fd42cb17de17de8b69cf63f0616ee74ab7f7e54dd8cc89cbd96d192a77e5a9b7";
const K_NODE: &str = "af95fb041997bfed6f35b84d6f08ad669054bf3cbc3d1b1368149514e5e97a62";
/// Keys the leaf's output; any fixed public key would do.
const K_STMT: Dg = [0x4248_5241_4d32_7374, 1, 2, 3];
/// Words of one spent note in the private data: ask 4, nk 4, v, b 3, pos, dummy, 28 siblings of 4.
const IN_WORDS: usize = 14 + 4 * DEPTH;
const OUT_WORDS: usize = 8;
/// root 4, tree, value_in, value_out, context 4
const PUB_WORDS: usize = 11;
const DATA: usize = 2 * IN_WORDS + 2 * OUT_WORDS + PUB_WORDS;

fn key(hex: &str) -> Dg {
    let b: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
    std::array::from_fn(|i| u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap()))
}
fn h(k: &Dg, m: [u64; 8]) -> Dg {
    compress64(k, &m, 0, LF)[0]
}
fn hex(d: &Dg) -> String {
    d.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

/// The pool statement for leaves; for every other circuit the hash of its children's outputs, as in `cycle`.
fn code(c: &mut Cx, kids: &[Dv], data: &[u64]) -> Dv {
    if !kids.is_empty() {
        let key = c.cd(&[1, 2, 3, 4]);
        let m: Vec<In> = kids.iter().flatten().map(In::Wire).collect();
        return keyed(c, &key, &m).1;
    }
    let (ko, kn, kd) = (c.cd(&key(K_OWNER)), c.cd(&key(K_NOTE)), c.cd(&key(K_NODE)));
    let (t0, lf) = (c.ck(0), c.ck(LF));
    let zero = Kv::default();
    let p = &data[2 * IN_WORDS + 2 * OUT_WORDS..];
    let root: Vec<Kv> = (0..4).map(|i| c.word(p[i])).collect();
    let tree = c.word(p[4]);
    c.bits(&tree, 0, 32);
    let mut public: Vec<Kv> = root.clone();
    public.push(tree.clone());
    let mut values = vec![];
    let mut nfs = vec![];
    for i in 0..2 {
        let d = &data[i * IN_WORDS..(i + 1) * IN_WORDS];
        let w = |j: usize| In::New(d[j]);
        let (oi, owner) = c.compress(&t0, &lf, &std::array::from_fn(|j| if j < 4 { In::Wire(&ko[j]) } else { w(j - 4) }), None);
        let note_in: [In; 12] = std::array::from_fn(|j| match j {
            0..4 => In::Wire(&kn[j]),
            4..8 => In::Wire(&owner[j - 4]),
            _ => w(j),
        });
        let (ni, cm) = c.compress(&t0, &lf, &note_in, None);
        let v = ni[8].clone();
        c.bits(&v, 0, 49);
        let pos = c.word(d[12]);
        let pbits = c.bits(&pos, 0, DEPTH as u32);
        let place = pos.xor(&tree.scale(1 << 32));
        let null_in: [In; 12] = std::array::from_fn(|j| match j {
            0..4 => In::Wire(&oi[8 + j]),
            4..8 => In::Wire(&cm[j - 4]),
            8 => In::Wire(&place),
            _ => In::Zero,
        });
        let nf = c.compress(&t0, &lf, &null_in, None).1;
        let mut cur = cm.clone();
        for (l, b) in pbits.iter().enumerate() {
            let s: Dg = std::array::from_fn(|k| d[14 + 4 * l + k]);
            cur = c.node(&t0, LF, &kd, &cur, b, &s);
        }
        let dummy = c.bit(d[13] == 1);
        for k in 0..4 {
            let got = c.selk(&dummy, &cur[k], &root[k]);
            c.eqk(&got, &root[k]);
        }
        c.enforcek(&v, &dummy, &zero);
        values.push(v);
        nfs.extend(nf);
    }
    public.extend(nfs);
    let mut made = vec![];
    for j in 0..2 {
        let d = &data[2 * IN_WORDS + j * OUT_WORDS..];
        let inp: [In; 12] = std::array::from_fn(|k| if k < 4 { In::Wire(&kn[k]) } else { In::New(d[k - 4]) });
        let (mi, cm) = c.compress(&t0, &lf, &inp, None);
        c.bits(&mi[8], 0, 49);
        made.push(mi[8].clone());
        public.extend(cm);
    }
    let (vin, vout) = (c.word(p[5]), c.word(p[6]));
    c.bits(&vin, 0, 52);
    c.bits(&vout, 0, 52);
    let add = |c: &mut Cx, x: &Kv, y: &Kv| {
        let (s, carry, _) = c.alu(x, y, &Kv::default());
        c.eqk(&carry, &Kv::default());
        s
    };
    let a = add(c, &values[0], &values[1]);
    let left = add(c, &a, &vin);
    let b = add(c, &made[0], &made[1]);
    let right = add(c, &b, &vout);
    c.eqk(&left, &right);
    public.push(vin);
    public.push(vout);
    for k in 0..4 {
        public.push(c.word(p[7 + k]));
    }
    let ks = c.cd(&K_STMT);
    let m: Vec<In> = public.iter().map(In::Wire).collect();
    keyed(c, &ks, &m).1
}

/// A valid witness: two real notes of values a and b (or dummies of 0), paying out and back.
fn witness(seed: u64, a: u64, b: u64) -> Vec<u64> {
    let (ko, kn, kd) = (key(K_OWNER), key(K_NOTE), key(K_NODE));
    let mut r = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut rnd = || {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        r
    };
    let tree = 3u64;
    let ask: Dg = std::array::from_fn(|_| rnd());
    let nk: Dg = std::array::from_fn(|_| rnd());
    let owner = h(&ko, [ask[0], ask[1], ask[2], ask[3], nk[0], nk[1], nk[2], nk[3]]);
    // Both notes in one tree: siblings drawn for the first, the second is its neighbour.
    let mut data = vec![];
    let sib: Vec<Dg> = (0..DEPTH).map(|_| std::array::from_fn(|_| rnd())).collect();
    let pos0 = (rnd() % (1 << DEPTH)) & !1;
    let blind: [[u64; 3]; 2] = std::array::from_fn(|_| std::array::from_fn(|_| rnd()));
    let cms: Vec<Dg> = (0..2)
        .map(|i| {
            let v = [a, b][i];
            h(&kn, [owner[0], owner[1], owner[2], owner[3], v, blind[i][0], blind[i][1], blind[i][2]])
        })
        .collect();
    let mut root = [0u64; 4];
    for i in 0..2 {
        let pos = pos0 + i as u64;
        let mut path = sib.clone();
        path[0] = cms[1 - i];
        let mut cur = cms[i];
        for (l, s) in path.iter().enumerate() {
            let m = if pos >> l & 1 == 0 { [cur, *s] } else { [*s, cur] };
            cur = h(&kd, std::array::from_fn(|k| m[k / 4][k % 4]));
        }
        root = cur;
        data.extend(ask);
        data.extend(nk);
        data.push([a, b][i]);
        data.extend(blind[i]);
        data.push(pos);
        data.push(0);
        path.iter().for_each(|s| data.extend(s));
    }
    let (vin, fee) = (0u64, 10_000u64);
    let total = a + b + vin;
    let pay = total / 3;
    let vout = fee;
    for (j, v) in [pay, total - pay - vout].into_iter().enumerate() {
        let o: Dg = std::array::from_fn(|_| rnd());
        data.extend(o);
        data.push(v);
        data.extend([rnd(), rnd(), j as u64]);
    }
    data.extend(root);
    data.extend([tree, vin, vout]);
    data.extend([rnd(), rnd(), rnd(), rnd()]);
    assert_eq!(data.len(), DATA);
    data
}

fn cpu() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit(')').next().unwrap().split_whitespace().collect();
    (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
}
fn peak_mb() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with("VmHWM")).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
}

fn main() {
    // The hashes match the pool's: vectors.json gives each key's hash of bytes 0..63.
    let m: [u64; 8] = std::array::from_fn(|i| u64::from_le_bytes(std::array::from_fn(|j| (8 * i + j) as u8)));
    for (k, want) in [
        (K_OWNER, "5f8ccf9ed145050f394f6cad1e3dd367db5de58fdcb7881a78ece8d16915499c"),
        (K_NOTE, "73d1208203f6622b6b6e8dbebfecaae5d0d4b34778092488d04856a50c74e019"),
        (K_NODE, "c84f8d3d420309172d4c2b1aea212edca1a8bf4d650fc768ffdd4640a55c2e08"),
    ] {
        assert_eq!(hex(&h(&key(k), m)), want, "BLAKE3 keyed hash differs from the pool's vectors");
    }
    println!("keyed hashes equal to the pool's vectors");

    let a: Vec<String> = std::env::args().collect();
    let v = Variant::named(a.get(1).map_or("unique", |s| s)).expect("seeded, johnson, cube or unique");
    let sample = witness(1, 3_000_000, 2_000_000);
    // The relation holds natively, and fails if the balance is off.
    let ok = |d: &[u64]| {
        let mut c = Cx::native();
        code(&mut c, &[], d);
        c.ok
    };
    assert!(ok(&sample));
    let mut bad = sample.clone();
    bad[2 * IN_WORDS + 4] += 1;
    assert!(!ok(&bad), "a made note one unit too large must fail");
    let mut bad = sample.clone();
    bad[14 + 5] ^= 1;
    assert!(!ok(&bad), "a wrong sibling must fail");
    let mut c = Cx::native();
    code(&mut c, &[], &sample);
    println!("relation: {} compressions, {} adders", c.n.hash, c.n.alu);

    let t = Instant::now();
    let consts = Constants::new(&TEST_TAG_CV);
    let frames = Frames { specs: sixteen_at(v), consts };
    let lay = |s: &Spec| {
        let (mut c, ports) = frames.setup(s.id);
        if !s.passes {
            Gadget { code: &code, data: &sample }.fill(&mut c, &ports);
        }
        c.finish(s.id).1.unwrap()
    };
    let circuits: Vec<_> = frames.specs.iter().map(lay).collect();
    let sys = System::new(frames, circuits);
    println!("circuits laid out: {:.1} s, peak {} MB", t.elapsed().as_secs_f64(), peak_mb());
    let strings = Strings::new(&[1; 4], None, [2; 4]);
    let step = |name: &str, id: u64, kids: &[&Object], data: &[u64]| {
        let (t, p) = (Instant::now(), cpu());
        let s = sys.frames.spec(id);
        let r = if s.passes {
            sys.step(id, kids, &Pass, &strings)
        } else {
            sys.step(id, kids, &Gadget { code: &code, data }, &strings)
        }
        .unwrap();
        println!(
            "{name}: {:.2} s processor, {:.2} s wall, {} bytes, peak so far {} MB",
            cpu() - p,
            t.elapsed().as_secs_f64(),
            r.bytes().len(),
            peak_mb()
        );
        r
    };
    let (wa, wb) = (witness(2, 5_000_000, 0), witness(3, 1_000_000, 4_000_000));
    for round in 0..3 {
        println!("-- round {round}");
        let x = step("payment (leaf)", 5, &[], &wa);
        let y = step("payment (leaf)", 5, &[], &wb);
        let m = step("merge of two", 6, &[&x, &y], &[]);
        let m2 = step("merge of two merges", 6, &[&m, &m], &[]);
        let r = step("move", 7, &[&m2], &[]);
        let seal = step("block proof (seal)", 65, &[&r], &[]);
        let t = Instant::now();
        assert!(sys.check(&x) && sys.check(&m) && sys.check(&seal));
        println!("three checks: {:.1} ms wall", 1e3 * t.elapsed().as_secs_f64());
        let mut forged = m.clone();
        forged.out[0] ^= 1;
        assert!(!sys.check(&forged));
    }
    println!("peak {} MB", peak_mb());
}
