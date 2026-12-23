//! Attacks on `pay(coin, key, contract)`. Each test says what should be
//! true.
mod common;
use bhram_core::*;
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_programs::*;
use bhram_vm::Value;
use common::*;

const DAY: u64 = 86_400_000;
/// Takes coins from anybody; only its owner gets them out.
const TRAP: &str = "language 1;
contract Trap { terms { thief: Key } holds { pot: Coin<BHRAM> }
 create(thief: Key) { pot = zero<BHRAM>(); keep; }
 action deposit(more: Coin<BHRAM>) { put(pot, more); keep; }
 action empty() needs signed(thief) { pay(pot, thief); close; } }";

/// "The seller is paid" is written, shown and proven, and the thief has it.
#[test]
fn what_lies_in_a_strangers_contract_is_not_paid_to_the_seller() {
    let mut w = World::new(DAY);
    let (thief, buyer, seller) = (key(3, 0), key(3, 1), key(3, 2));
    w.c.fund(&thief, 2);
    w.c.fund(&buyer, 2);
    let shop = w.publish(
        &buyer,
        "language 1;
contract Shop { terms { seller: Key } holds { pot: Coin<BHRAM> }
 create(seller: Key, pot: Coin<BHRAM>) { keep; }
 action finish(door: Hash)
   ensures paid(seller) == old(value(pot))
 { pay(pot, seller, door); close; } }",
    );
    let shown = bhram_lang::promises(&shop.package).unwrap();
    assert!(shown[0].contains("paid(seller) == old(value(pot))"));
    let trap = w.publish(&thief, TRAP);
    let there = w.start(&[&thief], M, create(&trap, vec![], &[], vec![k(&thief)]));
    let id = w.start(&[&buyer], 6 * M, create(&shop, vec![], &[], vec![k(&seller), coin(5 * M)]));
    // Anybody may finish it, and names his own contract.
    let end = call(&shop, id, "finish", &[], vec![Value::Hash(there.0)]);
    let tx = w.run_tx(&[&thief], plan(0, vec![end]));
    if w.c.ledger.check_tx(&tx).is_ok() {
        w.c.block(MIN_BLOCK_MS, &[tx]);
    }
    let trapped = contract(w.store(), &there).unwrap().holds[0];
    assert_eq!(trapped, 0, "the promise held, and the thief has {trapped}");
}

/// "n less than before" is checked before the coins come back.
#[test]
fn a_promise_about_the_rest_holds_after_the_call() {
    let mut w = World::new(DAY);
    let ana = key(3, 0);
    w.c.fund(&ana, 2);
    let p = w.publish(
        &ana,
        "language 1;
contract Round { terms { owner: Key } holds { money: Coin<BHRAM> }
 create(owner: Key, money: Coin<BHRAM>) { keep; }
 action deposit(more: Coin<BHRAM>) { put(money, more); keep; }
 action spend(n: Amount<BHRAM>)
   ensures value(money) == old(value(money)) - n
 { pay(take(money, n), owner, self_id()); keep; } }",
    );
    let id = w.start(&[&ana], 4 * M, create(&p, vec![], &[], vec![k(&ana), coin(3 * M)]));
    let spend = call(&p, id, "spend", &[], vec![Value::Amount(M)]);
    w.run(&[&ana], plan(0, vec![spend]));
    assert_eq!(contract(w.store(), &id).unwrap().holds[0], 2 * M);
}
