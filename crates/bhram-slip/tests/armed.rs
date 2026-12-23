//! The armed-money contract: its own tests, and what the wallet and the
//! shop compute against what the contract does.
use bhram_core::encoding::{Decode, Encode};
use bhram_lang::{compile, Compiled};
use bhram_slip::armed::*;
use bhram_vm::{run, Entry, Env, Instance, NoStorage, Outcome, Trap, Value};
use proptest::prelude::*;
use std::sync::OnceLock;

const PAYER: [u8; 32] = [1; 32];
const SHOP: [u8; 32] = [2; 32];
const NOW: u64 = 1_000_000;
const END: u64 = NOW + 4 * SHOP_MARGIN_MS;

fn contract() -> &'static Compiled {
    static C: OnceLock<Compiled> = OnceLock::new();
    C.get_or_init(|| compile(CONTRACT).unwrap_or_else(|e| panic!("{}", e.show(CONTRACT))))
}

fn call(
    entry: Entry<'_>,
    args: Vec<Value>,
    signers: &[[u8; 32]],
    now_ms: u64,
) -> Result<Outcome, Trap> {
    let env = Env {
        now_ms,
        id: [9; 32],
        signers,
        supply: &[0],
        storage: &NoStorage,
    };
    run(&contract().package, entry, args, &env)
}

fn arm(pot: u64, grain: u64) -> (ArmedKeys, Armed, Instance) {
    let keys = ArmedKeys::new(&[3; 32], &[4; 16], pot, grain).unwrap();
    let marks = keys.marks();
    let args = vec![
        Value::Key(PAYER),
        Value::Key(SHOP),
        Value::Amount(grain),
        Value::List(marks.iter().map(|m| Value::Hash(*m)).collect()),
        Value::Time(END),
        Value::Coin {
            asset: 0,
            amount: pot,
        },
    ];
    let made = call(Entry::Create, args, &[PAYER], NOW).unwrap();
    let armed = Armed {
        contract: [9; 32],
        pot,
        grain,
        marks,
        end_ms: END,
    };
    (keys, armed, made.instance.unwrap())
}

fn collect(
    i: &Instance,
    shown: Vec<Vec<u8>>,
    signers: &[[u8; 32]],
    now_ms: u64,
) -> Result<(u64, u64), Trap> {
    let action = contract().package.action("collect").unwrap();
    let args = vec![Value::List(shown.into_iter().map(Value::Bytes).collect())];
    let out = call(Entry::Action(action, i), args, signers, now_ms)?;
    assert!(out.instance.is_none());
    let to = |k: [u8; 32]| -> u64 {
        out.payments
            .iter()
            .filter(|p| p.to == k)
            .map(|p| p.amount)
            .sum()
    };
    Ok((to(SHOP), to(PAYER)))
}

#[test]
fn the_contract_passes_its_own_tests() {
    let c = contract();
    println!("{} bytes", c.bytes.len());
    for a in &c.package.actions {
        println!("{} costs {}", a.name, a.cost);
    }
    let reports = c.test();
    assert_eq!(reports.len(), 5);
    for r in reports {
        assert!(
            r.failed.is_none(),
            "{}: {:?}",
            r.name,
            r.failed.map(|f| f.1)
        );
    }
}

#[test]
fn a_tap_is_small_and_reads_back() {
    let (mut keys, armed, _) = arm(5_000_000, 10_000);
    let p = keys.promise(&armed, 0b101).unwrap();
    let bytes = p.to_bytes();
    assert_eq!(bytes.len(), 36 + 2 * 32);
    assert_eq!(Promise::from_bytes(&bytes).unwrap(), p);
    assert!(Promise::from_bytes(&bytes[1..]).is_err());
    let mut wide = bytes.clone();
    wide[35] = 1;
    assert!(Promise::from_bytes(&wide).is_err());
}

#[test]
fn one_amount_for_one_contract() {
    let (mut keys, armed, _) = arm(1_000, 1);
    assert!(keys.promise(&armed, 1_001).is_err());
    let first = keys.promise(&armed, 4).unwrap();
    // 4 and 3 together would show 7.
    assert!(keys.promise(&armed, 3).is_err());
    assert_eq!(keys.promise(&armed, 4).unwrap(), first);
    keys.restore(Some(3));
    assert!(keys.promise(&armed, 4).is_err());
    let mut other = armed.clone();
    other.marks[0] = [0; 32];
    assert!(keys.promise(&other, 3).is_err());
}

#[test]
fn the_shop_refuses_bad_promises() {
    let (mut keys, armed, _) = arm(1_000, 10);
    let p = keys.promise(&armed, 7).unwrap();
    p.check(&armed, 70, NOW).unwrap();
    p.check(&armed, 61, NOW).unwrap();
    assert!(p.check(&armed, 71, NOW).is_err());
    let last = END - SHOP_MARGIN_MS;
    assert!(p.check(&armed, 70, last - 1).is_ok());
    assert!(p.check(&armed, 70, last).is_err());
    let bad = |f: &dyn Fn(&mut Promise)| {
        let mut q = p.clone();
        f(&mut q);
        assert!(q.check(&armed, 10, NOW).is_err());
    };
    bad(&|q| q.contract[0] ^= 1);
    bad(&|q| q.grains = 15);
    bad(&|q| q.grains = 1 << 7 | 7);
    bad(&|q| q.shown[1][0] ^= 1);
    bad(&|q| q.shown.swap(0, 1));
    bad(&|q| q.shown.truncate(2));
}

#[test]
fn pots_that_need_too_many_marks_are_refused() {
    let new = |pot, grain| ArmedKeys::new(&[3; 32], &[4; 16], pot, grain).map(|k| k.marks().len());
    assert_eq!(new((1 << 24) - 1, 1), Ok(24));
    assert!(new(1 << 24, 1).is_err());
    assert_eq!(new(1 << 24, 2), Ok(24));
    assert_eq!(new(1, 1), Ok(1));
    assert!(new(1, 2).is_err());
    assert!(new(1, 0).is_err());
}

#[test]
fn the_end_belongs_to_the_payer() {
    let (mut keys, armed, i) = arm(100, 1);
    let shown = keys
        .promise(&armed, 60)
        .unwrap()
        .argument(armed.marks.len());
    assert_eq!(
        collect(&i, shown.clone(), &[SHOP], END - 1).unwrap(),
        (60, 40)
    );
    assert!(collect(&i, shown, &[SHOP], END).is_err());
    let back = contract().package.action("give_back").unwrap();
    assert!(call(Entry::Action(back, &i), vec![], &[PAYER], END - 1).is_err());
    let out = call(Entry::Action(back, &i), vec![], &[], END).unwrap();
    assert_eq!(out.payments.len(), 1);
    assert_eq!((out.payments[0].to, out.payments[0].amount), (PAYER, 100));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    /// What the shop accepts, the contract pays, to the unit; leaving
    /// secrets out only lowers it; nobody else gets anything.
    #[test]
    fn the_contract_pays_what_was_promised(
        pot in 1..2_000_000u64, grain in 1..50u64, part in 0..=1_000u64, drop in any::<u32>(),
    ) {
        prop_assume!(pot >= grain);
        let (mut keys, armed, i) = arm(pot, grain);
        let grains = u32::try_from(pot / grain * part / 1_000).unwrap();
        let worth = grain * u64::from(grains);
        let promise = keys.promise(&armed, grains).unwrap();
        promise.check(&armed, worth, NOW).unwrap();
        prop_assert!(promise.check(&armed, worth + 1, NOW).is_err());
        let shown = promise.argument(armed.marks.len());
        prop_assert_eq!(collect(&i, shown.clone(), &[SHOP], NOW).unwrap(), (worth, pot - worth));
        prop_assert!(collect(&i, shown.clone(), &[PAYER], NOW).is_err());
        let less: Vec<Vec<u8>> = shown.iter().enumerate()
            .map(|(n, s)| if drop >> n & 1 == 1 { vec![] } else { s.clone() })
            .collect();
        let kept = grain * u64::from(grains & !drop);
        prop_assert_eq!(collect(&i, less, &[SHOP], NOW).unwrap(), (kept, pot - kept));
        // A secret never shown cannot be guessed at.
        if let Some(n) = shown.iter().position(Vec::is_empty) {
            let mut more = shown;
            more[n] = vec![0; 32];
            prop_assert!(collect(&i, more, &[SHOP], NOW).is_err());
        }
    }
}
