# BHRAM Script, language version 1

This is the one written meaning of the language and of its bytecode, Core. Where a program behaves differently from this text, one of them has a bug and it has to be fixed. BHRAM 2 is a test network: nothing here has value and nobody outside has reviewed it.

What it can remove: copied or lost coins, code that runs again while it is still running, silent overflow, hidden rounding, unlimited loops, one payment counted for two promises, borrowed authority, changed code without notice. What it cannot remove: stolen keys, a bad deal somebody agrees to, a false price, bad economics, a wrong promise, other people's calls coming first, faults in this implementation.

## 1. A file

```
file      = "language" "1" ";" { use | function | contract | test }
use       = "use" "std" "." NAME ";"
contract  = "contract" NAME [ "<" NAME { "," NAME } ">" ] "{" { part } "}"
part      = "asset" NAME "{" "decimals" NUMBER "," "cap" NUMBER "}"
          | "const" NAME ":" type "=" expr ";"
          | "enum" NAME "{" NAME { "," NAME } "}"
          | "struct" NAME "{" fields "}"
          | "terms" "{" fields "}" | "state" "{" fields "}" | "holds" "{" fields "}"
          | "map" NAME ":" type "=>" type ";"
          | "invariant" expr ";"
          | "upgrade" "by" NAME "after" expr ";"
          | function | create | action
fields    = [ NAME ":" type { "," NAME ":" type } [ "," ] ]
function  = "fn" NAME "(" fields ")" [ "->" type | "->" "(" type { "," type } ")" ]
            [ "uses" NAME { "," NAME } ] block
create    = "create" "(" fields ")" { "needs" expr | "ensures" expr } block
action    = "action" NAME "(" fields ")" { "needs" expr | "ensures" expr } block
type      = NAME [ "<" ( type | NUMBER ) { "," ( type | NUMBER ) } ">" ]
block     = "{" { statement } "}"
statement = ( "let" | "var" ) ( NAME | "(" NAME { "," NAME } ")" ) [ ":" type ] "=" expr ";"
          | expr ( "=" | "+=" | "-=" ) expr ";"
          | expr ";"
          | "check" expr [ "," TEXT ] ";" | "stop" TEXT ";"
          | "if" expr block [ "else" ( block | if ) ]
          | "for" NAME "in" expr [ ".." expr [ "max" expr ] ] block
          | "return" [ expr | "(" expr { "," expr } ")" ] ";"
          | "keep" ";" | "close" ";"
expr      = and { "or" and }
and       = not { "and" not }
not       = "not" not | sum [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" ) sum ]
sum       = product { ( "+" | "-" ) product }
product   = postfix { "*" postfix }
postfix   = atom { "." NAME | "[" expr "]" }
atom      = NUMBER [ unit | NAME ] | TEXT | HEX | ADDRESS | HASH | "true" | "false"
          | NAME [ "<" NAME ">" ] [ "(" [ expr { "," expr } ] ")" ]
          | NAME "(" NAME ":" expr { "," NAME ":" expr } ")"
          | "[" [ expr { "," expr } ] "]" | "(" expr ")"
unit      = "ms" | "second(s)" | "minute(s)" | "hour(s)" | "day(s)"
test      = "test" TEXT "{" { step } "}"
step      = "let" NAME "=" expr ";" | "wait" expr ";" | "expect" ( expr | "close" ) ";"
          | [ "fails" ] ( "create" | "call" NAME ) "(" [ expr { "," expr } ] ")"
            [ "by" expr { "," expr } ] [ ":" TEXT ] ";"
```

Tokens: NAME is an ASCII letter or `_`, then letters, digits, `_`, at most 40. NUMBER is digits with `_`, and at most one point. TEXT is `"..."` on one line, no escapes. HEX is `x"00ff"`. ADDRESS is `@bhr1...`. HASH is `#` and 64 lowercase hex digits. `//` starts a comment. Everything outside comments is ASCII, and characters that reverse the reading order are refused in comments too, so no look-alike can hide in a contract.

A name is declared once and never reused in the same place; there is no shadowing. Constants, structs, enums, functions and struct fields may only refer to what is written above them. Limits: source 128 KiB, nesting 48, and the limits of Core in section 6.

`+=` and `-=` are short for `a = a + b`; places inside `a` are computed twice.

## 2. Types

| Type | Values |
|---|---|
| `Bool` | `true`, `false` |
| `Int` | whole numbers 0 to 2^64 - 1 |
| `Wide` | whole numbers 0 to 2^128 - 1 |
| `Time` | unix milliseconds, 0 to 2^64 - 1 |
| `Key` | the commitment to an owner's public keys, as in an address. Never 32 zero bytes: nobody can be paid there, and a stored one could make every payout of a contract fail |
| `Hash` | 32 bytes |
| `Bytes<n>` | up to n bytes, n from 1 to 1024 |
| `Amount<A>` | a number of the smallest units of asset A, 0 to 2^64 - 1. Not money, only a number |
| an `enum` | one of its variants, `Phase.Open` |
| a `struct` | one value per field |
| `List<T, n>` | up to n values of T, n from 1 to 1023 |
| `Coin<A>` | money: some amount of A |
| `MintRight<A>` | the right to make A |
| `Owed<A>` | a debt that must be settled within the same call |

The last three are **linear**: a value of them is used exactly once on every path. It cannot be copied, compared, overwritten, forgotten, or put inside another value. All others are data and are copied when used.

Two types are equal only if they are written the same. Nothing converts by itself. `Amount<A>` and `Amount<B>` never mix.

Assets of a contract: `BHRAM`; the assets it declares (`asset`), of which each instance makes its own, new one; and those named in `contract Name<A, B>`, chosen when an instance is created. All assets of an instance are different ones; the network refuses to bind the same asset twice.

## 3. A contract

`terms` are fixed at creation. `state` changes. `holds` are the coins and mint rights it keeps. `map` is a table of any size whose entries are stored and paid for one by one; a key is a simple value (Bool, Int, Wide, Time, Key, Hash or an enum) and an entry at most 1 KiB.

**create** starts an instance. A parameter named like a field, of the same type, fills that field. Every field must have a value at `keep;`. The one `MintRight` of each declared asset is already in its place; a contract must hold each exactly once.

**An action** runs in this order, and stops the whole transaction without a trace at the first thing that fails:

1. each `needs`, in the order written;
2. every `old(e)` in the promises, left to right;
3. the body;
4. at `keep;`: every `ensures`, then every `invariant`. At `close;`: every `ensures`, where a held coin counts as 0. The invariants of a closed contract are not checked.

Every path ends with `keep;` (the instance lives on; every held coin must be in its place) or `close;` (it ends; everything must be paid out, burned or retired, entries left in a map can be cleared by anybody afterwards, see section 8).

An invariant speaks only about what the contract keeps: time, signatures and payments are refused in it, because they are true in one call and not in the next.

`ensures` and `invariant` are checked by the network on every call. A broken promise refuses the call; it never happens and is then reported.

There is no caller. An action knows only its parameters, the keys that signed (`signed(k)`), the block time, its own state and the supply of its own assets. A key's signature counts only in the calls the signer lent it to. An action cannot call another contract, and paying a person runs no code. Paying into a contract (section 4) runs that contract's `deposit`, after the paying action has ended and its record is written; a `deposit` that would pay on is refused. So nothing can call back. Several calls can be put into one transaction; they run one after the other.

**Functions** see their parameters only. A function says in `uses` what else it touches, exactly: `time` (now, after, before), `signers` (signed), `supply`, `maps` (any map operation), `pay` (pay, settle, burn, paid). A function calls only functions above it, so recursion is impossible. A function never called is checked but left out of the package.

## 4. Statements

Expressions are evaluated left to right, each operand once. `and` and `or` do not evaluate the right side when the left decides; the right side may not use up a coin.

| Statement | Meaning |
|---|---|
| `let x = e;` | a name that does not change |
| `var x = e;` | a variable |
| `let (a, b) = f(...);` | several results of one call |
| `x = e;` | changes a `var`, a state field, or an empty coin place. `x.f`, `x[i]`, `m[k]` and combinations change a part: places first, then `e`, then the change |
| `check e, "words";` | stops with the words if `e` is false |
| `if`, `else` | a coin used on one side must be used on the other, unless that side ends the function or action |
| `for x in list` | once per element of the list as it was |
| `for i in a..b max n` | i = a, a+1, ... b-1; not at all when a >= b; stops the call if b - a > n. `max` may be left out when both ends are literals. n is at most 1024 |
| `pay(c, k);` | the coin becomes a note of the owner k. An empty coin makes no payment |
| `pay(c, k, h);` | the same, but the coin goes into the contract number h (a Hash) if it can, and to k if not. See below |
| `put(c, d);` | d is added to c |
| `burn(c);` | the money is gone and the supply is smaller |
| `discard(c);` | ends an empty coin; stops if it is not empty |
| `retire(r);` | the asset can never be minted again. Every mint right has to be in its place at `keep;`, so this is only possible in a call that ends with `close;` |
| `settle(o, c);` | pays the debt o; c must be exactly the amount |
| `push(l, x);` `remove(l, i);` | list; stops when full or absent |
| `remove(m, k);` | map; stops when absent |

**Paying into a contract.** `pay(c, k, h)` hands the coin to the action `deposit` of the contract h, in the same step and whoever made the call. That action has to have one parameter, a coin of this asset; it must need no signature and may only keep the coin: no payments, no map entries, no minting. It may cost at most 100,000 with loading, and the paying program is charged for that much. If there is no such contract, if it has ended, or if its `deposit` refuses, the coin becomes a note of k. So a receiver can never hold up the payer, and the coin always has an owner. `paid(k)` does not count such a coin: whoever may choose h could name a contract of his own. It counts in `paid_into(h, k)`, and a promise with that word says plainly that a contract's number decides. Take h from the terms, the state or an argument that the right person signs, never from anybody. The contract's own number is no door; the coin goes to k then.

## 5. Functions of the language

| | |
|---|---|
| `value(c)` | amount in a coin variable, which stays |
| `take(c, n)` | a new coin of n out of c, which keeps the rest; stops if c has less |
| `zero<A>()` | an empty coin |
| `mint(r, n)` | new coins; stops above the cap |
| `owe(k, n, tag)` | a debt to k. Its tag is a simple value together with its type: 1, a time of 1 and the second variant of any enum are different tags. Two debts with the same tag cannot be settled in one call |
| `paid<A>(k)`, `paid<A>(k, tag)` | what this call paid k so far: with `pay`, or by settling debts of this tag. `<A>` may be left out if the contract has one asset |
| `paid_into<A>(h, k)` | what this call handed over with `pay(c, k, h)`: into the contract h, or to k if it took nothing |
| `supply(A)` | of an own asset, now |
| `signed(k)`, `now()`, `after(t)`, `before(t)` | `after(t)` is `now() >= t`, `before(t)` is `now() < t` |
| `self_id()` | this instance's id |
| `a + b`, `a - b` | Int, Wide, Amount of one asset; Time and Int give Time; Time - Time gives Int |
| `a * b` | Int, Wide; Amount * Int |
| `div_down(a, b)`, `div_up(a, b)`, `rem(a, b)` | Int, Wide; Amount by Int |
| `mul_div_down(a, b, c)`, `mul_div_up(a, b, c)` | a * b / c with the full product. The result has the type of a; b and c have one type. Int or Amount |
| `shl(a, n)`, `shr(a, n)` | a * 2^n, stops if a set bit would be lost; a / 2^n rounded down. n must be below 64 or 128 |
| `sqrt(a)` | rounded down, gives Int |
| `wide(a)`, `narrow(a)` | Int to Wide; Wide to Int, stops if it does not fit |
| `units(x)`, `amount<A>(n)` | Amount to Int and back |
| `len(x)`, `x[i]`, `x.f`, `has(m, k)`, `m[k]` | `x[i]` of bytes is an Int. A missing element or entry stops the call |
| `sha3(b)` | SHA3-256 of the bytes |
| `old(e)` | in `ensures`: e at the start of the action |

Every result that does not fit its type, every value below zero and every division by zero stops the call. There is no `/`, no `%`, no negative number, no float, no random number.

Literals: `1_000` is Int (Wide where Wide is expected). `1.50 BHRAM` is an amount, with the decimals of the asset; not possible for an asset chosen at creation. `7 days` is Int milliseconds.

The library `std.math`, `std.time`, `std.keys` is source text copied into the package that uses it.

## 6. Core

A package is one contract in canonical bytes: format version (u16, now 1), name, enums, structs, assets, terms, state, maps, holds, upgrade path, messages, claims, functions, create, actions. Integers are little-endian of fixed width, lengths u32, texts printable ASCII. A value has exactly one encoding, and only that one is accepted. The compiler refuses a promise too long to be shown whole, and writes the value of a constant in the place of its name. It also refuses an action that could make more payments or change more entries than one call may. The package's identity is `SHA3-256` over the bytes with the tag `program-package`.

Code works on numbered registers with fixed types: for an action the terms, state, held values, parameters, then local ones. Instructions are listed with their operands and exact meaning in `crates/bhram-vm/src/code.rs`; the wording there belongs to this document. `If` and `Loop` contain blocks. There are no jumps.

**The verifier** works from the bytes alone. It checks: every type, index and literal; that a register is written before it is read, on every path; that each linear register is filled only when empty and emptied exactly once, that both sides of an `If` and every round of a `Loop` leave them alike, and that none is full when a function or action ends, except held places at `Keep`; that terms do not change; that calls go to earlier functions; that `Mint` has the right of that asset; that nothing follows the end of a path and every path ends; and that the stated effects and cost are exactly its own count.

**Promises are text, and the network does not compare them with the code.** Whoever shows them to a person has to read them back first: `bhram_lang::promises` compiles each text again and finds it in the code before every end of its action, with the values of the start taken before anything changes. If one is not there, none is shown. `bhram_lang::conditions` finds the `needs` in the same way; there may be more than it finds. A function in a promise is marked, because its name proves nothing.

The names `BHRAM` (in any letters) for an asset and `create` for an action, structs without fields, and bytes longer than 1024 are refused.

**The interpreter** repeats the checks on coins with the actual values, and at the end adds up, for each asset: before + brought in + minted = held + paid + burned. The network adds up a third time over all instances and notes.

| Limit | |
|---|---|
| package | 48 KiB, 8192 instructions, 64 functions, 32 actions, 256 messages |
| fields, variants | 32; parameters 16; results 8; assets 8; maps 8 |
| registers | 1024 per function; blocks nest 12, calls 12 |
| value | 1024 cells of 32 bytes, nesting 8 |
| memory | 32,768 cells for all registers of a call chain, counted at their largest |
| terms, state | 12 KiB each at their largest |
| per call | cost 2,000,000; 64 payments; 64 changed map entries |

## 7. Cost

One unit is meant to be about 10 ns. An action's cost is fixed when it is compiled: the worst path, with every value at its largest and every loop at its maximum. It is what the call pays, so the price is known before signing. While running, the interpreter counts with the real sizes; that count is never larger. `c(x)` is the size of x in cells: 1 for simple values, 1 + the parts for structs and lists, 1 + n/32 for bytes.

| Instruction | Cost |
|---|---|
| start of an action | 500 |
| `+` `-` `*` `not` `<` `<=`, conversions, `len`, `x[i]` of bytes, moving a coin, `now`, `self_id`, `supply` | 4 |
| `div_down` `div_up` `rem` `shl` `shr` | 6 |
| `mul_div_down` `mul_div_up` | 12 |
| `sqrt`, `signed` | 40 |
| `==` | 4 + 4 c(the smaller) |
| copying x; reading x out of a list or struct | 4 + 4 c(x) |
| writing x into a list or struct | 4 + 4 c(x); `push` 6 + 4 c(x) |
| `remove` from a list l | 4 + 4 c(l) |
| making a struct | 8 + 4 (sum of its parts and itself) |
| a literal | 6 + its bytes |
| `sha3(b)` | 200 + 40 c(b) |
| `value` `take` `put` `zero` `discard` | 6 |
| `mint` `burn` `retire` | 10 |
| `paid`, `paid_into` | 150 |
| `pay` | 3,000 |
| `pay` into a contract | 103,000 |
| `owe`, `settle` | 30 and 3,200 |
| `has(m, k)` | 1,000 |
| `m[k]` | 1,000 + 8 c(value) |
| `m[k] = v` | 4,000 + 8 c(v) |
| `remove(m, k)` | 4,000 |
| `check` | 2 |
| return | 4 + 4 (sum of the results) |

`If` costs 2 and its dearer side; `Loop` 2 and, per round of its maximum, 3 and its body; a call 20, one per register of the function, 4 per cell passed, and the function. The table in the code is `crates/bhram-vm/src/cost.rs`.

Measured by `tests/cost.rs` in a release build on a busy 2-CPU machine: the dearest instruction took 6.5 ns per unit, so an action of the largest cost about 13 ms. Slower computers were not measured.

## 8. On the network

Kinds: 56 publish, 57 run, 58 upgrade. 59 to 62 are reserved, 63 is reserved for private execution.

**Publish.** The body is the package. It is verified and stored for ever under its hash. The fee is at least 0.001 BHRAM + 100 micro-BHRAM for each byte + 400 bytes + 1 micro-BHRAM per 100 units of checking (100 units per byte).

**Run.** The body, in this order: version (1), `owner`, `deposit`, asset notes to spend, steps (1 to 8), guarantees (up to 8), `before`.

- The transaction spends at least one BHRAM note, which is why it cannot happen twice. `owner` signs.
- `deposit` and the asset notes, whose owners all sign, go into the **purse** of the transaction. What programs pay to `owner` goes into the purse too, so one step can use what the step before earned. What is left at the end becomes notes of `owner`.
- A step is one of (*clear* is below under Storage): *create* (package, an asset for each open place, lent signatures, arguments), *call* (contract, package, action, optionally the expected change number, lent signatures, arguments), *send* (asset, amount, receiver). Arguments are the encoded values of the parameters; a coin is the amount to take from the purse.
- `signed(k)` is true in a step only if k signed the transaction and is in the step's list.
- `before` must be later than the block's time and at most 7 days after it.

**Guarantees.** For an account and each asset: *gives at most*, *receives at least*. Every signer signs all of them. After the last step the network counts, over the whole transaction, what each account's spent notes brought and what new notes it got; the fee and storage deposits count as given, an output behind a lock does not count as received. Any account that ends with less of an asset than before must have a guarantee that allows it, otherwise the transaction is refused. Without a guarantee nothing may leave.

A signer whose address was recovered counts as its new key everywhere here. A locked note whose owner does not sign cannot pay for a run. No program transaction carries a proof beside its signatures.

**Before signing.** `bhram_programs::preview` tries a run on a copy of the ledger and says what each account would end with; `Preview::guarantees` turns exactly that into the limits to sign. It is a forecast: another call may come first, and then the guarantees refuse the run. `bhram-script args` and `bhram_lang::read_arguments` turn typed values into argument bytes.

**Fees.** At least 0.001 BHRAM + 1 micro-BHRAM per 100 units of cost + 0.02 BHRAM for each asset a new contract makes. Cost is the sum of the actions' costs, 20,000 per step and per transaction, 4 per byte of package, terms, state and arguments, 12 per cell of terms, state and arguments (all at their largest, except the arguments' bytes), 3,000 per asset note and per send. A run that makes more than four notes beyond those it spends, for whomever, pays 0.00105 BHRAM for each further one; a preview says so before anybody signs. Fees are divided like all others: 50 % burned, 10 % insurance, 40 % validators. `bhram-script cost` shows them.

**Limits.** 100,000 units of cost are one unit of the ledger's checking work, about a millisecond. A transaction may use 60, all programs in a block 150 of the 300 there are for all modules. A run or publication that is refused after its work goes into the block all the same and pays its fee: nothing else happens, its outputs never exist, and its notes come back to their owners, under numbers of their own, less the fee, which comes out of the first notes without a lock. So such a transaction needs notes without a lock worth its fee, and its ordinary outputs can only be change for those whose notes it spends. What is seen without work (too late, not signed, a note that is gone, published already) is refused for nothing, and an honest node does not pass on what already fails. Other refused module transactions pay nothing; a proposer therefore stops trying module transactions after 300 units of refused work.

**Storage.** A contract and each map entry lay down 100 micro-BHRAM for each byte they can ever need, plus 200 bytes a record (400 for a contract). It goes back to whoever paid it when the contract closes or the entry is removed. A contract that closes with entries left pays out and ends at once; its record stays, marked as ended, and nobody can call it. Anybody can then remove the entries with a *clear* step (contract, up to 64 places in the table); each entry's money goes to who paid it, and with the last one the record and its money go too.

**Records** (values of the module's table; all start with a tag byte): package, its costs, contract, map entry, asset, asset note, work of the current block. A contract holds: format version (1), mode (0 public, 2 ended; 1 is kept for private ones), package hash, asset ids, state commitment, terms, state, held amounts, change number, number of map entries, deposit, who paid it, announced code. The state commitment is `SHA3-256` with the tag `program-state` over the format byte 1, the terms and the state. Ids: contract = hash of transaction id and step; asset = hash of contract id and place; BHRAM = 32 zero bytes. Every record can be proven from a block header with the ledger's module proof.

**Counting again.** While a run is applied, the module keeps its own books of what was placed into and taken out of contracts, deposits and notes, and compares them with the change of each supply and of its own BHRAM. At every epoch it counts all records from the start: BHRAM against its bucket, and each asset's notes and holdings against its supply. A difference stops the block, not only the transaction.

**What `prove` does.** `bhram-script prove` asks the solver z3, for every way through an action and every promise, for a state that keeps the invariants and a call for which the code ends and the promise is false. "Proven" means there is none, if the translation in `crates/bhram-lang/src/prove.rs` and z3 are right. It covers all values, but loops and lists only up to the stated number of rounds. It does not show that a call succeeds, that the promise says what people need, or anything about the bytecode, the ledger or the price of a share. "Can break" means some calls would be refused for that promise. The network relies on none of this.

## 9. Versions and upgrades

A package states its Core version. A network that supports a version keeps its exact meaning for ever, because instances have no end date; a new meaning gets a new number. The language version in the first line is the compiler's matter: the network sees only Core. Changing costs or limits of version 1 is a change of the network and raises the module version in the genesis file.

An instance runs one package for ever, unless the contract says `upgrade by term after delay;`, with a delay of 7 to 365 days. Then the owner of that key can announce another package. It must have the same assets, types, terms, state, maps, held fields and upgrade path, so only actions and functions can differ. The announcement is public. During the delay everything works under the old code and nobody can stop it. Afterwards anybody can activate it, within 30 days; later it has lapsed. The announcer can withdraw it before. A call names the package it was signed for and is refused under any other.

## 10. Not there yet

Private execution: an action proven by a STARK instead of run by everyone. Its place is prepared: the state commitment names its format, instances have a mode byte of which only 0 (public) is accepted, and kind 63 is kept. No circuit exists, and every action, state and argument is public today.

Calls between contracts, reading another contract, generic functions, and random numbers do not exist.
