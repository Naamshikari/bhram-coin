//! The four locks of the ledger, written as BHRAM Script contracts, give
//! the same answers as the gate that guards ordinary notes.
use bhram_core::hash::sha3_256;
use bhram_core::*;
use bhram_lang::{compile, Compiled};
use bhram_script::{check_spends, draw, drawable, BlockContext};
use bhram_vm::{run, Entry, Env, NoStorage, Outcome, Trap, Value};
use proptest::prelude::*;
use std::sync::OnceLock;

const TIMELOCK: &str = r#"language 1;
contract Timelock {
  terms { owner: Key, open: Time }
  holds { pot: Coin<BHRAM> }
  create(owner: Key, open: Time, pot: Coin<BHRAM>) { keep; }
  action claim(to: Key)
    needs signed(owner)
    needs after(open)
    ensures paid(to) == old(value(pot))
  { pay(pot, to); close; }
}"#;
const HASHLOCK: &str = r#"language 1;
contract Hashlock {
  terms { owner: Key, hash: Hash, refund_to: Key, refund_at: Time }
  holds { pot: Coin<BHRAM> }
  create(owner: Key, hash: Hash, refund_to: Key, refund_at: Time, pot: Coin<BHRAM>) { keep; }
  action claim(secret: Bytes<64>, to: Key)
    needs signed(owner)
    needs before(refund_at)
    needs sha3(secret) == hash
    ensures paid(to) == old(value(pot))
  { pay(pot, to); close; }
  action refund(to: Key)
    needs signed(refund_to)
    needs after(refund_at)
    ensures paid(to) == old(value(pot))
  { pay(pot, to); close; }
}"#;
const MULTI_KEY: &str = r#"language 1;
use std.keys;
contract MultiKey {
  terms { members: List<Key, 16>, threshold: Int }
  holds { pot: Coin<BHRAM> }
  create(members: List<Key, 16>, threshold: Int, pot: Coin<BHRAM>)
    needs threshold >= 1 and threshold <= len(members)
  { keep; }
  action claim(to: Key)
    needs count_signed(members) >= threshold
    ensures paid(to) == old(value(pot))
  { pay(pot, to); close; }
}"#;
const ALLOWANCE: &str = r#"language 1;
contract Allowance {
  terms {
    owner: Key, spender: Key, limit: Amount<BHRAM>, length: Int, start: Time,
    ends: Bool, end: Time,
  }
  state { period: Int, spent: Amount<BHRAM> }
  holds { budget: Coin<BHRAM> }
  create(owner: Key, spender: Key, limit: Amount<BHRAM>, length: Int, start: Time, ends: Bool,
    end: Time, period: Int, spent: Amount<BHRAM>, budget: Coin<BHRAM>) { keep; }
  action draw(n: Amount<BHRAM>, to: Key)
    needs signed(spender)
    needs n > 0.0 BHRAM and after(start) and (not ends or before(end))
    ensures paid(to) == n and value(budget) == old(value(budget)) - n and spent <= limit
  {
    let current = div_down(now() - start, length);
    check current >= period, "this period has not begun";
    if current > period { spent = 0.0 BHRAM; }
    period = current;
    spent += n;
    pay(take(budget, n), to);
    keep;
  }
  action take_back()
    needs signed(owner) and ends and after(end)
    ensures paid(owner) == old(value(budget))
  { pay(budget, owner); close; }
}"#;

struct All {
    signers: Vec<Signer>,
    keys: Vec<OwnerCommit>,
    programs: [Compiled; 4],
}
fn all() -> &'static All {
    static A: OnceLock<All> = OnceLock::new();
    A.get_or_init(|| {
        let mut signers: Vec<Signer> = (1..=4)
            .map(|n| {
                let k = KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap();
                Signer {
                    keys: k.public().clone(),
                    sig: k.sign(SigPurpose::Transaction, &[0; 32]).unwrap(),
                }
            })
            .collect();
        signers.sort_by_key(|s| s.keys.commit());
        let keys = signers.iter().map(|s| s.keys.commit()).collect();
        let programs = [TIMELOCK, HASHLOCK, MULTI_KEY, ALLOWANCE]
            .map(|s| compile(s).unwrap_or_else(|e| panic!("{}", e.show(s))));
        All {
            signers,
            keys,
            programs,
        }
    })
}
fn amt(n: u64) -> Amount {
    Amount::from_micro(n).unwrap()
}
fn gate(
    note: &Note,
    unlock: Unlock,
    signers: &[Signer],
    outputs: Vec<TxOut>,
    time_ms: u64,
) -> bool {
    let mut tx = Tx::new(
        GenesisHash([0; 32]),
        Payload::Transfer,
        vec![TxIn {
            note: note.id,
            unlock,
        }],
        outputs,
        Amount::ZERO,
        0,
    );
    tx.signers = signers.to_vec();
    let block = BlockContext { height: 1, time_ms };
    check_spends(&tx, std::slice::from_ref(note), &block, |k| *k).is_ok()
}
fn program(
    which: usize,
    create: Vec<Value>,
    action: &str,
    args: Vec<Value>,
    signers: &[Signer],
    now_ms: u64,
) -> std::result::Result<Outcome, Trap> {
    let p = &all().programs[which].package;
    let signers: Vec<[u8; 32]> = signers.iter().map(|s| s.keys.commit().0).collect();
    let env = Env {
        now_ms,
        id: [1; 32],
        signers: &signers,
        supply: &[0],
        storage: &NoStorage,
    };
    let i = run(p, Entry::Create, create, &env)?.instance.unwrap();
    run(p, Entry::Action(p.action(action).unwrap(), &i), args, &env)
}
fn k(c: OwnerCommit) -> Value {
    Value::Key(c.0)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]
    #[test]
    fn contracts_and_gate_agree(
        which in 0..4usize,
        value in 1..100u64,
        mask in 0..16u8,
        members in 1..16u8,
        threshold in 1..4u8,
        random_time in 0..300u64,
        near in 0..6u64,
        edge in 1..200u64,
        right in any::<bool>(),
        (limit, length, period, spent, life) in (1..50u64, 1..60u64, 0..4u64, 0..50u64, prop::option::of(1..200u64)),
        over in 0..2u64,
    ) {
        let a = all();
        let time = if near < 3 { edge + near - 1 } else { random_time };
        let signers: Vec<Signer> = (0..4).filter(|i| mask >> i & 1 == 1).map(|i| a.signers[i].clone()).collect();
        let (owner, other, to) = (a.keys[0], a.keys[1], a.keys[3]);
        let out = |v| TxOut { value: amt(v), owner: to, lock: None };
        let coin = Value::Coin { asset: 0, amount: value };
        let note = |lock| Note { id: NoteId([1; 32]), value: amt(value), owner, lock: Some(lock) };
        match which {
            0 => {
                let n = note(Lock::Timelock { unlock_at_ms: edge });
                let g = gate(&n, Unlock::Key, &signers, vec![out(value)], time);
                let p = program(0, vec![k(owner), Value::Time(edge), coin], "claim", vec![k(to)], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
            }
            1 => {
                let secret: &[u8] = if right { b"right" } else { b"wrong" };
                let n = note(Lock::Hashlock { hash: sha3_256(b"right"), refund_to: other, refund_at_ms: edge });
                let create = vec![k(owner), Value::Hash(sha3_256(b"right")), k(other), Value::Time(edge), coin];
                let g = gate(&n, Unlock::Claim { preimage: secret.to_vec() }, &signers, vec![out(value)], time);
                let p = program(1, create.clone(), "claim", vec![Value::Bytes(secret.to_vec()), k(to)], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
                let g = gate(&n, Unlock::Refund, &signers, vec![out(value)], time);
                let p = program(1, create, "refund", vec![k(to)], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
            }
            2 => {
                let m: Vec<OwnerCommit> = (0..4).filter(|i| members >> i & 1 == 1).map(|i| a.keys[i]).collect();
                prop_assume!(m.len() >= usize::from(threshold));
                let create = vec![Value::List(m.iter().map(|c| k(*c)).collect()), Value::Int(threshold.into()), coin];
                let n = note(Lock::MultiKey { threshold, members: m });
                let g = gate(&n, Unlock::Key, &signers, vec![out(value)], time);
                let p = program(2, create, "claim", vec![k(to)], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
            }
            _ => {
                let spent = spent.min(limit);
                let end = life.map(|l| edge + l);
                let n = note(Lock::Allowance(Allowance {
                    spender: other, limit: amt(limit), period_ms: length, start_ms: edge,
                    expires_at_ms: end, payees: vec![], revocable: false, period, spent: amt(spent),
                }));
                let create = vec![
                    k(owner), k(other), Value::Amount(limit), Value::Int(length), Value::Time(edge),
                    Value::Bool(end.is_some()), Value::Time(end.unwrap_or(0)), Value::Int(period),
                    Value::Amount(spent), coin,
                ];
                // The most there is, or one more.
                let tried = drawable(&n, time).micro().max(1) + over;
                let rest = draw(&n, amt(tried), time);
                let mut outs: Vec<TxOut> = rest.iter().flatten().cloned().collect();
                outs.push(out(tried));
                let g = rest.is_ok() && gate(&n, Unlock::Draw, &signers, outs, time);
                let p = program(3, create.clone(), "draw", vec![Value::Amount(tried), k(to)], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
                // And the same remainder, in the same state.
                if let (Ok(o), Ok(rest)) = (&p, rest) {
                    let i = o.instance.as_ref().unwrap();
                    prop_assert_eq!(i.holds[0], rest.as_ref().map_or(0, |r| r.value.micro()));
                    if let Some(TxOut { lock: Some(Lock::Allowance(l)), .. }) = rest {
                        prop_assert_eq!(&i.state, &vec![Value::Int(l.period), Value::Amount(l.spent.micro())]);
                    }
                }
                let g = gate(&n, Unlock::Key, &signers, vec![out(value)], time);
                let p = program(3, create, "take_back", vec![], &signers, time);
                prop_assert_eq!(g, p.is_ok(), "{:?}", p);
            }
        }
    }
}
