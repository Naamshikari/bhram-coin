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
| `Key` | the commitment to an owner's public keys, as in an address |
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

Every path ends with `keep;` (the instance lives on; every held coin must be in its place) or `close;` (it ends; everything must be paid out, burned or retired, and every map must be empty, which the network checks).

`ensures` and `invariant` are checked by the network on every call. A broken promise refuses the call; it never happens and is then reported.

There is no caller. An action knows only its parameters, the keys that signed (`signed(k)`), the block time, its own state and the supply of its own assets. A key's signature counts only in the calls the signer lent it to. An action cannot call another contract, and paying somebody runs no code, so nothing can call back. Several calls can be put into one transaction; they run one after the other.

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
| `put(c, d);` | d is added to c |
| `burn(c);` | the money is gone and the supply is smaller |
| `discard(c);` | ends an empty coin; stops if it is not empty |
| `retire(r);` | the asset can never be minted again |
| `settle(o, c);` | pays the debt o; c must be exactly the amount |
| `push(l, x);` `remove(l, i);` | list; stops when full or absent |
| `remove(m, k);` | map; stops when absent |

## 5. Functions of the language

| | |
|---|---|
| `value(c)` | amount in a coin variable, which stays |
| `take(c, n)` | a new coin of n out of c, which keeps the rest; stops if c has less |
| `zero<A>()` | an empty coin |
| `mint(r, n)` | new coins; stops above the cap |
| `owe(k, n, tag)` | a debt to k. Its tag is a simple value. Two debts with the same tag cannot be settled in one call |
| `paid<A>(k)`, `paid<A>(k, tag)` | what this call paid k so far: with `pay`, or by settling debts of this tag. `<A>` may be left out if the contract has one asset |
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

A package is one contract in canonical bytes: format version (u16, now 1), name, enums, structs, assets, terms, state, maps, holds, upgrade path, messages, claims, functions, create, actions. Integers are little-endian of fixed width, lengths u32, texts printable ASCII. A value has exactly one encoding, and only that one is accepted. The package's identity is `SHA3-256` over the bytes with the tag `program-package`.

Code works on numbered registers with fixed types: for an action the terms, state, held values, parameters, then local ones. Instructions are listed with their operands and exact meaning in `crates/bhram-vm/src/code.rs`; the wording there belongs to this document. `If` and `Loop` contain blocks. There are no jumps.

**The verifier** works from the bytes alone. It checks: every type, index and literal; that a register is written before it is read, on every path; that each linear register is filled only when empty and emptied exactly once, that both sides of an `If` and every round of a `Loop` leave them alike, and that none is full when a function or action ends, except held places at `Keep`; that terms do not change; that calls go to earlier functions; that `Mint` has the right of that asset; that nothing follows the end of a path and every path ends; and that the stated effects and cost are exactly its own count.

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

COSTTABLE

`If` costs 2 and its dearer side; `Loop` 2 and, per round of its maximum, 3 and its body; a call 20, one per register of the function, 4 per cell passed, and the function.

## 8. On the network

Kinds: 56 publish, 57 run, 58 upgrade. 59 to 62 are reserved, 63 is reserved for private execution.

NETWORKRULES

## 9. Versions and upgrades

A package states its Core version. A network that supports a version keeps its exact meaning for ever, because instances have no end date; a new meaning gets a new number. The language version in the first line is the compiler's matter: the network sees only Core. Changing costs or limits of version 1 is a change of the network and raises the module version in the genesis file.

An instance runs one package for ever, unless the contract says `upgrade by term after delay;`, with a delay of 7 to 365 days. Then the owner of that key can announce another package. It must have the same assets, types, terms, state, maps, held fields and upgrade path, so only actions and functions can differ. The announcement is public. During the delay everything works under the old code and nobody can stop it. Afterwards anybody can activate it, within 30 days; later it has lapsed. The announcer can withdraw it before. A call names the package it was signed for and is refused under any other.

## 10. Not there yet

Private execution: an action proven by a STARK instead of run by everyone. Its place is prepared: the state commitment names its format, instances have a mode byte of which only 0 (public) is accepted, and kind 63 is kept. No circuit exists, and every action, state and argument is public today.

Calls between contracts, reading another contract, generic functions, and random numbers do not exist.
