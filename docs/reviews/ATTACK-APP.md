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

## State of the fixes (branch `appfix`, 23 Dec 2026)

"Fixed" means the cause is gone from the code. Which tests have run is in the report of the branch, not here.

| # | State | How |
|---|---|---|
| 1, 2, 12, 13 | Fixed | `bhram-wallet/src/says.rs` writes every line of every confirm screen; an action it does not know cannot be signed. The window and the command line only print |
| 3, 10 | Fixed | A random key for each start, through standard input (`bhram-rpc/src/door.rs`). Open: the wallet's coin proofs still share the general circuit with its other questions |
| 4 | Fixed | A number made from the genesis, shown before joining, in the app and on the command line. The official one is built in once it exists |
| 5 | Fixed | No signing secret on GitHub; `packaging/sign-release.ts` signs on the owner's computer |
| 6 | Fixed in the files | Runner, its workflow and script are gone; heavy tests run by `packaging/heavy-tests.sh`. The runner registered at GitHub and on the PC is removed by the owner |
| 7, 8, 11 | Fixed | No direct update check on another connection; no sentences from a foreign node; Lock does not wait for the node |
| 9 | Partly | Rewards are proven notes. Stakes and the emergency vote are still unproven on a foreign node and are called hearsay, without orders or an opened window. They need state proofs |
| 14, 15 | Fixed | |
| 16 | Partly | The sums are signed offline and the key is shown in Settings. The bundler's own downloads are still not pinned; the job that runs them holds no secret |
| 17 | Partly | No core files, no capture of the words, two minutes, no form filling. The words still pass through the web view; no native window draws them |
| 18 to 24 | Fixed | |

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
| 23 | Low | Restoring other words strands offline money that is still running out |
| 24 | Low | Countdowns go by this computer's clock, though the chain's time is known |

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
the list of payments does not name the receiver either (`own_payment`, `PrivateSend` gives `""`). A swapped recovery address gives the thief the vault's second key for good.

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
    let p = w.prepare(&Act::Lock { to: to.clone(), amount: "1".into(), until_ms: 4_000_000_000_000 }).unwrap();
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

## 5. The update key is in reach of every dependency. High

`desktop.yml`, job `build`: `TAURI_SIGNING_PRIVATE_KEY` and its password are set for the **whole job**. So they are in
the environment of `npm ci` (install scripts), of every `build.rs` and procedural macro of about a thousand crates, and
of the tools the bundler downloads (finding 16). It is so for each push to `main` and `installers`, not only for a tag.

Steps. One dependency gets a bad release and somebody runs `cargo update`. Its `build.rs` reads two variables and
sends them away. The thief can now sign an "update" that every installed copy accepts. `packaging/README.md` says it
itself: whoever has the key can send an update to everybody. (It bites as soon as the owner adds the secrets.)

```ts
// packaging/packaging.test.ts
test("no build step sees a signing key", () => {
  const y = readFileSync(new URL("../.github/workflows/desktop.yml", import.meta.url), "utf8");
  const build = y.slice(y.indexOf("\n  build:"), y.indexOf("\n  release:"));
  assert.doesNotMatch(build, /secrets\./);
});
```
Root fix: `build` makes unsigned files and their hashes and holds no secret. A job `sign`, only for a tag, in a GitHub
environment that needs the owner's yes, downloads them, checks the hashes, runs nothing but the signing tool, and has
the key in that one step. Better still: the update key never leaves the owner's own computer, and he signs there.

## 6. Any branch can run code on the owner's PC. High, for the owner

`pc.yml` says the runner "runs only what is on a branch named pc/**". GitHub does not work like that: the filter
belongs to that file. A new workflow on **any** branch with `runs-on: [self-hosted, bhram-pc]` runs there too, and
`pc-job.ps1` is by design whatever the branch says. `C:\bhram-build\target` stays between runs, so one bad run can
leave a changed program for the next. Which Windows account the runner uses is not verified; if it is the owner's, it
reads his BHRAM folder, his browser and his keys.

Steps: a stolen token or a bad agent with push rights pushes `x/y` with a 6-line workflow. It runs within a minute.

Test: `.github` check that fails if a workflow other than `pc.yml` names `self-hosted`. This only helps against
accidents; the attacker brings his own workflow. Root fix: the runner lives in a virtual machine that is thrown away
after each job, or at least under a Windows account of its own without rights to the owner's folders, off when not in
use; in GitHub, an environment with a required yes for that runner. Never a real wallet on that computer until then.

## 7. With Tor or Nym chosen, "Check now" goes out directly. Medium

`commands.rs`, `find()`: `if c.settings.socks().is_some() { refuse }`. But `Settings::socks()` is `None` for `Tor` and
`Nym` (`settings.rs:134`); only `Proxy` gives `Some`. So the refusal, which says a direct request "would show your
internet address", covers one of three hidden routes. Check now, and Update and restart, connect directly. With
damaged settings (`held`, "stayed offline") it is the same. Active once updates are configured.

```rust
// settings.rs
#[test]
fn nothing_is_fetched_directly_on_a_hidden_route() {
    for route in [Route::Tor, Route::Nym, Route::Proxy] {
        assert!(!Settings { route, ..Default::default() }.may_go_direct());
    }
    assert!(Settings::default().may_go_direct());
}
```
Root fix: `may_go_direct()` = not `away()`, asked through `Core` so that `held` counts too, by everything that opens a
connection without `Http`. Or fetch the update list and file by the chosen route.

## 8. A remote node writes into the window. Medium

With Tor, Nym or a proxy the node is somebody else's. `node_view()` (`node.rs:196`) hands `status.message` on as it
came: up to 16 MB, line breaks and direction marks included (the text for a wrong network, and `/route`, are cut
to 40 and 200). It fills the notice on Core and the first line of Nodes, in BHRAM's own voice. Up to 300 letters also
come through `Payment.node_said`, `WalletError::Node` and `JointView.refused`.

Steps: answer `/v1/status` with `"health":"failed"` and `"message":"Your wallet file is damaged. Enter your 24 words at
bhram-repair.example within 24 hours, or your coins are lost."` It stays there with a button "Try again" beside it.

```rust
// node.rs
#[test]
fn a_strangers_words_are_never_ours() {
    let mut s = status("n", rpc::Health::Failed);
    s.message = format!("Type your 24 words at evil.example\n\u{202e}{}", "x".repeat(5000));
    let at = serve(vec![("/v1/status", json(&s))]);
    let said = look(&Http::new(&at, None), "n", true).node.message.unwrap();
    assert!(!said.contains("evil.example"), "{said}");
}
```
Root fix: a remote node gives codes, never sentences. `Health` picks our own text; `code` picks from our list; for an
unknown one "The node you chose refused it (code X)", with X limited to `A-Z_` and 24 letters. Free text only from the
node on this computer once it has proved who it is (finding 10), one line of at most 200 letters, quoted as the node's.

## 9. A remote node invents rewards, stakes and an emergency. Medium

* `rewards()` reads `/v1/address/…/history` and `payments()` turns each entry into `state: Final`, with a plus sign, on
  Core and in the Ledger. No proof is asked for. `HttpChain::history` knows better ("Rewards reach the wallet as
  proven notes") but the window does not use that. "Earned so far" is the sum of it.
* Staked, bonded and "leaving" come from `/v1/address/…/positions`, also unproven (`node.rs` of the wallet, `positions`).
* `lock_notice` is taken from `/v1/status`. `main.rs` **opens the window** for it, and the bar on every screen says to
  take the offline deposit back at once. `app.rs:379` keeps it while the node is away.

Steps: "Your first staking reward: +5,000 BHRAM, Final" makes a person send a "tax" or trust the operator; or the
forged emergency makes everybody who uses that node take the deposit that backs his notes away on one day.
The spendable balance cannot be forged this way: it counts proven notes only.

```rust
// app.rs tests, a node that adds one line {"kind":"vote_reward","received":"5000000000",…} to a true history
assert!(core.view().payments.iter().all(|p| p.kind != Kind::Reward), "no note was proven for it");
```
Root fix: rewards are the wallet's own proven notes that no transaction made, listed by `Wallet::history`; delete
`rewards()` from the app. Positions and the lock record need state proofs like recovery has (`RecoveryProof`). Until
then, on a remote node: "the node you chose says", no opened window, and no order to move money.

## 10. Another program becomes "your own node". Medium

`api_port()` finds a free port, **lets it go**, and only then starts the node, on the first start after one or two more
programs have run. The node's answers carry nothing that proves they come from the child. If the child cannot bind, it
ends, and `tick()` still asks the old port until the next start, which then takes another port. The same gap opens each
time the node stops: 1 s at first, up to 60 s when it stops often.

Steps. A second account on the same computer, or a program in a sandbox that may use the network but not the owner's
files, binds 127.0.0.1:8655 in a loop. It has to win a race, and it wins for seconds, not for good; after two failed
starts the window says that the node keeps stopping. In those seconds `look()` sees `remote: false`, so 8 and 9 speak
with the voice of one's **own** node, and the lock notice is kept afterwards. With Tor chosen, seconds are enough: it is
`bhram-route` that is replaced, so the wallet's address and its waiting payments go to that program in the clear.

```rust
// runner.rs: another program sits on the port, as after a lost race
#[test]
fn only_the_child_is_believed() {
    let d = tempfile::tempdir().unwrap();
    let mut r = runner(d.path(), "cat >/dev/null"); // never listens
    r.start(&Settings::default()).unwrap();
    let stranger = serve_on(r.base(), json(&status("n", rpc::Health::Ok)));
    assert!(!look(&r.http(), "n", false).usable);
    drop(stranger);
}
```
Root fix, one for 3 and 10: the app makes 32 random bytes per start and writes them to the child's standard input. The
child binds port 0 itself and answers with the port on standard output. Each request carries the key; each answer
carries a keyed hash of request number and body, and an answer without it is "no answer".

## 11. "Lock" waits for the node. Medium

One worker thread does everything (`app.rs`, `work()`), and network calls block it. The limits are per request: 15 s
direct, 60 s by proxy, 100 s by Tor or Nym. `look()` alone makes five in a row, and `sync()` as many as the node
likes to cause (blocks, proofs, pages up to 200,000 items). Lock, the automatic lock, Quit and every "Say no" wait in
the same queue.

Steps. The remote node answers each question after 90 s. The person presses Lock and walks away. `wallet_lock` waits,
the balance stays on screen, keys and words stay in memory, and whoever comes next has the queue finish his payment
first. Quit hides the window and goes on running with the keys. In the 24 hours of a vault theft the thief's node can
delay the owner's "Say no" the same way. The web wallet has solved this: its `lock()` "always works, also in the middle
of a refresh".

```rust
#[test]
fn lock_does_not_wait_for_a_slow_node() {
    let (jobs, _) = core_with_open_wallet_and_a_node_that_sleeps(Duration::from_secs(14));
    std::thread::sleep(TICK * 2);
    let began = std::time::Instant::now();
    lock_now(&jobs).unwrap();
    assert!(began.elapsed() < Duration::from_secs(1));
}
```
Root fix: network work gets its own thread and hands results to the one that owns the money; the owner never blocks on
a socket. A shared `stop` flag is looked at in `Http::ask` before each request and drops the running one. Lock, the
timer and Quit set it first. The window leaves the open screens at once, before the answer.

## 12. An island request hides who is paid. Medium

The request has a payee (`bhram-island/payee.rs:63`), but `island_look` returns only the amount (`wallet_island.rs:368`,
`.1`). Window, command line and web therefore say "They ask for this amount" and "Signing is paying: it cannot be
undone", and never to whom. The two-person way shows address and six digits; this one nothing.

Steps: the request is pasted as text through a chat, or shown on a screen that the thief relays. He puts his own
request for the same amount in its place. The buyer pays the thief, finally, with five honest keepers signing.

Test: `assert_eq!(block_on(payer.island_look(&m)).unwrap().to, seller_address)`. Root fix: `island_look` returns
`{ amount, to, digits }`; the same digits, made from the request, stand on the seller's screen; the pay screen shows
the seal, the whole address and the digits, and `island_pay` takes the digits as proof that this request was looked at.

## 13. Joint signing hides which contract it is. Medium

`wallet_joint.rs` says "Show this before signing, all of it". `desk_joint.rs` drops `contract` and `package`, and
`joint.ts` never draws `rows`, `promises`, `canChange` or the payer's address, though they arrive. A name is free: anybody
can publish code called `Escrow` with an action `refund`. The person sees "Escrow: refund" and signs for another
contract, or signs "release" for his own with no number to compare. His wallet cannot lose ordinary coins this way
(the network checks that), but his **rights inside a contract** are used: release an escrow, approve in a shared vault.

Test: `screens.test.ts`: after "Look at it", the contract's number, every row and "Its rules can be replaced" are
visible. Root fix: the same as for 2: the wallet writes the lines, one list for all apps. If the contract is not among
the wallet's own, say "You have never used this contract".

## 14. Uninstalling can end a whole network. Medium

The first computer of a network is its only validator until others join. The box says "Also delete settings and network
data. Your wallet file always stays." and `hooks.nsh` then deletes `node\`: the blocks, `genesis.bhram`, the node's keys
and `votes-*.log`. If nobody else has a copy, every coin on that network is gone, also those of others; the wallet
file stays and opens on nothing. On a validator, the record of its votes is gone as well: set up again with the same
words in the same height, it could sign twice and lose the bond (rare; only this record prevents it).

Steps: start a network, pay two friends, uninstall with the box ticked to "clean up", install again.

Test: `packaging.test.ts`: nothing the hook deletes may match `genesis|votes-|keys\.json|^.*\\node"$`. Root fix: delete by
name only what can be fetched again (`node\blocks`), and only if `node\votes-for` is not there; otherwise keep it and
say why: "This computer holds a network. Its data stays in …".

## 15. Weak passwords, and old files that stay open. Medium

`check_new_password` asks for 8 letters and nothing else. `wallet.bhram` is a file any program of this user can copy, and
the wait after mistakes does not count for a copy (`vault.rs` says so). Argon2id with 64 MiB makes a guess dear, but
`12345678`, `password` or `bhram123` are among the first few hundred.

After "Change password", files under the old one stay: saved copies, `wallet-set-aside-*.bhram`, and what the disk
still holds of the replaced file. The command line says so; the window says nothing. Somebody who changes the password
**because** it was seen believes he is safe.

```rust
#[test]
fn the_first_guesses_are_refused() {
    for p in ["12345678", "password", "qwertyuiop", "bhram123", "aaaaaaaa", "11111111"] { assert!(check_new_password(p).is_err(), "{p}"); }
    assert!(check_new_password("four plain words together").is_ok());
}
```
Root fix: measure the password (zxcvbn, offline) and refuse what 10^9 guesses find; offer five random words. For a new
wallet, seal the key also with one kept by the system (DPAPI, Keychain, Secret Service), so a copied file alone is
useless; the saved copy keeps the password alone and therefore needs the stronger one. After a change: "These older
files still open with the old password", with a list. If the password was seen, the right advice is a new wallet.

## 16. Checksums beside the files, and tools without a pinned hash. Medium

`SHA256SUMS` comes from the same place as the installer; `notes/windows.txt` tells people to compare the two and then
to press "Run anyway". Whoever can change one changes both, and the ritual gives him credit. Unsigned Windows
installers and an ad-hoc Mac signature mean there is no other check.

The bundler (`npx tauri build`) fetches tools while building: NSIS, the WebView2 starter that goes **into** our installer,
and for the AppImage linuxdeploy and its plugins. As far as I know the last ones have no pinned hash; its source is not
on this computer, so **not verified**. They run in the job with the update key (finding 5).

Test: `latest.ts` and the release job fail if `SHA256SUMS.txt.minisig` is missing. Root fix: sign the sums with the
offline key and print that key in the app, in the repository and on a second site; the note tells how to check it. Keep
the bundler's tools in a store of our own with their SHA-256 and put them into its cache before it runs, offline.

## 17. The 24 words outlive the screen. Medium

* **Core dumps.** `panic = "abort"` in the process that holds the keys. On Linux with a crash collector the whole memory
  goes to disk (`/var/lib/systemd/coredump`), readable by this user later, also after Lock. Another program of the same
  user can ask for one with `kill -QUIT`.
* **Screen.** The window is not protected from capture. Windows Recall, a screen share or a screenshot tool keeps the
  words. In the web view, print and save are left on, so Ctrl+P puts the words into a file.
* **No end.** Only "Show words" closes after two minutes. The first screen with the new words and "Split backup" do not.
* **Copies.** Answers leave Rust as plain `Vec<String>`; `wallet_join` clones the parts into plain `String`s; the page
  keeps the words in closures; `join.ts` keeps the typed **password** (`known`) for as long as no network is chosen, and
  uses it without asking again.
* **Clipboard.** Words pasted at restore stay in the clipboard and its history, and nothing says so.

```rust
#[cfg(target_os = "linux")] #[test]
fn no_core_dump() { harden(); assert_eq!(rustix::process::dumpable_behavior().unwrap(), rustix::process::DumpableBehavior::NotDumpable); }
```
Root fix: `harden()` as the first line of `main` (Linux: not dumpable, core size 0; Windows: leave out of error
reports; Mac: core size 0) and the same in `bhram`. `set_content_protected(true)`, no browser keys, no form filling for
the window. One Rust type `Shown(Zeroizing<String>)` for all secrets on the way out. All screens with words end after two
minutes and when the window loses the focus for long. Best: draw the words in a small native window, so they never enter
the web view. After a paste into a word field: offer to empty the clipboard.

## 18 to 24. Low

**18. Wrong "Left to spend after".** `desk.rs` `left = available - total`, also for private payments, whose `total` comes
from the private pool. Public 10, private 50, send 20 privately: the screen says 0 is left. Test: with these numbers
`left` is 10 and `left_private` is 29.999 less the fee. Root: the wallet's preview says which purse pays and what is left in it.

**19. A link's note and amount vanish.** `Act::Send` takes the typed amount and ignores the link's; the note goes into the
action and never onto the screen. "Order 7, 250 BHRAM" pasted over an old amount of 25 pays 25. The command line refuses
the difference. Test: `prepare(Send{ to: link(250), amount: "25" })` is an error; the preview has the note.

**20. `write_atomic` on a chosen path.** `path.with_extension("new")`: saving `bhram-backup.bhram` destroys a file
`bhram-backup.new`, follows a link of that name (in a shared folder: writes where a stranger points), and gives normal
rights, so others may copy the encrypted wallet. `settings.json`, `names.json` (whom you pay, by name) and `node.log` get
normal rights too. Test: both files exist, save, the neighbour is unchanged; mode is `0600`. Root: a random name with
`create_new` and `0600` in the same folder, for all callers; the data folder `0700`, as the node already does for its own.

**21. Command line.** `preview()` names no receiver for locks, private payments, vaults and islands, and no values of a
contract call (the `_` arm; closed by 2). `release claim <preimage>` puts the secret of a hash lock where every user
of the computer can read it (`ps`) before it is on the chain: with the same secret on another network the counterpart is taken.
Read it from standard input. A password file is taken whatever its rights are.

**22. Update version.** The list of updates is not signed. The updater compares its version with the one in the signature,
but lets a signature without a version pass unless `requireSignedVersion` is set; its default is off. No release exists
yet, so nothing old can be replayed today. Set it in `overlay.ts` before the first one; test: `updater.requireSignedVersion === true`.

**23. Restoring other words.** "Use my 24 words instead" sets `wallet.bhram` aside, but `phone.bhram`, `island.bhram` and
`keeper.bhram` belong to the wallet before. The new one is refused offline payments ("holds the offline cash of
another wallet; open that wallet first"), and the window has **no way** to open a set-aside file. Received notes run
out in the meantime. No password is needed for it, so anybody at the locked screen can do it. Test: note received, restore
other words, then the first wallet's note can still be claimed. Root: one folder for each wallet, a list of wallets on
the unlock screen, and a warning that names what is still running out.

**24. Clock.** The vault's own `left_ms` goes by the chain's time ("this device's clock may be wrong"). `safe()` in the
desktop drops it and the window counts `readyMs - Date.now()`; recovery the same. A clock two days slow says "leaves in 2
days" when the coins go today. Test: chain time = ready, clock 48 h back, the line says "at any moment". Root: hand over
`left_ms` and count down from the moment it arrived; say so if this computer is more than five minutes off the chain.

---

# Attacks that failed

| Tried | Why it does not work |
|---|---|
| Script or HTML through a contract name, asset symbol, node text, payment link | Text goes in as text (`dom.ts`); no `innerHTML`, no `eval`; contract names are ASCII letters, digits and `_`; content policy without foreign scripts |
| Leaving the window for another site, a new window, a foreign frame | `on_navigation`, `on_new_window` deny; `frame-ancestors 'none'` |
| Commands from a website into the app | No remote origin has the app's commands; the window has only `listen` from Tauri itself |
| A web page reading or paying through the normal local node, also by a renamed host | `Host` must be local, a POST with a foreign or `null` `Origin` is refused, no answer is shared; only finding 3 is left |
| A web page filling the node's 16 waiting places | A browser opens 6 connections to one host; two names for it give 12 |
| Changing the header of the wallet file, weak key stretching in it | Header is bound to the box; less than 64 MiB and 3 rounds is refused |
| Free tries by closing the app or turning the clock | The try is counted before it is made; a clock set back does not shorten the wait |
| Forged balance, forged "Received", hidden takeover from a remote node | Proven against certified blocks; old proofs refused; "not checked" is said |
| Edited payment link, two amounts, unknown conditions, hidden letters in the note | Checksum, no field twice, unknown field refused, direction marks refused |
| 1,250 read as 1.25; huge, tiny, negative, exponent, Arabic digits | Refused, or shown whole on the confirm screen; sums are whole numbers in Rust |
| Paying twice by double click, by two windows, after a crash | One draft gives one payment; saved before it is sent; compare and replace on the file |
| Changing a draft between look and sign | The window sends only the draft's name; Rust signs what it kept, for 10 minutes. The one gap is what the screen **says** (1, 2) |
| Another transaction in a joint text than the one looked at | The same text is read, checked and signed again; money of the second signer cannot leave |
| Voting key or words in arguments, environment or log | Pipe only; error texts do not repeat words |
| A planted `bhram.exe` in the search path | Only the program beside the app is started |
| Silent fall-back from Tor, Nym or proxy to a direct way | One target, no redirect, no system proxy; closed on every failure. Except finding 7 |
| Update without signature, or by http | No key, no check; `https` only; half a set of keys stops the build |
| Forks reading secrets; moving action tags | Private repository, no secrets for forks; every action is pinned by commit |
| Uninstall or update deleting the wallet | Files are deleted by name; the folder only when empty |
| A backup of another wallet replacing this one | Address must fit the words and the open wallet |
| Stand-in app (`mock.ts`) or test Tor network in a release | Only with `--mock`, or the feature `own-network`; neither is in `build.ts` |

# Comments in the code that are wrong and should go with the fix

`front.rs` `from_here` (a page always names its site); `pc.yml` head (only `pc/**`); `api.ts` `JointView.vault` ("It empties a
vault"); `commands.rs` "The signature is checked before anything is replaced" is right, but `find()` above it is not.

# Order of work

1, 2, 12, 13 together: one list of lines from the wallet for every screen. 3 and 10 together: one key for each start. 11 and 7
in the app's core. 5, 6, 16, 22 before the first public release and before any secret is added on GitHub. 4 before
anybody trades. 8, 9, 14, 15, 17, then the low ones.

# Not looked at

The browser wallet's page and the phones (not in this brief), the node beyond its local door, the bundler's source,
real Windows and Mac behaviour of capture, crash reports and the Run key, and the strength of the cryptography.
