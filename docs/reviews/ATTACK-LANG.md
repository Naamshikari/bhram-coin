# Attack on BHRAM Script (lang c165814)

Reviewer: `audit-lang`, 22 Dec 2026. I wrote none of the reviewed code. Read line by line: bhram-vm, bhram-lang, bhram-programs, bhram-script, the tool, the browser wrapper, std and all 11 contracts; in bhram-ledger the module, block-building and recovery paths. The app and wallet were read on `main` only where they show a contract to a person.

How a finding was tried:

- **TEST**: a test on a real ledger or the real machine, see the end.
- **RUN**: the program or bytecode below was run in the already built browser versions (the compiler and machine of `bhram_script_wasm`, 05:37 the same day; the real `verify()` through the wallet's `read_package`, 19:03). `git diff 66d9e64 HEAD` shows no change of the compiler's or machine's rules after that build.
- **SOLVER**: the question the prover would write, written by hand from `prove.rs`, given to z3.
- **READ**: followed in the code to its end, not run.

The Rust tests at the end ran on the owner's PC (release, 22 Dec 20:39, job 060a, commit 382deac): 11 of 11 fail. Ten fail for the reason given here. The one for L5 failed only because that PC has no z3; there the evidence is the prover's own printed question, answered `unsat` by z3 here, and the run that breaks the same promise.

**Result.** No way was found to copy, lose or invent a coin, to run code twice, to borrow a signature, or to make two machines disagree. The machine is sound as far as I could push it. What breaks is around it: what people are told a contract promises, what green tests and proofs mean, two ready contracts, and the price of things that stay for ever.

## Where each finding stands (branch `langfix`, 23 Dec 2026)

Run on GitHub's Linux machine and the owner's PC (job 245, commit 9327f9a, release): all tests of L1 to L11, of the machine, the language, the programs and the wallet pass. Four ledger tests failed there because they were older than the price of state and the faucet's block limit; with ledgerfix af82cff merged they pass here. A node on a computer with two network cards named itself in a form another node's `--seed` refused; repaired.

**The prover was wrong for a day (d845367 to 0c7e9e5), and I had made the fault.** Where an action has too many ways, the two sides of an `if` meet again, and the condition was kept as true for both. The facts then contradicted each other and everything was "proven": `clearing.clear` never reached its end, and `1 == 2` held there. Ways that do not meet, so all contracts with few ways, were not touched. Every proof with meeting ways from before 0c7e9e5 is worthless and was done again. Three tests stand against it now: every side of every `if` and loop must be reachable (all contracts, asked of z3), random programs are asked both ways and run (174 promises proven where ways meet, none broken in 10,000 runs), and 18 faults put into the contracts must each break a rule.

**The money rules** (`tests/parts.rs`, z3 in the container; the PC has none): 70 are proven for `vault`, `clearing`, `lending` and `pool`: who gets the money, what is kept, that no other entry changes, that no loan makes the debt of others grow. Those with lists only for short ones. One rule for `pool.add` was broken by z3: its own sum passed 2^64. In the real machine those numbers move the money right, so the rule is written in wide numbers now. Not proven: that a payment in `lending.repay` never makes the debt of others grow (z3 gives up; by hand it follows from the rounding), and what the file lists.

| # | State | What was done |
|---|---|---|
| L1 | repaired in who shows it | `bhram_lang::promises` compiles every promise text again and looks for it in the code, before every end of its action; the wallet shows only what is found, else nothing. Core stays as it was, so no package changes its number. The network still accepts a false text |
| L2 | repaired | A promise that is too long is refused, never cut; constants are written as their values |
| L3 | repaired | The network refuses `BHRAM` in any letters; the desktop app shows an asset with the start of its number; `PoolShare`, `LoanShare`. Names like `USDT` stay possible |
| L4 | repaired | A contract ends and pays although entries are left; anybody clears them later with a new step |
| L5 | repaired | Time, signatures and payments are refused in invariants |
| L6, L13 | repaired | `flip`: the stake stays until the time for a guess is over, then anybody can send it back |
| L7 | repaired | `lending`: a price starts at 1,000,000 or more, with a scale for each contract, and at 1,000 lending stops |
| L8 | repaired in `ledgerfix` | Every note beyond four more than a run spends pays 1,050 micro. That is a tenth of the price of bytes for contracts, and it is a fee, not a deposit |
| L9 | repaired | The owner decided on 23 Dec: a call or publication refused after its work pays its fee and does nothing else (module version 3). Its tests pass (job 245). Honest nodes turn away what already fails, for nothing, and the wallet tries every call first and says beforehand that the fee is taken even if the contract refuses |
| L10 | repaired | Loading is priced by cells too, terms included; structs without fields are refused; a function's room is added up once |
| L11 | repaired in the compiler | More than 64 payments or changes in the worst case is refused. The network does not refuse such bytecode |
| L12 | repaired | `lending`: a last day, a rate that rises above 80 % use, a keeper who can replace the price key after 7 days |
| L23 | repaired | Found while answering an outside reader: the new `lending` allowed ten years at up to 200 % a year. A debt left alone, with somebody calling often, would outgrow its number, and then no action could run at all, for ever. Now at most 1,100 days, and interest ends 30 days after the last one. Test `no_debt_can_outgrow_its_number` |
| L14 to L16 | repaired | At most 366 days in `auction` and `escrow`; periods without money lapse; compounding is said |
| L17, L20 | repaired | A function in a promise is marked as the contract's own rule; the conditions of an action are read back and shown |
| L18, L19 | repaired | The shown fee counts one note for each other asset; the recount keeps only what it needs |
| L21 | shown | The wallet says first who can replace the code and after how many days. A notice shorter than a contract's own waits is still possible |
| L22 | repaired | Lengths and `create` are checked; the text about `retire` is right |

**What this breaks.** Programs module version 3: the genesis file states it, so a running test network has to start again. New code numbers for `escrow`, `auction`, `flip`, `subscription`, `pool`, `lending`; `lending` starts with other values. `vault`, `loyalty`, `safe`, `savings` and `clearing` keep theirs.

**Still open:** L8 is priced low. 

**The outside reader of `lending`** (Grok, 23 Dec; an opinion, each point checked against the code):
- *A safe loan is closed right after the last day and its borrower loses 5 %.* True, repaired: 30 days to repay first. The reward stays, or nobody would close loans at a price that may be old.
- *1,000 shares are locked for ever.* True and meant: 0.001 BHRAM at the start. The proposed cure, no locked shares, brings back a division by zero and the inflated first share. Now said in the file.
- *An old price stops closing and taking back.* True and meant. The proposed cure, closing at any age of the price, lets somebody take deposits at a price from months ago. Paying a debt always works, and the keeper names a new price key.
- *A partial payment should round the other way.* Wrong. The rest can always be cleared with at most one unit of rounding; rounded the proposed way a payment removes more debt than it pays, which is how zkLend lost its money.
- Of his 20 tests the useful ones were taken over, three with corrections (two expected something the contract rightly refuses, one the wrong words).

---

## Attack on `pay(coin, key, contract)` (safedefault 37b5a9a, 23 Dec)

Read to the end: `give_into`, `through_door`, `settle`, op `PayInto` in machine, verifier, prover and source evaluator, `pocket.bhs`. Tests: `attack_pay.rs`, commit c1514f4; job 244: both fail there, as they should. P1, P3 and P4 are repaired on `safedefault` eb6bbdd according to its author, with these tests passing; I have not checked the repair.

**P1, high. "Paid to the seller" is true, and a thief has the money.** `paid(k)` counts a coin that went into contract h, whoever owns h.
```
action finish(door: Hash)
  ensures paid(seller) == old(value(pot))
{ pay(pot, seller, door); close; }
```
Anybody calls it with the number of his own contract, whose `deposit` keeps the coin and whose other action pays him. The network's check holds, `prove` says proven, and the wallet reads the promise back from the code and shows it. This undoes L1: the words and the code agree, and both say less than they seem to. In `pocket` the owner signs the door, so there it needs a wrong number on the owner's side (a false invoice, a changed clipboard); the comment "the coins are `to`'s either way" is not true.
*Root repair:* coins that go through a door do not count in `paid(k)`. They count in a word of their own, `paid_into(h)`, in machine, prover, evaluator and `promises`. A contract that wants both writes both, and the reader sees that a contract number decides. The wallet shows the other contract's terms (whose it is) before the owner signs a door.

**P2, medium. A payment out of a vault can end outside of the next one.** If `deposit` refuses, the coin becomes a plain note of k. `Savings` and `Pocket` refuse deposits while the recovery key fetches or in a dispute, so exactly when a key is stolen the money lands on the address of the owner's key, which may be the stolen one. *Repair:* the payer may ask for "into the contract or not at all" (then the call is refused), or `finish` keeps the request open; at least say it in the file and in the app.

**P3, low. A promise can be false one moment after it was checked.** With `self_id()` as the door, `value(money) == old(value(money)) - n` is checked, and then the coin comes back in. *Repair:* the payer's own number is no door.

**P4, medium. The module's version did not move.** A new instruction in Core 1 and another meaning of a payment, but `MODULE_VERSION` is the one of before: two nodes with one version would disagree about a block. *Repair:* 4, when merged with the paid refusal (3).

**Tried, held:** a second call back into the payer (its record is written first, payments of a `deposit` make it no door, so depth is one); two payments into one contract in one call (each reads the new record); a door that ended, was never there, has another asset, needs a signature, pays, mints, burns or writes entries; a dear `deposit` (its price is looked up before it runs, and 100,000 is charged for each payment); the count of money and the guarantees of the signers (only notes count as received). A big package is read before its price is looked at; looking first is cheaper. The new translation of shifts by an unknown number: a table of all powers, larger shifts stop the call as in the machine; sound.

## The findings as they were on c165814

| # | Severity | What | Tried |
|---|---|---|---|
| L1 | high | Promises shown to users need no code behind them | RUN |
| L2 | high | A long promise is cut without a sign; the hidden end can undo it | RUN |
| L3 | high | A foreign asset can be named exactly `BHRAM` | RUN |
| L4 | high | Tests say "closed" where the network refuses for ever | RUN + READ |
| L6 | high | `flip`: the host sees the guess and leaves; never loses | RUN |
| L8 | high | Asset notes stay for ever at about 1/750 of the stated storage price | TEST |
| L9 | high | Refused calls are free and can shut all modules out of a block | TEST |
| L7 | high for cheap or 12-decimal assets | `lending`: a price of 4 or less can never move again; the pool can be emptied | RUN |
| L5 | medium | `prove` says "proven" for promises that fail | RUN + SOLVER (the prover's own question) |
| L10 | high | Loading a state of empty values takes 12 times its price; a block of it nearly 2 seconds | TEST |
| L11 | medium | More than 64 payments: compiles silently, locks the money | RUN |
| L12 | medium | `lending`: no end of a loan, no replacement of the price key; lenders locked | RUN |
| L13 | medium | `flip`: host key lost before a guess, the stake is gone | RUN |
| L14 to L22 | low | see below | mixed |

---

## High

### L1. Promises nobody checks
`Package::claims` is free text. `types.rs:226` says "the code that checks them is part of the actions", but `verify()` never looks at `claims`. The compiler links them; other people's bytes do not have to.

Bytecode: compile this, then replace the one text `spend: true` in the package bytes by `spend: signed(owner) and paid(owner) == old(value(money))`.
```
language 1;
contract Vault { terms { owner: Key } holds { money: Coin<BHRAM> }
 create(owner: Key, money: Coin<BHRAM>) { keep; }
 action deposit(more: Coin<BHRAM>) { put(money, more); keep; }
 action spend(to: Key) ensures true { pay(money, to); close; } }
```
**Effect.** Accepted by the real verifier (package `e1c8517b...`, 327 bytes). The desktop app then shows "It promises: spend: signed(owner) and paid(owner) == old(value(money))" with the words "The network checks these at every use and refuses whatever breaks them" (`programs.ts:92`). Anybody can take the money with one call. The signed guarantees do not help: they protect the depositor's own transaction, not money already inside.

**Root fix.** Carry a promise as an expression, not as text: Core gets a list `promises` of (action or all, small expression over the same instructions). The verifier compiles it, the machine evaluates it at `Keep`/`Close` itself, and the wallet prints the text from the expression. Then no text can differ from what is checked. Requiring only "a `Check` with this message on every way" is not enough: `Check true` with that message passes. Until Core has this, wallets must not show `claims` from a package at all unless they compiled the source themselves and got the same hash.

### L2. The end of a promise disappears
`parse.rs::claim` cuts at 200 characters and adds `...`. `check.rs:476-499` then puts `always: ` or `action: ` before it and cuts at 200 **again**, which removes the `...`. Every promise text longer than 200 minus the prefix is cut with no sign.

Program (RUN; the official compiler, no byte changed):
```
language 1;
contract Keeper {
  terms { customer: Key, operator: Key }
  holds { pot: Coin<BHRAM> }
  create(customer: Key, operator: Key, pot: Coin<BHRAM>) { keep; }
  action pay_out(to: Key)
    ensures paid(customer) == old(value(pot)) and paid(customer) >= 0.0 BHRAM and paid(customer) >= 0.0 BHRAM and paid(customer) >= 0.0 BHRAM and old(value(pot)) >= 0.0 BHRAM and true and true and (true) or to != customer
  { pay(pot, to); close; }
}
test "the money goes to somebody else" {
  create(key("ana"), key("operator"), 5.0 BHRAM);
  call pay_out(key("thief"));
  expect paid(key("thief")) == 5.0 BHRAM;
}
```
**Effect.** The shown promise is exactly 200 characters and ends in `and (true)`. `or to != customer` is not shown, and it undoes everything before it. The test passes: the thief is paid.

**Root fix.** Never cut. Refuse a promise whose text with its prefix is over the limit ("give parts a name"), and delete `truncate` in `check.rs`. L1's fix makes this moot, because the wallet prints the whole expression.

### L3. A token called BHRAM
The compiler refuses the name `BHRAM` for an asset; the verifier does not (`declarations()` skips `Native` when it compares names). Bytecode: any package with `asset BHRAX { decimals 6, ... }`, the five letters changed to `BHRAM` in the bytes. RUN: accepted (`cbcfcc3f...`); an open asset named `BHRAM` beside the real one too (`2b2ed974...`), and both parameters then read `Coin<BHRAM>`.

**Effect.** The ledger's asset record says symbol `BHRAM`, 6 decimals. The app shows "Send BHRAM", "You have 1000.000000"; the number of the asset is only in a tooltip. `args give "1.5 BHRAM"` encodes the false coin. A victim sells goods or fills the other side of a pool for it. Names like `Bhram`, `BHRAM2`, `USDT` pass even in the compiler, and every pool and every lending contract calls its own asset `Share`, so two of them look alike.

**Root fix.** (1) The verifier refuses `BHRAM` in any mix of cases for own and open assets. (2) A symbol is never shown alone: symbol and first characters of the asset number everywhere, in the view itself (`AssetView`), so no screen can forget it. (3) In `pool` and `lending`, names of their own (`PoolShare`, `LoanShare`).

### L4. Green test, money stuck for ever
A contract with map entries cannot close (`lib.rs:855`). `scenario.rs` never checks that, and neither compiler nor prover says a word.
```
language 1;
contract Pot {
  terms { owner: Key }
  map gave: Key => Amount<BHRAM>;
  holds { pot: Coin<BHRAM> }
  create(owner: Key) { pot = zero<BHRAM>(); keep; }
  action give(from: Key, money: Coin<BHRAM>) {
    if has(gave, from) { gave[from] += value(money); } else { gave[from] = value(money); }
    put(pot, money);
    keep;
  }
  action finish() needs signed(owner) ensures paid(owner) == old(value(pot)) { pay(pot, owner); close; }
}
test "the owner is paid at the end" {
  create(key("owner"));
  call give(key("ana"), 5.0 BHRAM);
  call finish() by key("owner");
  expect paid(key("owner")) == 5.0 BHRAM;
  expect close;
}
```
**Effect.** RUN: "finish: accepted, pays 5.000000 BHRAM, closed". On the network `finish` is refused every time, there is no other way out, and the code can never change. This is a contract an honest beginner writes. An attacker can also do it to a contract that does clean up its own entries, by adding one more entry before every close.

**Root fix.** Let a contract close with entries. Mark it ended, keep the entries, and let anybody remove them afterwards, the deposit going to who paid it. Then this whole class of lock is gone. If that is too much for version 1: `scenario.rs` must refuse exactly as the ledger does, `close` in a contract with a map must need `empty(map)` as a condition the author can see and test, and `prove` must say "can be refused".

### L6. `flip`: the host cannot lose
The guess is public before it is in a block. The host knows the answer. `cancel()` needs only `phase == Waiting and signed(host)`.

RUN, same state, same moment: `call cancel() by host` is accepted and returns the stake; `call guess(ana, true, 1.0 BHRAM)` then `show` pays Ana 2.0.

**Effect.** The host waits for a guess in the pool of waiting transactions. Wrong guess: do nothing, win. Right guess: send `cancel` with a higher fee, lose nothing. The file says "nobody can change their mind". Any proposer who is a host can do it without a race.

**Root fix.** The stake is bound until `join_by`: `action cancel() needs phase == Phase.Waiting and after(join_by)`, without a signature, paying `host`. This also repairs L13. `guess` already needs `before(join_by)`, so the two can never race.

### L7. `lending`: a price that can never move again
`set_price` allows `new >= ceil(price * 8 / 10)` and `new <= floor(price * 12 / 10)`. For price 1, 2, 3 or 4 both limits equal the price itself. From 5 it can still fall to 4 and is then frozen for ever.

RUN:
```
  create(feed, 0, 10, 1_000.0 BHRAM, key("lender")) by feed;
  // one minute apart: 8, 7, 6, 5, 4 accepted
  fails call set_price(3) by feed;
  call set_price(4) by feed;            // keeps it "fresh"
  call deposit(eve, amount<C>(416_666_667_000_000));
  call borrow(eve, 1_000.0 BHRAM) by eve;
  expect value(cash) == 0.0 BHRAM;      // passes
```
**Effect.** The price is micro-BHRAM for a million units. With 12 decimals (allowed) that is a millionth of a coin, so every such coin below 5 BHRAM starts frozen, and a 6-decimal coin is frozen from 0.000004 BHRAM down. If the asset then falls to nothing, the honest price key cannot say so: it can only repeat 4 or fall silent. As long as it repeats 4, and for an hour after its last word, anybody can buy the asset for nothing and borrow all cash. Silence stops that, but also stops every closing of a bad loan.

**Root fix.** The scale of the price belongs to the instance, not to the code: a term `scale` (or the price as `Wide` with 12 more digits), and a `create` that refuses a start price below 1,000,000. Then a step of 20 % is never lost in rounding: `needs price >= 1_000` in every `set_price` that lowers it, with a separate `dead` state (no borrowing, only repaying and closing) below that.

### L8. Asset notes for ever, almost free
`fees.rs` states 100 micro-BHRAM per byte plus 200 bytes a record for what stays. An asset note (73 bytes) pays none of it: only `Pay` = 3,000 units = 30 micro.
```
language 1;
contract Rain { asset D { decimals 0, cap 1_000_000_000 } holds { right: MintRight<D> }
 create() { keep; }
 action rain(to: Key) { for i in 0..64 { pay(mint(right, 1 D), to); } keep; } }
```
RUN: `rain` costs 194,535. Eight of them in one run: 1,758,424 units, 18 work units, fee **18,585 micro** for 512 records that never go away. By the table they would cost 13,977,600 micro: **752 times** more. Eight such runs fit a block: 4,096 records, 0.15 BHRAM.

**Effect.** All of it lies in every node's memory and state root, `held()` walks all of it at each epoch inside a block, and it can be put on any victim's address, whose wallet must page through it. (An ordinary BHRAM payment with 64 outputs for the minimum fee is cheaper still, about 16 micro a note; that is the same hole in the core's fee rule and not this branch's.)

**Root fix.** One rule for every record: whoever makes it lays down its storage money, and whoever removes it gets it. For an asset note that is 27,300 micro inside the note, paid from the purse, returned when it is spent. Spam then costs its place and cleaning it up pays. For a payment to a stranger the sender pays, as with map entries. The same should be asked of BHRAM notes in the core.

### L9. Work that is refused is free, and blocks everybody else
`state.rs::build_block`: once more than 300 units went into refused module transactions, **every** later module transaction is skipped for this block. A refused one pays nothing and spends nothing.

Steps: Eve publishes `Busy` (its `spin` costs 1,624,751). She signs runs of three spins (50 units each) with an empty guarantee list, all spending the same note, each with another `before`. Each passes `quote`, does its whole work and is refused by `guarantees()` at the end. After seven, `wasted` is 350: no contract call, private payment, offline or zone transaction gets into this block. Her note is untouched, so she does the same for the next block, with other `before` values, for ever. She may state any fee, since it is never taken; if the pool puts the best fee first, she is always first. (The pool itself is not in this repository's branches as I found them; the ordering is the one thing I could not read.)

**Root fix.** A refused run must pay for its work. A transaction whose signatures and inputs are good but whose program says no goes into the block as "failed": inputs spent, fee taken, the rest returned as change, nothing else changed. That is the only cure that does not move the problem. It changes "a refused transaction pays nothing", so the owner has to agree; the guarantees stay true, since the fee is in them. A stopgap that needs no agreement: count refused work per spent note and signer, and skip only their other transactions, never everybody's.

---

## Medium

### L5. "Proven" and yet it fails
`prove.rs::start` takes every invariant as true at the start of a call, but works it out with facts of the **new** call: today's `now`, today's signers, and an empty list of payments. It was checked with yesterday's.
```
contract Lie {
  terms { owner: Key }  state { n: Int }  holds { pot: Coin<BHRAM> }
  invariant n == 0 or units(paid(owner)) == n;
  create(owner: Key, pot: Coin<BHRAM>) { n = 0; keep; }
  action part(x: Amount<BHRAM>) needs x > 0.0 BHRAM { pay(take(pot, x), owner); n = units(x); keep; }
  action look() ensures n == 0 { keep; }
}
```
SOLVER: `look: n == 0` gives `unsat`, printed as "proven". RUN: after `part(0.000005 BHRAM)`, `n` is 5 and `look()` is refused. The same with `invariant before(end)`: "proven" for `touch() { n += 1; keep; }`, while after `end` every call is refused, also the ones that pay out, so the money stays for ever. And `invariant signed(k)`.

**Root fix.** An invariant is about what is stored. Refuse `now`, `after`, `before`, `signed`, `paid` and functions that use them in `invariant`, in the checker (they belong in `needs` and `ensures`). That removes both the false proof and the time bomb. The fuzz test `a_proof_is_never_contradicted_by_a_run` cannot see this today: it picks random states instead of states a run left behind.

### L10. Loading is cheaper than its work
Loading a contract is priced by bytes (4 units each). A list of values of an empty struct has 4 bytes and up to 1,023 elements. The compiler has no way to make one; bytecode has (`Pack` without fields, or a literal). Package: a struct without fields, 30 state fields `List<E, 1023>`, action `[Keep]`. Its verified worst case is cost 501, 30,720 cells of memory, 120 bytes of state. Every step decodes, clones, encodes and frees about 30,000 values for about 23,000 units (0.23 ms). **Measured on the owner's PC (release): 125 ns per unit instead of 10, so about 2.8 ms a step.** The 150 units a block gives to programs are then about 1.9 seconds for every node (15,000,000 units at 125 ns), more than the shortest time between blocks. Terms are not in the price at all (`step_cost` has no terms). A call with 1,000 registers of an eight-deep type is probably too cheap as well (not measured: the test stopped at the first case): `enter()` measures each type anew.

**Root fix.** Price loading by cells, which the verifier knows: `Info` stores the largest cells of terms and state, `step_cost` charges 4 per cell and 4 per byte of terms and state. In `cost::of(Call)` charge the frame's type nodes, or keep each function's cell sum from verification instead of adding it up at each call. Give a struct without fields no place in Core.

### L11. The sixty-fifth payment
Payments of one call are limited to 64, entries changed to 64. The compiler knows the most a loop can do and says nothing.
```
contract Share { state { members: List<Key, 100> } holds { pot: Coin<BHRAM> }
 create(pot: Coin<BHRAM>) { members = []; keep; }
 action join(k: Key) { push(members, k); keep; }
 action divide() { let each = div_down(value(pot), len(members));
  for m in members { pay(take(pot, each), m); } burn(pot); close; } }
```
RUN: with 65 members `divide` is refused ("too many payments"), for ever. Anybody can `join`, so an attacker does it on purpose.

**Root fix.** Count payments and map changes in the worst case like cost, in the verifier, and refuse the package above 64. It is one more number in `Bounds`.

### L12. `lending`: lenders can be locked for ever
RUN: all 1,000 BHRAM lent at 1 %; `withdraw` is refused after 36,500 days, and so is `liquidate`, because the price key fell silent after the first hour. A loan has no end, the rate does not rise when the pool is empty, and a lost price key cannot be replaced. The borrower may be the owner of the price key.

**Root fix.** A rate that depends on how much is lent (steep near the end), a term `last` after which only repaying, closing at the last price and withdrawing work, and a second key that may replace the price key after a week.

### L13. `flip`: nobody came
RUN: without a guess, and with the host's key lost, `cancel`, `timeout` and `show` are refused after 10,000 days. The fix of L6 repairs it.

---

## Low

- **L14. `auction` without an end.** `end` has no upper limit. RUN: `now() + 1_800_000_000_000_000 ms` (microseconds taken for milliseconds) is accepted; the lot stays for 57,000 years. Fix: `needs end <= now() + 366 days`. The same for `Escrow.deadline`.
- **L15. `subscription` collects arrears.** RUN: budget used up, 150 days pass, the customer adds 10 BHRAM, the shop takes five prices in one minute. The text says "once per period, never more". Fix: periods with too little budget lapse (`taken` jumps to the current period), or say it.
- **L16. `lending` compounds when somebody calls.** At `rate_bps` 10,000 a debt of 1,000 is 2,000 after a year without calls, 2,718 with a call every hour, and anybody can call (`lend` of a few micro). Fix: say that the rate is compounded, or count simple interest from one start.
- **L17. A promise can hide in a function's name.** RUN: `fn only_the_saver_is_paid(k: Key) -> Bool { return k == k; }` and `ensures only_the_saver_is_paid(saver)` compile, and the operator takes all. Fix with L1: print the function's body under the promise, or put it in place.
- **L18. "Smallest fee, at most".** `bhram-script cost`, the browser and the wallet's `ActionView.fee` leave out asset notes (30 micro each). For a plain call of the pool's `buy_b` the shown "at most" is too low. Fix: count one note per foreign coin parameter and say "plus 0.000030 for each further note".
- **L19. Epoch recount keeps every package decoded.** `held()` holds all packages with a living contract in memory at once. One of 48 KiB costs 4.9 BHRAM once and becomes very roughly 0.7 MB (estimate). Only `holds` is needed: keep that and drop the rest.
- **L20. The shown rules leave out `needs`.** The wallet lists promises and the action's name, not who may call it. A package has no such list. The expression form of L1 should carry `needs` too.
- **L21. Notice can be shorter than the exit.** `upgrade ... after 7 days` is accepted in a contract whose own longest wait is 30 days, so people cannot leave under the old rules. An upgradable token without a mint action can also get one, since the mint right is always held. Say both beside "can change", with the key's address and the number of days (the wallet has only yes or no).
- **L22. Smaller differences between text and bytes.** Core takes `Bytes<0>` and up to 32,736 bytes (the text: 1 to 1,024), an action named `create`, and a parameter with the name of a term; `retire` can never be used in a contract that lives on, though the text offers it as a way to end minting.

---

## Tried and failed (the thing held)

By reading to the end of each path, unless a run is named; the repository's own fuzz tests were not run again by me.

- **Copy or lose a coin in bytecode**: `Move`, `Take`, `Put`, `Pack`, `Call` with one register twice, a coin as result twice, into itself, over a full one, on one side of an `If`, inside a `Loop` whose body ends, in a branch that stops; through `Return` with values left; through `Keep` with a mint right moved to another register. The verifier refuses each, and the machine and `balance()` count again.
- **Two assets as one**: types carry the asset's index, the ledger refuses two places with one id, `Param` cannot be own or native twice.
- **Mint above the cap in steps**: supply is counted within the call and again in the record.
- **Settle two debts with one payment**: tags carry their type; one payment has one receiver; across steps each contract pays with its own money.
- **Call back, call twice, change order inside a run**: no calls between contracts, payments run no code, steps are signed in order.
- **Borrow a signature**: `signed` sees only what the step was lent; a signature lent to one step is not in the next. A malicious contract gets nothing it can keep.
- **Take from an account that did not sign**, or from a co-signer through the common purse: `guarantees()` counts by heir over inputs, outputs and all notes.
- **Recovered keys**: old keys open nothing, payouts to an old address belong to the heir. One heir of two owners counts as two owners in `std.keys`, but whoever arranges that already holds both backup keys.
- **A payout that can be made to fail**: the zero key cannot be decoded, notes have no smallest amount, ids do not collide. I found no receiver that can block a refund (auction, clearing, safe).
- **Machines that disagree**: whole numbers only, ordered maps, no size of the machine in any result (a list index above 32 bits is the same refusal in a 32-bit browser), limits on nesting before recursion.
- **Verified cost below counted cost**: each formula grows with each size; the verifier takes the largest. No instruction found whose real count exceeds the stated one.
- **Verifier as a target**: an `If` clones the live list (1,024 bytes) for 11 bytes of code; about 25 ms for a full package (estimate) against 49 units charged.
- **Pool**: first deposit, gifts, rounding in `add`, `leave`, swaps; every rounding is against the caller; `least` limits a sandwich.
- **Lending parts and debt**: I looked for `debt == 0` with `parts > 0`, which would stop all borrowing by a division by zero. Debt never falls below the number of parts: full repayment leaves floor(D * q / P) >= q, partial repayment and borrowing keep it, interest only adds.
- **Savings and safe**: every order of requests, refusals and deposits I could think of. The frozen state in a dispute is described in the file and is a decision, not a fault. A stolen recovery key does freeze the money until both keys agree.
- **Clearing**: circles with a debt twice, ids that move, paying during a clearing: refused or harmless.
- **Upgrade**: swapping the announced code, activating early or late, calling old code after activation: refused. Sizes and costs are looked up by package, so a new one cannot be called at the old price.
- **Hidden text in source**: look-alike letters, reversed text, comments inside promises (comments are not in the shown text).

## Not judged
- Real times on a slow computer; the cost figures above marked as estimates.
- The pool of waiting transactions (needed for L6 and L9's exact chance of success).
- z3 itself.

---

## Failing tests

One file, `crates/bhram-programs/tests/attack_lang.rs`. Each test states what should be true and fails on c165814. L10 fails only in a release build. L12 needs a design decision first, and L13 is covered by L6's test once `cancel` waits for `join_by`.

```rust
//! Attacks on the language. Every test here states what should be true
//! and fails on lang c165814.
mod common;
use bhram_core::*;
use bhram_lang::prove::{judge, Verdict};
use bhram_ledger::params::MIN_BLOCK_MS;
use bhram_programs::*;
use bhram_vm::verify::measure;
use bhram_vm::{fees, run, verify, Asset, Block, Entry, Env, Field, Func, Instance, Instr, NoStorage};
use bhram_vm::{Op, Package, StructDef, Type, Value};
use common::*;
use std::time::Instant;

const DAY: u64 = 86_400_000;

fn entry(name: &str) -> String {
    let s = example(name);
    s[..s.find("\ntest \"").unwrap()].to_string()
}
fn fails(source: &str) -> Vec<String> {
    let c = compile(source).unwrap_or_else(|e| panic!("{}", e.show(source)));
    let bad = |r: bhram_lang::scenario::Report| r.failed.map(|f| f.1);
    c.test().into_iter().filter_map(bad).collect()
}

// L1
#[test]
fn a_promise_without_its_check_is_refused() {
    let mut p = compile(
        "language 1;
contract Vault { terms { owner: Key } holds { money: Coin<BHRAM> }
 create(owner: Key, money: Coin<BHRAM>) { keep; }
 action spend(to: Key) { pay(money, to); close; } }",
    )
    .unwrap()
    .package;
    p.claims = vec!["spend: signed(owner) and paid(owner) == old(value(money))".into()];
    assert!(verify(&p).is_err(), "a false promise is accepted");
}

// L2
#[test]
fn a_promise_is_shown_whole_or_visibly_cut() {
    let pad = " and paid(customer) >= 0.0 BHRAM".repeat(3);
    let source = format!(
        "language 1;
contract Keeper {{
  terms {{ customer: Key }}
  holds {{ pot: Coin<BHRAM> }}
  create(customer: Key, pot: Coin<BHRAM>) {{ keep; }}
  action pay_out(to: Key)
    ensures paid(customer) == old(value(pot)){pad} and old(value(pot)) >= 0.0 BHRAM and true and true and (true) or to != customer
  {{ pay(pot, to); close; }}
}}"
    );
    let c = compile(&source).unwrap();
    let said = &c.package.claims[0];
    assert!(said.contains("to != customer") || said.ends_with("..."), "{said}");
}

// L3
#[test]
fn no_asset_can_call_itself_bhram() {
    let source = "language 1;
contract Points { asset BHRAX { decimals 6, cap 1_000_000.0 } holds { right: MintRight<BHRAX> }
 create() { keep; }
 action issue(n: Amount<BHRAX>, to: Key) { pay(mint(right, n), to); keep; } }";
    let mut p = compile(source).unwrap().package;
    for a in &mut p.assets {
        if let Asset::Own { symbol, .. } = a {
            *symbol = "BHRAM".into();
        }
    }
    measure(&mut p);
    assert!(verify(&p).is_err());
}

// L4
#[test]
fn a_test_does_not_close_what_the_network_keeps_open() {
    let source = r#"language 1;
contract Pot {
  terms { owner: Key }
  map gave: Key => Amount<BHRAM>;
  holds { pot: Coin<BHRAM> }
  create(owner: Key) { pot = zero<BHRAM>(); keep; }
  action give(from: Key, money: Coin<BHRAM>) { gave[from] = value(money); put(pot, money); keep; }
  action finish() needs signed(owner) { pay(pot, owner); close; }
}
test "end" {
  create(key("owner"));
  call give(key("ana"), 5.0 BHRAM);
  call finish() by key("owner");
  expect close;
}"#;
    let failed = fails(source);
    // What the network says to the same calls.
    let mut w = World::new(DAY);
    let ana = key(3, 0);
    w.c.fund(&ana, 1);
    let p = w.publish(&ana, source);
    let id = w.start(&[&ana], M, create(&p, vec![], &[], vec![k(&ana)]));
    let give = call(&p, id, "give", &[], vec![k(&ana), coin(5 * M)]);
    w.run(&[&ana], plan(6 * M, vec![give]));
    let end = call(&p, id, "finish", &[&ana], vec![]);
    w.refused(&[&ana], plan(0, vec![end]), "cannot close");
    assert!(!failed.is_empty(), "the test is green, the money is stuck");
}

// L5
#[test]
fn a_proof_does_not_carry_yesterdays_clock_into_today() {
    let ask = |q: &str| -> std::io::Result<String> {
        use std::io::Write;
        let mut c = std::process::Command::new("z3")
            .args(["-in", "-T:20"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        c.stdin.take().unwrap().write_all(q.as_bytes())?;
        let o = c.wait_with_output()?;
        Ok(String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string())
    };
    for (source, action) in [
        (
            "language 1;
contract Timed { terms { end: Time } state { n: Int } holds { pot: Coin<BHRAM> }
 invariant before(end);
 create(end: Time, pot: Coin<BHRAM>) { n = 0; keep; }
 action touch() { n += 1; keep; } }",
            "touch",
        ),
        (
            "language 1;
contract Lie { terms { owner: Key } state { n: Int } holds { pot: Coin<BHRAM> }
 invariant n == 0 or units(paid(owner)) == n;
 create(owner: Key, pot: Coin<BHRAM>) { n = 0; keep; }
 action part(x: Amount<BHRAM>) needs x > 0.0 BHRAM { pay(take(pot, x), owner); n = units(x); keep; }
 action look() ensures n == 0 { keep; } }",
            "look",
        ),
    ] {
        let c = compile(source).unwrap();
        for q in c.questions(3).iter().filter(|q| q.action == action) {
            println!("QUESTION {action}: {}\n{}END", q.promise, q.smt);
        }
        for (a, promise, v) in judge(&c.questions(3), ask).unwrap() {
            assert!(
                a != action || !matches!(v, Verdict::Proven { .. }),
                "{a}: {promise} is called proven and can fail"
            );
        }
    }
}

// L6
#[test]
fn a_host_who_sees_a_guess_cannot_leave() {
    let source = entry("flip")
        + r#"
test "the guess waits, the host leaves" {
  create(key("host"), sha3("0123456789abcdef1"), 1.0 BHRAM);
  fails call cancel() by key("host");
}"#;
    assert_eq!(fails(&source), Vec::<String>::new());
}

// L7
#[test]
fn every_price_can_fall_and_rise() {
    let source = entry("lending")
        + r#"
test "from 4 down and up" {
  create(key("feed"), 0, 4, 1_000.0 BHRAM, key("lender")) by key("feed");
  wait 1 minutes;
  call set_price(3) by key("feed");
  wait 1 minutes;
  call set_price(4) by key("feed");
}"#;
    assert_eq!(fails(&source), Vec::<String>::new());
}

// L8
#[test]
fn what_stays_for_ever_is_paid_for() {
    let mut w = World::new(DAY);
    let ana = key(3, 0);
    w.c.fund(&ana, 5);
    let p = w.publish(
        &ana,
        "language 1;
contract Rain { asset D { decimals 0, cap 1_000_000_000 } holds { right: MintRight<D> }
 create() { keep; }
 action rain(to: Key) { for i in 0..64 { pay(mint(right, 1 D), to); } keep; } }",
    );
    let id = w.start(&[&ana], M, create(&p, vec![], &[], vec![]));
    let victim = key(3, 1);
    let step = call(&p, id, "rain", &[], vec![k(&victim)]);
    let tx = w.run_tx(&[&ana], plan(0, vec![step; 8]));
    let fee = tx.fee.micro();
    println!("rain x 8: fee {fee}");
    w.go(tx);
    let notes = notes_of(w.store(), &victim.commit());
    assert_eq!(notes.len(), 512);
    let bytes: u64 = notes
        .iter()
        .map(|n| n.1.to_bytes().len() as u64 + fees::RECORD_BYTES)
        .sum();
    assert!(
        fee >= bytes * fees::STORAGE_PER_BYTE,
        "{fee} micro for {bytes} bytes, {} by the table",
        bytes * fees::STORAGE_PER_BYTE
    );
}

// L9
#[test]
fn refused_work_does_not_push_out_honest_calls() {
    let mut w = World::new(DAY);
    let (eve, ana) = (key(3, 0), key(3, 1));
    w.c.fund(&eve, 2);
    w.c.fund(&ana, 2);
    let busy = "language 1;
contract Busy { state { n: Int } holds { c: Coin<BHRAM> }
  create(c: Coin<BHRAM>) { n = 0; keep; }
  action spin() { for i in 0..600 { for j in 0..50 { n = rem(n * 31 + i + j, 1_000_003); } } keep; }
}";
    let b = w.publish(&eve, busy);
    let id = w.start(&[&eve], 2 * M, create(&b, vec![], &[], vec![coin(M)]));
    let mut bad = plan(0, vec![call(&b, id, "spin", &[], vec![]); 3]);
    // Refused at the very end, after all the work; the same note each time.
    bad.guarantees = Some(vec![]);
    let mut txs = vec![];
    for i in 0..10 {
        bad.ahead = 60_000 + i;
        txs.push(w.run_tx(&[&eve], bad.clone()));
    }
    let honest = w.publish_tx(&ana, &compile(&example("escrow")).unwrap().bytes);
    txs.push(honest.clone());
    let inside = |txs: &[Tx]| {
        let (block, refused) = w.c.build(MIN_BLOCK_MS, txs);
        println!("{} refused: {:?}", refused.len(), refused.first().map(|r| r.1.to_string()));
        block.is_some_and(|b| b.txs.iter().any(|t| t.hash() == honest.hash()))
    };
    assert!(inside(&[honest.clone()]), "alone it goes in");
    assert!(
        inside(&txs),
        "ten free refusals shut every module out of the block"
    );
}

// L10
#[test]
fn loading_a_contract_costs_what_it_says() {
    let f = |name: &str, locals, body| Func {
        name: name.into(),
        effects: 0,
        params: vec![],
        results: vec![],
        locals,
        body,
        cost: 0,
    };
    let o = |op, regs: Vec<u16>| Instr::Op { op, imm: 0, regs };
    let list = Type::List(Box::new(Type::Struct(0)), 1_023);
    let state: Vec<Field> = (0..30)
        .map(|i| Field {
            name: format!("f{i}"),
            ty: list.clone(),
        })
        .collect();
    let mut start: Block = vec![Instr::Const {
        d: 0,
        raw: 1_023u32.to_le_bytes().to_vec(),
    }];
    start.extend((1..30).map(|i| o(Op::Copy, vec![i, 0])));
    start.push(o(Op::Keep, vec![]));
    // The second case: a call with 1000 registers of a deep type.
    let deep = (0..8).fold(Type::Bool, |t, _| Type::List(Box::new(t), 1));
    let int = |d, n: u64| Instr::Const {
        d,
        raw: n.to_le_bytes().to_vec(),
    };
    let calls = vec![
        int(30, 1_000),
        Instr::Loop {
            i: 31,
            count: 30,
            max: 1_000,
            body: vec![o(Op::Call, vec![])],
        },
        o(Op::Keep, vec![]),
    ];
    let base = |state: Vec<Field>, create, actions, funcs| Package {
        name: "Heavy".into(),
        enums: vec![],
        structs: vec![StructDef {
            name: "E".into(),
            fields: vec![],
        }],
        assets: vec![Asset::Native],
        terms: vec![],
        state,
        maps: vec![],
        holds: vec![],
        upgrade: None,
        messages: vec![],
        claims: vec![],
        funcs,
        create,
        actions,
    };
    let mut a = base(
        state,
        f("create", vec![], start),
        vec![f("poke", vec![], vec![o(Op::Keep, vec![])])],
        vec![],
    );
    let shift = |b: Block| -> Block {
        // No fixed registers in the second package.
        b.into_iter()
            .map(|i| match i {
                Instr::Const { d, raw } => Instr::Const { d: d - 30, raw },
                Instr::Loop { i, count, max, body } => Instr::Loop {
                    i: i - 30,
                    count: count - 30,
                    max,
                    body,
                },
                x => x,
            })
            .collect()
    };
    let mut b = base(
        vec![],
        f("create", vec![], vec![o(Op::Keep, vec![])]),
        vec![f("poke", vec![Type::Int, Type::Int], shift(calls))],
        vec![f("wide", vec![deep; 1_000], vec![o(Op::Return, vec![])])],
    );
    let env = Env {
        now_ms: 1,
        id: [0; 32],
        signers: &[],
        supply: &[0],
        storage: &NoStorage,
    };
    for (name, p) in [("empty structs", &mut a), ("deep registers", &mut b)] {
        measure(p);
        verify(p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let bytes = p.to_bytes();
        let first = run(p, Entry::Create, vec![], &env).unwrap().instance.unwrap();
        let kept = encode_args(&first.state);
        let cost = p.actions[0].cost
            + fees::step_cost(bytes.len() as u64, fees::state_bytes(p), 0);
        let mut best = u128::MAX;
        for _ in 0..10 {
            let t = Instant::now();
            let p = Package::from_bytes(&bytes).unwrap();
            let inst = Instance {
                terms: vec![],
                state: p.decode_values(&p.state, &kept).unwrap(),
                holds: vec![],
            };
            let out = run(&p, Entry::Action(0, &inst), vec![], &env).unwrap();
            let _ = encode_args(&out.instance.unwrap().state);
            best = best.min(t.elapsed().as_nanos());
        }
        let per = best as f64 / cost as f64;
        println!("{name}: {per:.1} ns per unit, meant to be 10");
        if !cfg!(debug_assertions) {
            assert!(per < 15.0, "{name}: {per:.1} ns per unit");
        }
    }
}

// L11
#[test]
fn a_contract_that_can_owe_more_than_64_payments_is_refused() {
    let source = "language 1;
contract Share { state { members: List<Key, 100> } holds { pot: Coin<BHRAM> }
 create(pot: Coin<BHRAM>) { members = []; keep; }
 action join(k: Key) { push(members, k); keep; }
 action divide() { let each = div_down(value(pot), len(members));
  for m in members { pay(take(pot, each), m); } burn(pot); close; } }";
    assert!(compile(source).is_err(), "with 65 members the pot is stuck");
}
```
