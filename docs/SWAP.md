# The balance swap: design, attacks, verdict (22 Dec 2026)

Two people lock BHRAM together. The **steady side** (Ann) keeps the value of her part in a currency. The **swing side** (Bob) takes the rises and the falls. No coin is made, nobody issues anything, and nobody promises a price.

**Verdict: built, and switched off.** The arithmetic works. What is missing cannot be programmed: a real market price for BHRAM, people who want the swing side, and a lawyer's word that ordinary people may use it. The owner decided on 22 December 2026: it is in the code, off, and is opened when section 9 is true.

**The one switch:** `node packaging/build.ts --swap`. It builds the app with the feature `swap` and the window with `BHRAM_SWAP=1`; the app's build script refuses a mix of the two. Without it the contract is not among the templates, the wallet and the app have no code for it, and the window has not one word of it (`apps/desktop/tests/swap.test.ts` reads the built window). There is no setting in the app that turns it on. What a switch cannot do: BHRAM Script is open to everyone, so anybody can publish the same contract as a file of their own, and the general Contracts screen would show it like any other.

Where things are: contract `crates/bhram-lang/examples/swap.bhs`, tests `crates/bhram-lang/tests/swap.rs`; wallet `crates/bhram-wallet/src/swap.rs` and `wallet_swap.rs`; app `desk_swap.rs` and `ui/src/screens/swap.ts`; price model `docs/research/swap_model.py`. What was run and what was not: section 10.

Marks: [S] a source was read, [K] from memory and not checked, [D] derived here, [M] model data, not market data.

## 1. The contract

| Word | Meaning |
|---|---|
| `x`, `y` | BHRAM that Ann and Bob lock. The pot is `x + y` |
| `P0` | the start price: one side writes it, the other agrees by joining |
| `owed` | `x * P0`: what Ann keeps, in millionths of the currency |
| `P1` | the price at the end |

At the end Ann gets `min(pot, owed / P1)` BHRAM and Bob the rest. The rounding, below one millionth of a BHRAM, goes to Bob.

**The number the app must show, before signing and all the time after:**

```
safe price = owed / pot        safe fall = 1 - safe price / price now
```

> "You keep 200 dollars as long as BHRAM falls less than 33.3 % from today's price. If it falls further you get all 150 BHRAM, and they are worth less than 200 dollars. Nobody owes you the difference."

At the start the safe fall is `y / (x + y)`. The contract wants `y >= x`, so it is at least 50 %, and nobody can bet with more than twice their coins. (The 33.3 % above is the example of a margin of 50, which the contract refuses.) This is a limit of arithmetic, not of this design: the pot is worth `pot * P1`, and nobody can take more out of it than is in it [D].

| Action | Who | What |
|---|---|---|
| `create` | one side | writes all terms, names the other side and puts its own coins in; fixes the currency, `P0`, the end (at most 30 days) and 3 or 5 price sources |
| `join` | the other side | agrees to every term by bringing exactly its coins, within a day at most. A price that waits is a gift to whoever may take it (section 4), so the app proposes one hour |
| `cancel` | the first side; anyone once the time to join is over | all of it goes back |
| `add` | anyone | more margin, so a wider safe fall |
| `offer` | Bob | "until 15:00 you may take value out at this price", at most a day ahead |
| `spend` | Ann | pays a shop, or herself, from her value at exactly Bob's offered price |
| `agree` | both sign | any division, at any time; no price is asked |
| `leave_early` | Ann | moves the end to one hour from now. The price of that moment counts, which nobody knows yet |
| `say` | each source | the price as it was at the end; once; a tip for speaking |
| `fix` | anyone | takes the median: when all have spoken, or after one day if more than half have |
| `no_price` | anyone | after 14 days without a majority: the start price counts |
| `finish` | anyone | pays both and closes |

**What the contract promises** (checked by the network on every call; section 10 says what is proven): paying out never creates or loses a coin; Ann gets at least her claim and never more than her claim and the fee; she is whole to one unit or has the entire pot; a payment never costs Bob anything *at the price he offered*; no source and no stranger can direct a coin to a third person.

**What it cannot promise:** that a price is true; that a sale at that price is possible; that a side finds a new partner afterwards.

## 2. The numbers

The contract refuses a margin below the stake. The columns for margin 50 show why.

Ann locks 100 BHRAM at 2.00, so 200 are owed. Exact arithmetic, before fees. In brackets: what Bob won or lost on his own money.

| Price moves | Ann, margin 50 | Bob | Ann, margin 100 | Bob | Ann, margin 300 | Bob |
|---|---|---|---|---|---|---|
| -80 % (0.40) | 150 BHRAM = **60** | 0 (-100 %) | 200 = **80** | 0 (-100 %) | 400 = **160** | 0 (-100 %) |
| -50 % (1.00) | 150 = **150** | 0 (-100 %) | 200 = 200, just whole | 0 (-100 %) | 200 = 200 | 200 (-67 %) |
| -20 % (1.60) | 125 = 200 | 40 (-60 %) | 125 = 200 | 120 (-40 %) | 125 = 200 | 440 (-27 %) |
| 0 | 100 = 200 | 100 | 100 = 200 | 200 | 100 = 200 | 600 |
| +50 % (3.00) | 66.67 = 200 | 250 (+150 %) | 66.67 = 200 | 400 (+100 %) | 66.67 = 200 | 1,000 (+67 %) |
| +100 % (4.00) | 50 = 200 | 400 (+300 %) | 50 = 200 | 600 (+200 %) | 50 = 200 | 1,400 (+133 %) |
| +400 % (10.00) | 20 = 200 | 1,300 (+1,200 %) | 20 = 200 | 1,800 (+800 %) | 20 = 200 | 3,800 (+533 %) |

Two things to see. Ann gives up **every** rise. And after a fall of 80 %, which young coins do have, even three coins of margin for each of hers were not enough.

## 3. How often is Ann not whole? [M]

**Model data, not history.** Hourly steps, calm and stormy moods, sudden jumps, and a mean price that never changes; 20,000 paths each. "Older coin": 55 % yearly volatility when calm, 140 % in storms. "Young coin": 110 % and 280 %. These are choices. BHRAM will be a young coin, if it has a price at all. The model is mild: bitcoin fell about half within two days in March 2020 [K], while none of the 20,000 "older coin" paths did that in a week. Read these as lower limits.

| Margin per coin of Ann | Safe fall | Days | Older coin: not whole | Young coin: not whole | and then short by | Mean loss of value, young coin |
|---|---|---|---|---|---|---|
| 0.5 | 33.3 % | 7 | 0.38 % | 6.98 % | 15 % | 1.07 % |
| 0.5 | 33.3 % | 30 | 4.74 % | 27.12 % | 28 % | 7.48 % |
| 1 | 50 % | 7 | none seen | 1.47 % | 14 % | 0.20 % |
| 1 | 50 % | 30 | 0.60 % | 13.18 % | 26 % | 3.39 % |
| 1 | 50 % | 90 | 6.13 % | 36.13 % | 41 % | 14.84 % |
| 3 | 75 % | 7 | none seen | 0.01 % | 8 % | 0.00 % |
| 3 | 75 % | 30 | none seen | 1.75 % | 23 % | 0.39 % |
| 3 | 75 % | 90 | 0.14 % | 13.44 % | 36 % | 4.81 % |

- **Renewing every week for a year** with fresh margin, young coin: not whole at least once in 98 % of years with margin 0.5, in 54 % with margin 1, in 0.3 % with margin 3. The model takes weeks as independent; real storms come in groups.
- **`leave_early` helps most.** If Ann's wallet leaves when the price comes within 15 % of the safe price, "not whole" drops from 13.18 % to 1.67 % (young, margin 1, 30 days), and the mean loss from 3.39 % to 0.14 %. That needs her wallet online, working sources and a market where she can sell the coins. The figures count her as safe the moment the price is taken.
- **The day of waiting is real risk.** The price counts as of the end, but if one source is silent the coins come a day later. In that day they lost more than 5 % in 7.5 % of cases for the older coin and in 24.7 % for the young one (more than 10 %: in 1.6 % and 10.2 %).

## 4. Knowing the price

A chain sees nothing outside itself, so somebody's word is needed. Every way, with its attack:

| Way | Attack | Result |
|---|---|---|
| **Both sign** (`agree`) | The one who gains from waiting refuses, or demands a share for signing | Used first, never the only way: with a default behind it, the threat is worth only the delay |
| **Band signed by Bob** (FRONTIER B) | The shop gains from a low price and Ann does not care, so they always take the lowest edge. The upper edge protects nobody [D] | Replaced by **one offered price** |
| **Offered price** | Prices move after it is signed; Ann pays herself whenever the true price is higher. Mean loss to Bob for an offer exactly at the true price [M]: 0.3 % (older) or 0.6 % (young) for one hour, 1.5 % or 3.3 % for a day | Offers of an hour with 1 to 2 % on top. That surcharge is what Ann pays for getting out early. Bob may also offer nonsense; then she waits or leaves early |
| **One source** | Bribed, robbed, forced or offline: takes the pot of every contract that uses it, all at once | Refused: the contract wants 3 or 5 |
| **3 or 5 sources, median** | See below | **Used, when the two do not agree** |
| **Average instead of median** | A single liar moves it as far as he likes | Refused |
| **One proposes, the other may object within some days** | An offline Bob (lost phone, hospital) loses his pot to a false claim; an objection needs a judge anyway | Refused: silence must not cost a person's money |
| **Coin holders vote, with bonds** | Worth it as soon as the pots exceed the price of the votes; the bonds are in the very coin that is falling | Refused |
| **Validators say the price** | Consensus would judge markets; forbidden by UPGRADES.md | Refused, stays refused |
| **Price of a pool on the chain** | Needs a true currency coin in the pool, which needs an issuer; a small pool can be moved for one block | Refused |
| **Sources sign once for the whole world** (hash reveals, as in discreet log contracts [K]): the source never learns who uses it | Two different words from one source would be public proof of a lie. The language can check it with `sha3` | Better privacy and nobody to bribe by name. More work; the next step if the verdict changes |

**Attacks on the median.**
- *Liars.* Of `k` sources that spoke, fewer than `k / 2` liars cannot move the median outside the honest words [D, tested]. All 5 spoke: 2 liars do nothing. **Only 3 of 5 spoke: 2 liars decide.** So an attacker bribes two and silences two. That is why one day is left for all to speak.
- *A majority of liars* takes at most this one pot. No other contract and no coin outside is touched.
- *Silence.* A majority of silent sources brings back the start price. After a fall this helps Bob, after a rise it helps Ann, so there is always somebody to pay for silence. A silent source loses only its tip. No default without a price avoids this [D]; the 14 days leave time to agree.
- *Copying.* Five sources that read the same website are one source. The contract cannot see this; the pair has to.
- *A thin market.* The sources can all be honest and the price still made: whoever moves a small market for the minute of the end wins the pot. **For a coin as small as BHRAM this is the cheapest attack of all**, and no rule in the contract helps. The sources would have to report an average over hours, and there would have to be a market.
- *Known sources.* They see the contracts they speak for and can be sued, robbed or licensed.

## 5. When somebody vanishes

| Who | What happens |
|---|---|
| Bob, before the end | No more offers: Ann cannot pay from the swap. She can `leave_early`, or wait |
| Bob, at the end | Nothing is needed from him: sources speak, anyone fixes and finishes, his part goes to his address |
| Ann | The same. Bob waits for the end; he cannot end early |
| Both | The coins wait. Anyone may finish; both are paid |
| One or two of five sources | The others count after one day |
| A majority of sources | 14 days, then the start price |
| A side's key is lost | The payout goes to the lost address, like any payment |
| Nobody renews | Ann holds BHRAM again and its full swing. **Most likely in a crash, exactly when she needs a new Bob** |

No path needs both people, and no path leaves the money locked for ever, except if a payout itself is refused by the network.

## 6. Fees, and which way they go

- **The fee between the two** is locked at the start, earned evenly over time, and the unearned part goes back. Either side may be the payer.
- FRONTIER B says Bob is paid. **Theory says the opposite [D]:** Ann carries the risk below the safe price while Bob can never lose more than his margin. With a mean price that stays the same, Bob should pay *Ann* the "mean loss" of section 3: for the young coin at margin 1, 0.20 % a week or 3.39 % a month. Only when more people want safety than swing does Ann pay. The app must show who pays, as a yearly percentage.
- **Tips** to sources: set by the pair, locked by Bob, unused ones go back to him.
- **Network:** at least 0.001 BHRAM for each transaction, and a storage deposit of roughly 0.08 BHRAM that comes back (counted by hand; `bhram-script cost` gives the true number once compiled). An hourly offer is an hourly transaction, about 9 BHRAM a year at the least.

## 7. Who would be Bob, and why?

| Who | Why | Honest doubt |
|---|---|---|
| Somebody who wants more BHRAM than he has | Exposure of `1 + 1/margin`: twofold at margin 1, 1.33-fold at margin 3, and he is not thrown out by a short dip | At margin 3, where Ann is safe, he gets almost nothing extra for locking his coins |
| A believer who holds anyway (validator, early user) | A fee on coins he would keep | He pays with his coins in a crash, together with everybody he knows |
| A trading firm | Fee, with the risk sold elsewhere | There is no elsewhere: BHRAM has no other market |
| The project or its founder | To get it started | **No.** One big Bob is an issuer in disguise, and the first crash ends him |

In the model Bob's *median* result is negative with every margin, because swings eat growth: -3 % a week and -64 % in 90 days for the young coin at margin 1. The mean is made by a few big wins. That must be told as openly as Ann's risk.

And the sizes must match: for Ann's side to be safe at 75 %, every coin held steady needs three coins of volunteers. If a tenth of all BHRAM wanted to be steady, three tenths would have to want the opposite.

**It exists already.** AnyHedge on Bitcoin Cash is this contract: a hedger and a speculator lock BCH, a signed price decides, the premium goes to whichever side is scarce [S: [explanation](https://bitcoincashpodcast.vercel.app/faqs/Tech/what-is-anyhedge)]. FRONTIER did not have it; the idea is not new. It relies on one price source, run by its makers [S, same page]. DefiLlama showed 4.86 million dollars locked, 253 million traded in total and about 15,000 in one day [S: [locked](https://preview.dl.llama.fi/protocol/anyhedge), [volume](https://preview.dl.llama.fi/perps/anyhedge); stored copies without a date]. So some people do want it, on a coin with deep markets, and they are few.

## 8. For the lawyer

This is not legal advice; it is what a lawyer must be asked **before anybody outside the team can use it**. The contract is very probably a **derivative**: its payout follows the price of something else. In plain terms Bob holds a leveraged bet and Ann the other side.

- **USA.** The CFTC held bZeroX's founders liable for a protocol, without an operator in the usual sense, that gave ordinary people leveraged positions outside a registered market, and it also went after the DAO that followed [S: [CFTC 8590-22](https://cftc.gov/PressRoom/PressReleases/8590-22)]. Swaps with people who are not "eligible contract participants" belong on a registered exchange [K].
- **United Kingdom.** The ban on crypto derivatives for ordinary customers stays in place [S: [FCA, updated Feb 2026](https://www.fca.org.uk/news/press-releases/fca-opens-retail-access-crypto-etns)].
- **European Union.** ESMA said in February 2026 that leveraged crypto contracts under other names probably fall under the national rules for contracts for difference: leverage limits, risk warning, close-out, no loss beyond the stake [S: [summary](https://www.regulationtomorrow.com/2026/02/esma-reminds-firms-of-their-obligations-under-cfd-product-intervention-measures-amid-rising-offerings-of-perpetual-futures/)]. The limit for crypto is 2:1 [K]; margin below 1 would break it, and the contract refuses that.
- **Canada, British Columbia,** where the project is run: derivatives are supervised by the [BCSC](https://www.bcsc.bc.ca/industry/derivatives). The exact definition and exemptions were not found in this search. **This is the first question, not the last.**
- **India** and other countries of likely users: not looked at.

Questions: Is writing and publishing the contract already an offer? Is the app a dealer or a trading venue if it finds a partner, suggests a fee or relays offers? What are the price sources (benchmark administrators)? Does paying a shop from the swap make it a payment service? Must users be identified? Is each end a taxable event for both? Does "stable" in any text count as a promise?

Rules whatever the answer: never the words "stablecoin", "guaranteed", "risk-free" or "peg"; the safe fall is always visible; no matching service, no order book and no default partner; nothing in the build for a country where it is forbidden.

## 9. The verdict

**Not open now.** In order of weight:

1. **There is no price.** Nothing here has a market. A swap on a coin without one is settled by opinion, and with a thin market it pays whoever pushes it (section 4).
2. **It fails when it is needed.** The margin is the same coin, so it shrinks in the same crash. Only short terms and three coins of margin make it dependable, and then Bob has little reason to come.
3. **The law.** In several large markets ordinary people may not be offered this at all, and founders have been held liable.
4. **It does not solve W8 alone.** Ann's value is public (contracts are public today), cannot be paid offline, and to pay a shop she needs a partner whose wallet is awake.
5. **It invites the wrong use.** With a small margin it would be a gambling machine at 5-fold and more, so the contract stops at twofold. Twofold on a falling coin still ruins people.

In favour, honestly: it is the only shape found that gives steadiness without an issuer, a promise or an admin; losses stay inside one contract; and it costs the core nothing, being an ordinary contract that anybody can write. That last point also means that not shipping it does not prevent it.

**What helps people now, without a derivative:** prices written in the currency, and BHRAM counted at the moment of the tap, bought or sold for as short a time as possible. That carries the swing for minutes, not weeks, and gives most shops what they ask for. It needs a price too, but a wrong one costs one purchase, and both people see it.

**It is opened when all of these are true:**
1. BHRAM has traded for a year in at least three separate markets, and moving the hourly average by 5 % costs more than the largest pot allowed.
2. A lawyer has answered section 8 in writing for each country in the build.
3. On the test network, strangers (not the team) took the swing side at margin 1 or more for 100 swaps, and more than half renewed after a fall.
4. Five price sources that do not copy each other have reported for 90 days, and all five spoke on time on at least 95 % of days.
5. Real prices, not the model, give "not whole" below 1 % a year at the smallest margin allowed.
6. Somebody outside has reviewed the contract.

Margin of at least 1 and at most 30 days are in the contract. Still to build before it opens: `leave_early` started by the wallet itself when the price comes near the safe price (the app knows no price today, so a person has to press it), and sources that sign once for everybody.

## 10. What was tested, what was not

- **Run:** `swap_model.py`: 100,000 random cases of the claim and the median as rewritten in Python agree with a second calculation; the tables above. z3 confirmed for all whole numbers, on the formula written out by hand and not on the contract itself, that the claim is whole to one unit, never more than owed, and never more than the pot.
- **Written, not run:** the contract's own 8 tests; the proof of its promises (`its_promises_are_proven`); 400 random lives with liars, silence, payments and early ends, checked against a second calculation. `cargo check` was tried twice for 5 minutes on the crowded computer and did not reach these files, so even the types are unchecked. The contract was only read against the compiler's source by eye.
- **Known gap in the proof:** the median has too many paths for the solver, so `fix` rests on the random tests.
- **Not done:** no real price history was used, nothing ran on a network, nobody outside has read it. The cost of each action is not measured.

To finish: `cargo test -p bhram-lang --test swap`, then `bhram-script cost crates/bhram-lang/tests/apart/swap.bhs`.
