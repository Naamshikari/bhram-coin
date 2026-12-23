# Attack on the app: desktop, wallet, command line, installers, bhram-route

22 Dec 2026. Read: `apps/desktop` (src-tauri, ui), `bhram-wallet`, `bhram-wallet-wasm`, `bhram-cli`,
`packaging`, `.github/workflows` at `desktop` b8c50b1, and `crates/bhram-privnet` at `privnet` d3cf840.
Where a path left these folders it was followed (`bhram-rpc/server.rs`, node `keys.rs`, `events.rs`, `savings.bhs`,
the pinned `tauri-plugin-updater` 2.14.1).

**What this is.** Found by reading each path to its end. Nothing was run, and the tests below are written, not
compiled. Things I could not see are marked "not verified". No finding needs broken cryptography, and none lets a
stranger on the internet empty a locked wallet by himself.

Severity: **High** = money or identity is lost if one ordinary mistake or condition is added. **Medium** = a real
step of a theft, or loss with rarer conditions. **Low** = worth closing.

| # | Severity | Finding |
|---|---|---|
| 1 | High | "Sign with this key" says "after 24 hours" for a call that empties the vault at once |
| 2 | High | The confirm screen names no receiver, except for plain payments |
| 3 | High | A web page can put a mark on the wallet's Tor circuit and tie it to the visitor's internet address |
| 4 | High | A fake network cannot be told from the real one |
| 5 | High | The key that signs updates is readable by every dependency during the build |
| 6 | High (owner) | Any branch can run code on the owner's PC |
| 7 | Medium | With Tor or Nym chosen, "Check now" goes out directly |
| 8 | Medium | A remote node can write its own text into the window |
| 9 | Medium | A remote node can invent final rewards, stakes and an emergency |
| 10 | Medium | Another program can take the node's port and become "your own node" |
| 11 | Medium | A slow node keeps the wallet open after "Lock", and blocks "Say no" |
| 12 | Medium | An island request hides who is paid |
| 13 | Medium | Joint signing hides which contract it is |
| 14 | Medium | Uninstalling with the box ticked can destroy a whole small network |
| 15 | Medium | The password `12345678` is accepted; old files stay open to an old password |
| 16 | Medium | Checksums lie beside the files they check; build tools without a pinned hash |
| 17 | Medium | 24 words: core dumps, screen capture, print, copies in memory |
| 18 | Low | Private payments: "Left to spend after" is wrong |
| 19 | Low | A payment link's note and amount are dropped without a word |
| 20 | Low | Saving a copy overwrites a neighbour file, follows links, and is readable by others |
| 21 | Low | Command line: no receiver shown, a secret in the arguments |
| 22 | Low | Update version: the strict check is off |

---

## 1. "Sign with this key" lies about an instant emptying. High

`ui/src/screens/joint.ts:52` tests only `j.vault !== null`. `wallet_joint.rs:143` sets `vault` for **every** call on a
vault, not only `agree`. The screen then always says: "This empties a vault: all X BHRAM leave it after 24 hours for",
and an address taken from the first value that begins with `@`. `j.call` is sent to the window and never shown.
`savings.bhs`: `rescue()` needs only `signed(owner)`, pays everything to the recovery address **at once** and closes.

Steps. The thief has the recovery key, which is the case the vault exists for.
1. From the recovery wallet: `bhram-wallet contract call <vault> rescue --with <owner's address>`. Copy the text.
2. "Please sign this so that we can move to a new vault; you have a day to say no." The owner pastes it under
   Vault, Sign with this key.
3. He reads "after 24 hours for", then an **empty** address (`rescue` has no values), and presses Sign it.
4. `joint_sign` finds it complete and sends it from the owner's own computer. The vault is empty in the next block.

Every other single-key call can be hidden the same way.

```rust
// crates/bhram-wallet/tests/devnet.rs
#[test]
fn a_joint_call_that_one_key_could_make_alone_is_not_signed() {
    let d = Dev::new(1);
    let ((mut me, a), (mut cold, _), v) = two(&d);
    for w in [&mut me, &mut cold] { sync(w); }
    let p = block_on(cold.prepare(Action::ProgramCall { contract: v, call: "rescue".into(), values: vec![], budget: None, slip_bps: 0, with: vec![a.clone()] })).unwrap();
    let t = cold.joint_text(block_on(cold.confirm(&p.draft)).unwrap().id).unwrap();
    assert!(block_on(me.joint_sign(&t)).is_err(), "only `agree` needs both keys");
}
```
```ts
// apps/desktop/tests/screens.test.ts; mock.ts answers `rescue` for this text
test("a joint signature shows the call it is for", () => open("", async (p) => {
  await go(p, "Vault"); await press(p, "Sign with this key");
  await p.locator("#joint-text").fill("BHRAM-JOINT:RESCUE"); await press(p, "Look at it");
  await p.getByText("at once").waitFor();
  assert.equal(await p.getByText("after 24 hours").count(), 0);
}));
```
Root fix, in the wallet and not in the window: for the vault's code, `read()` accepts a joint call only if the action
is `agree`. `JointView` carries a typed `effect` (what leaves, to whom, when), worked out in Rust. The window words
only that and refuses an effect it does not know.

## 2. The confirm screen names no receiver. High

`desk.rs:470` fills `Preview.to` for `Send`, `Recover`, `Collect` and `AssetSend`; all else gets `""`. The shared
second step (`payments.ts`, `review()`) never shows `to`, not even when it is there. What the person sees last:

| Action | Shown last | Not shown |
|---|---|---|
| Send privately (`bhrp1…`, 2,500 letters) | amount, fee, left | the receiver |
| Lock until a date | amount, "nobody can move these coins before …" | the receiver, or that there is one |
| New limit | the amount set aside | the program, the limit, who it may pay |
| Fill a new vault | "Be sure you can open that wallet" | the recovery address, which **can never be changed** |
| Take coins out of the vault | "Both wallets … show" | the receiver |
| Contract call, contract start | changes for this wallet | contract number and every value, addresses too |
| Announce new rules | a sentence | the code number |
| Send an asset | the typed amount and `short(to)` | the whole address |

Steps. Ordinary clipboard malware waits for `bhr1` or `bhrp1` and puts in its own. Send privately, paste, Review,
Send. A private address is too long to check in the field, the confirm screen does not say that anybody is paid, and
a private payment leaves no trace. A swapped recovery address gives the thief the vault's second key for good.

"Move with both keys" has the same fault in another form: it shows `to.input.value`, the text of the field, not
the address in the draft. If a `bhram:` link was pasted, the link is shown as if it were an address.

```rust
// apps/desktop/src-tauri/src/desk_tests.rs
#[test]
fn the_confirm_screen_names_everyone_who_gets_something() {
    let d = tempfile::tempdir().unwrap();
    let (mut w, t) = desk(d.path());
    make(&mut w);
    fund(&mut w, &t, 100_000_000);
    w.sync().unwrap();
    let to = bhram_core::Address(bhram_core::OwnerCommit([9; 32])).to_string();
    let p = w.prepare(&Act::Lock { to: to.clone(), amount: "1".into(), until_ms: u64::MAX / 2 }).unwrap();
    assert_eq!(p.to, to);
    let p = w.prepare(&Act::Budget { name: "Agent".into(), to: to.clone(), limit: "1".into(), total: "5".into(), period_ms: 86_400_000, ends_ms: None, only: String::new() }).unwrap();
    assert_eq!(p.to, to);
}
```
```ts
test("no second step without the whole receiver", () => open("", async (p) => {
  await go(p, "Shielded"); await press(p, "Send privately");
  const to = `bhrp1${"q".repeat(300)}`;
  await p.locator("dialog").getByLabel("To").fill(to); await p.locator("dialog").getByLabel("Amount").fill("1");
  await press(p, "Review");
  assert.equal(await p.locator("dialog .address").getAttribute("aria-label"), to);
}));
```
Root fix: one function in `bhram-wallet`, `Preview::says(&self) -> Vec<Line>`, that matches on `Action` **without a
`_` arm** and lists every receiver, limit, date, contract and value of the stored draft. Desktop, command line and web
show that list and nothing of their own; a new kind of action then does not compile until it is worded. For a
`bhrp1` address: the seal drawing, first and last 12 letters, and a check code of 6 digits both people can read out.

## 3. A web page can unmask a Tor user. High

`bhram-privnet/src/front.rs`, `from_here()` lets a request in if `Host` is local and there is no `Origin`. Its comment
says a page "always names its site when it sends, and its own host when it pretends to be local". That is wrong for
the simplest request: `<img src="http://127.0.0.1:8655/…">` is a GET with the host `127.0.0.1:8655` and **no**
`Origin`. The port is fixed (`link.rs:13`). `sealed.rs` tests a foreign host and an `Origin`, not this case.

Steps. The attacker runs the onion node that the person asks (or works with it), and any web page or advert.
1. The person has Tor on in BHRAM and opens the page in an ordinary browser. The page sees 203.0.113.5 and loads
   `http://127.0.0.1:8655/v1/block/1?x=203-0-113-5-7f3a`.
2. `account(path)` is `""`, so it goes out on the **general** circuit, the one that also carries `/v1/note/{id}/proof`,
   `/v1/status` and `/v1/block/…` of the wallet.
3. The node sees the mark and, on the same circuit, proofs of the wallet's coins. A coin has an owner:
   internet address, wallet address and balance are now one record.

The mark passes `http::plain()`. New versions of Chrome ask before a public page may reach this computer; other
browsers, and pages opened from a file, differ. The app must not depend on it.

```rust
// crates/bhram-privnet/tests/sealed.rs, beside "A web page in this computer's browser gets nothing"
for head in [
    format!("GET /v1/block/1?x=mark HTTP/1.1{here}"),                          // <img>: no Origin at all
    format!("GET /v1/block/1?x=mark HTTP/1.1{here}\r\nsec-fetch-site: cross-site\r\nsec-fetch-mode: no-cors"),
] {
    assert_eq!(ask(&head, "").await.0, "403", "{head}");
}
```
Root fix: the program that starts `bhram-route` gives it a random key through standard input (the pipe is there
already), and every request must carry it in a header. A page cannot set a header without asking first. The same key
closes finding 10. Also refuse every request with a `Sec-Fetch-*` header, and put coin proofs on the account's circuit.

The normal node (`bhram-rpc`) also answers such GETs, but a page cannot read the answer, and nothing is sent on.

## 4. A fake network looks real. High

`join.ts` takes any invitation. `NETWORK_ID` is one constant for all networks, so About and Nodes show the same name
for every one of them. The word "genesis" does not occur in the window, and nothing shows a fingerprint. Without
`packaging/genesis.bhram` the installer brings no network, and `build.ts` prints only a warning for that.

Steps. The thief presses "Start a new network" at home: he is the only validator and gets every coin.
"BHRAM is here, this is the invitation", as text or as `bhram-invitation.bhram`. The seller joins. The thief pays
50,000 BHRAM: Final, Received, proven by the light client. All of it is true, on a network that is worth nothing. The
seller hands over the goods. The other way round it is a trap too: a wallet folder joins one network only, once.

```ts
test("joining shows which network it is, before the yes", () => open("node=nonet&balance=none", async (p) => {
  await press(p, "I have an invitation"); await p.locator("#invitation").fill("bhram-join:AAAA.AAAA");
  await press(p, "Look at it");
  await p.getByText("Network number").waitFor();
  await p.getByText("1 validator holds all of the vote").waitFor();
}));
```
Root fix: two steps. `network_look` returns the hash as a drawn seal and 8 groups of 4 letters, the date of the first
block, how many validators and how the vote is divided, and whether it is the network this release was built for.
The release has the main network's hash compiled in and says loudly "This is **not** the BHRAM main network". A
receive screen on another network carries that line for good. A tagged release without `genesis.bhram` must fail.
