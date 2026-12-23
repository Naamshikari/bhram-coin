# Safe by default: pocket, vault, stop button, heir

Owner's yes of 22 Dec 2026 to invention C in `docs/research/FRONTIER.md` (failure 9 there: people lose money to force, fraud and forgetting). Code: the contract `crates/bhram-lang/examples/pocket.bhs`, the app's rules `crates/bhram-wallet/src/policy.rs`. What is built and tested, and what is not, stands at the end.

## 1. The rules, one sentence each

1. **Pocket.** In any 24 hours at most your limit leaves at once; everything else waits 24 hours, and you can stop it.
2. **Offline money is pocket.** What you can pay without internet counts towards the same limit.
3. **Strangers.** A first payment above 10 BHRAM to somebody you never paid waits 30 minutes, and you can stop it.
4. **Changes.** Safer at once, looser after 24 hours.
5. **Heir.** If neither of your keys signs anything for a year, the person you named may ask, and gets the vault 30 days later unless you sign.

"Any 24 hours" is not a calendar day: nobody gets two limits around midnight. "Never paid" ends 24 hours after a first payment is final, so a small test payment opens nothing, and small payments to several strangers in 24 hours are added up.

| Setting | Starts at | Safer is | Counts at once | Waits 24 h |
|---|---|---|---|---|
| Limit | 50 BHRAM | lower | lowering | raising |
| Large, for strangers | 10 BHRAM | lower | lowering | raising |
| Wait for strangers | 30 minutes (0 to 7 days) | longer | lengthening | shortening |
| Heir | nobody | - | both ways | - |

50 and 10 are guesses, because BHRAM has no price; the app asks at the first start, "How much do you spend on a normal day?", and offers 50. The heir changes at once because an heir can do nothing for a year and every signature starts that year again.

## 2. Who enforces what

An app rule does not stop somebody who has the key: he uses another app. A rule of the network does.

| Rule | Network (contract `pocket`) | App | Holds against a stolen key |
|---|---|---|---|
| Limit for money in the vault | `spend`: sum of the last 24 h, at most 16 payments | the same limit | yes |
| 24 h for the rest | `ask`, `finish` | shows it on every device | yes, if somebody says no in time |
| Limit for ordinary money (not in the vault yet) | no | `over_pocket` | **no** |
| Offline money within the limit | only through the vault: nothing above the limit gets out to be loaded | `offline_over_pocket` | **what was loaded before is lost** |
| 30 minutes for a stranger | no | `stranger` | **no**, and it need not: it is for a person being persuaded. A thief with the key is held by the limit |
| Raising the limit | `set_limit` | the same | yes |
| Raising "large", shortening the wait | no | `Rules::change` | no |
| Heir | `inherit`, `finish_inherit` | life sign, warning | yes |

Consequences, said plainly:
- **The safe has an address of its own** (`bhrv1...`, the contract's number). Money sent there never lies outside. Ordinary addresses keep working; what lands on them goes into the safe at the next refresh, all but 2 BHRAM for fees, and a thief with the key who is faster gets that payment. A payer whose own coins are in a safe pays straight from safe to safe, see section 3.
- With the key, somebody can take at once what is left of today's limit, plus the ordinary coins (about 2 BHRAM). The app shows this number (`within_reach`).
- Payments go out of the safe by themselves: within the limit at once (`spend`), above it as a request that leaves after 24 hours (`ask`). The preview says so (`asked`: receiver, amount and note as they were typed). The note stays on this device with the payment, on every way through a safe.
- Coins the owner takes out for himself (staking, private money, offline money) stay outside for 24 hours before the wallet puts them back.
- The app's clock is the time of the newest certified block. A thief can set a phone's clock forward, not that.
- During the 30 minutes nothing is signed. Stopping deletes the plan; there is nothing that could still happen.
- Everybody can read a contract: how much is in the vault, the limit, the recovery address and the heir's address. That is the price of a rule everybody can check. Use an address for the heir that is used for nothing else. Private money cannot be in the vault today.

## 3. The contract

Terms: `owner`, `recovery`. The owner's key is the one in daily use; the recovery key is somewhere else.

| Call | Who | Effect |
|---|---|---|
| `spend(n, to, door)` | owner | pays now, within the limit |
| `ask(n, to, door)`, then `finish` | owner, then anyone | pays after 24 h, to nobody but the one named |
| `take_request_back` | owner | ends his own request |
| `set_limit(n)` | owner | lower now, higher after 24 h |
| `refuse` | recovery | stops a request and closes the pocket. From then on the owner's key alone gets nothing |
| `rescue` | owner | everything to the recovery address, at once |
| `fetch`, then `finish_all` | recovery, then anyone | everything to the recovery address after 7 days, 30 after a no |
| `refuse_fetch` | owner | the no to that |
| `agree(to)`, then `finish_all` | both keys, then anyone | everything to a new address after 24 h |
| `set_heir(k)`, `alive` | owner; either key | |
| `inherit`, then `finish_inherit` | heir, then anyone | after 365 days of silence, then 30 more |

It is `savings.bhs` (reviewed move by move on branch `lang`) with a pocket and an heir. With it in the app, `savings` and `safe` have no use there any more; whether they stay as examples is the coordinator's decision. An unfinished request does not close the pocket, but the pocket cannot take money that is already promised to it.

Cost: about 0.0019 BHRAM a call (0.0010 more for the two that pay, which may have to open another safe) at the smallest fee, and a storage deposit when it starts, which comes back when it ends. 8,207 bytes of code. Every network has it from its first block, and that of the plain vault and of the money armed for one shop (`crates/bhram-slip/contracts/armed.bhs`) too: the compiled packages lie in `crates/bhram-programs/packages`, their hashes are part of the genesis, and a test compares them with the source. Nobody publishes them.

**From safe to safe.** `spend` and `ask` name the receiver twice: the number of his safe (`door`) and an address (`to`) for the case that this safe takes nothing. For a safe the wallet puts its recovery address there, as the safe itself names it; for an ordinary address `door` is nothing. The coins go straight into the safe, at once or when `finish` is called after 24 hours, whoever calls it: he chooses nothing and gets nothing. Nobody but the payer himself (`take_request_back`, `rescue`) and his recovery key can still stop the request. If the safe is closed or takes no coins at that moment, the same payment goes to the recovery address: the payer's safe is never held up, and the coins always have an owner.
The language has one general means for it, `pay(coin, key, contract)` (docs/BHRAM-SCRIPT.md, section 4), and nothing in the network knows the safe by name. What the prover shows: a request holds exactly the sum, the address and the safe that were asked for; `finish` changes none of them and hands the whole sum over for that safe, or to that address (`paid_into`). That the coins land in the safe and not beside it is the ledger's part, held by its tests.
What it means for a thief: after a `rescue` late payments follow the rest of the money to the recovery address, so the stolen daily key gets nothing of them. The other way round, somebody who has stolen the *recovery* key can stop the safe with it, and then gets what others had already asked to pay into it. The payer's wallet looks at the safe that a waiting request names at every refresh. If it has been closed or stopped since, the wallet says so loudly (`leaving.shut`) and no longer finishes the request by itself; the payer asks the receiver and presses "take back" or "finish". This is a warning and not a lock: anyone else can still call `finish`. A new payment to such a safe is refused by the wallet at once.

**The recovery key of somebody new.** The vault needs a second key, and a newcomer has none. The app offers, in this order: *paper* (the app makes a second set of 24 words, shows it once, keeps only the address), *my other device*, *a person I trust*. It must not be derived from the first 24 words, because those are stored on the device and a thief who breaks it would hold both keys. The recovery wallet needs a little BHRAM for fees, or it can say nothing in the hour it is needed: the app sends 1 BHRAM there when the vault starts. Until this step is done there is no vault, only the app's rules, and the start screen says so in one line.

## 4. Words on the screen

Start: "50 BHRAM in your pocket. 950 in the vault." and below "Somebody with this phone and its key can take at most 80 BHRAM now."
Level `info` is a line, `confirm` a box to press, `wait` has no "send anyway".

| Code | Level | Text |
|---|---|---|
| `new_payee` | info | You have never paid this address before. |
| `stranger` | wait | You have never paid this address before. A first payment this large waits 30 minutes, and you can stop it until then. If somebody is on the phone telling you to hurry, hang up. |
| `over_pocket` | wait | This is more than your pocket of 50 BHRAM for 24 hours. It waits 24 hours, and you can stop it until then. |
| `offline_over_pocket` | block | Money for paying without internet belongs to your pocket. With this it would be 60 BHRAM, and your pocket is 50. |
| `after_test` | confirm | Your first payment there is less than a day old. Swindlers ask for a small one first, to win trust. |
| `looks_alike` | confirm | This address looks like bhr1..., which you have paid, but it is another one. Someone may have made it to deceive you. |
| `clipboard_changed` | confirm | The copied address changed by itself. First it was bhr1.... A program on this device may be swapping addresses. |
| `above_habit` | confirm | This is far more than you usually pay. Your largest payment in the last 90 days was 12 BHRAM. |

Waiting payment: "20 BHRAM to bhr1... leave in 24 minutes." Buttons: **Stop**, Leave it.
Leaving vault, on every device: "900 BHRAM leave the vault in 21 hours. If this was not you, stop it." Buttons: **Stop it** (`rescue`; with the recovery key `refuse`), Take it back.
Raise: "Your pocket grows to 200 BHRAM tomorrow at 14:05." Button: **Keep 50**.
Heir asks: "Your heir says you have been silent for a year. The vault goes to them on 3 March. Unlock to say you are here." Button: **I am here**.
What the app must never say: that a robber cannot hurt you, that a payment was checked, that an address is safe.

**Where the hints get their facts.** Only from this device: the wallet's own payments and the chain's history of it. No server is asked, so nobody learns whom you are about to pay.
- *Never seen*: final outgoing payments only. An address that sent you dust stays a stranger. After a restore the public history comes back from the chain; private payees are strangers again.
- *Looks alike*: the same three letters behind the fixed start and the same three at the end. By chance that is one in 2^30.
- *Habit*: more than three times the largest of at least five payments in 90 days.
- *Clipboard*: only a change that happens while the app is in front. A program that swaps the address before you come back to the app is not seen; compare the address with the one you were given, in groups of four.

## 5. Attacks

**A robber with a gun.** He gets the pocket and what is left of the limit. He can force a request, a higher limit and an own address as heir; all of them wait, and the victim or the holder of the recovery key stops them within 24 hours. If he takes the phone, the first 24 words on any other device, or the recovery key, do it. What helps is that this is known: a shop with a time lock is robbed of the till.
Left open: he holds the victim for a day; he has the paper as well (then both sides have both keys, and the one who acts last before the end wins, so keep it in another place); he does not believe it. No rule can tell a forced signature from a free one, and no rule stops violence.

**A scammer on the phone.** The first large payment waits half an hour, long enough to hang up and call somebody. "Send one first to try" opens nothing for a day; splitting among addresses is added up; loosening the rules takes a day. If he makes the victim read out the words, he has the key and gets the pocket; the vault waits.
Left open: a patient scam of weeks. After the first day the address is known, and then one limit a day can go. `above_habit` is all there is. Whoever is made to press "ask" and leave it for 24 hours loses the vault's money.

*Ways around the 30 minutes, looked for on purpose* (outside review, 22 Dec). Adding the address to the address book changes nothing: `Facts` does not contain the book, and only a final payment that is a day old makes somebody known. Paying through a lock, a group, a contract, the private pool or out of the vault meets the same check. `home`, the owner's own addresses, is worked out from keys and never typed in; an app that let people add to it would open the door. One way is left: offline money handed over in person does not wait, because it cannot; it is never more than the pocket. A stop never waits.

*The false vault.* A swindler has the victim make a vault with his address for recovery and then press "Stop it", which never waits. So a first sum above 10 BHRAM into a new vault waits 30 minutes too (`new_vault`), unless the recovery address was paid before or the vault is a day old. Not caught: somebody talked into filling it over days.

*Groups.* Who starts a payment out of a shared note is held by the rules, who approves it is not: several owners are the protection there. Such payments do not count against the pocket.

**A thief with the unlocked phone.** In the app he has one limit in 24 hours, and only 10 BHRAM of it to his own address without the 30 minutes. Showing the words needs the password. The clock of the phone does not help him.
Left open: the owner must notice within 24 hours. A phone that is broken open is a stolen key: two limits at worst, then one a day until `rescue` or `refuse`.

**An heir who comes too early.** For 365 days after the last signature the network refuses the request. Afterwards he can ask, and 30 days pass in which every signature of either key sends him away and starts the year again, so asking again and again brings nothing. The app gives a life sign by itself when the owner unlocks it and the last one is older than 180 days.
Left open: a year in prison or in a coma with nobody holding the recovery key. An heir who has one of the keys and keeps the year from ending harms only himself. A thief with the owner's key can name himself heir, and it helps only against somebody who never signs again; the app shows the heir on the vault screen.

**A stolen recovery key.** It can close the pocket and ask for everything; that waits 7 days, and the owner says no. Then neither key moves the money alone, and `agree` with both ends it. `rescue` would be a gift in this case: the app offers it only when the request came from the owner's key.

**A program that swaps addresses, or poisoned history.** See the hints. The real protection is rule 3.

## 6. Interface for the app

In `prepare`, after the preview (one call, branch `money`):
```rust
policy::check(&action, preview.total, &facts, &state.rules) -> Vec<Notice>
Notice { code, level: info | confirm | wait | block, text, until_ms }
```
`Facts`: `now_ms` = `State.chain_ms`; `home` = own addresses (public and private, wallets taken over), the numbers of the vaults it **owns** and of their code; `vaults` = every vault it has a key of, so that a no is never delayed (those with only the recovery key are not in `home`: anybody can name you there and ask for a deposit); `paid` = `policy::paid(&state, &vaults)`; `offline` = free deposit + what backs own notes + notes held; `clip` from the screen; `waiting_since_ms` = the chain's time when this very action was put aside.

**Built** (`wallet_policy.rs`; Rust, browser and command line have the same names): `Preview.notices`; `confirm` asks the rules again and throws `WAITS` or `AGAINST_RULES`; `wait_start(draft)`, `wait_stop(id)`, `wait_send(id)` (gives a preview for `confirm`), `waits()`, `pocket()`, `set_pocket(values)`, `shared_wait(note, to)` before `shared_start`, `saw_clipboard(first, now)`. Command line: `pocket`, `waits`, `wait-stop`, `wait-send`; `send` begins the wait by itself. A wait is good for one payment and ends seven days after its time. The first setting of a wallet that never had coins counts at once. A payment that waited does not use up the limit it waited for.

`confirm` refuses a draft with `wait` or `block`. For `wait` the wallet keeps `{ action, since_ms }` unsigned in `State` and prepares it again after `until_ms`; the check then finds it has waited. Fees and coins are worked out new. Merging two copies of the state must not bring a stopped one back.

`State` gets `rules: Rules` (serde default: the values above). `Rules::change(values, chain_ms)`; the screen shows `at(now)` and `waiting(now)`. **One press on the limit does both**: `Rules::change` and the contract's `set_limit`.

**The safe** (`wallet_pocket.rs`, `savings.rs`; same names in the browser, `vault ...` in the command line):
1. `second_words()` shows 24 new words, `second_words_written(answers)` asks for three and gives the recovery address. Never saved.
2. `prepare_vault(Act::StartPocket { amount: first_amount(), recovery, limit, heir })`, then `confirm`.
3. After every refresh, once the owner has opened the wallet: `chores()`. It pays out due requests of this device, puts coins into the safe, gives the recovery wallet its fees, and a sign of life after 180 days.
4. `pocket()` gives `contract` and `address` (show this one to be paid), the limit, what is left, `reach`. The limit is changed with `Act::SetLimit`; `set_pocket` keeps only the rules for strangers then.
5. `vaults()`: `VaultView.pocket` and `is_heir`. An heir calls `follow_safe(address)` once; the network's list does not lead there, because the heir can change.

The plain vault with two keys (`Act::Start`) stays for those who want it.

## 7. State of the work, 23 Dec 2026

Run and seen: the 12 tests of the contract; the random walk against a separate description, in Rust and through the playground module; seven deliberate faults in the contract, each noticed; the unit tests of the wallet (55); four tests of the wallet on a toy chain (`confirm` refuses during the wait, a stop in another window holds, two drafts or two windows do not get two pockets, looser only after a day).
Three tests of the safe on the test ledger: the network refuses more than the limit also for a copy of the wallet without rules, and payments find their way; the heir after a year; the second words bring everything back.
Also run and seen on 23 Dec: the live test `a_safe_on_a_real_network` with four nodes and the command line, before the payment into another contract was built.
With it (debug build, 23 Dec): from safe to safe within the limit and into itself; a stranger finishes a request and the coins go into the safe it names; a closed and a disputed safe; six contracts made to disturb the payer; the same through the wallet. Every promise of the contract proven by z3 with loops up to 3 rounds.
The prover's tests ran here with z3 on 23 Dec: all 76 promises of `pocket`, lists up to three entries long, and two faults put in on purpose were caught.
Not run yet with it: the live test, and the seven faults of the contract again.
Written, compiled, not seen running yet: the browser in use.
Not built: the screens of the desktop app, the notice to a phone that is asleep, private money inside a safe. Nobody outside has reviewed the code, and nobody has tried the texts on ordinary people.
The owner keeps 50 and 10 BHRAM as starting numbers; everybody can change them.
