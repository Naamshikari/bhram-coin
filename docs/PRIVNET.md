# Hiding the sender's internet address

Crate `crates/bhram-privnet`. The wallet's connection to a node, with three routes the person chooses from. It replaces the direct HTTP client in the native apps.

| Route | How | Hidden from the node | Still visible |
|---|---|---|---|
| Normal | straight to a node; the node then walks the payment through other nodes (stem routing, `bhram-net/src/stem.rs`) | nothing | the node sees the internet address. With one's own node that is only oneself |
| Tor | Arti, inside the program, to the node's onion address | internet address | the internet provider sees Tor being used; one who watches both ends can match time and size |
| Nym | nym-sdk, inside the program, to the node's Nym address | internet address, and timing much better than Tor | the Nym gateway sees the address, the clock and the volume, never the target |

`Route::disclosure()` gives these texts, and the cost of each route, for the screen. Neither Tor (as used by Arti 0.49) nor Nym protects its layers against a future quantum computer.

## Rules, and the test that holds each
| Rule | Test |
|---|---|
| Never another route by itself. A failed route makes requests fail; only `switch` changes it, and leaving Tor or Nym for normal needs the person's yes | `a_failed_route_never_becomes_another_one`, `a_private_payment_is_not_repeated_in_the_open` |
| A payment first given to Tor or Nym never goes out the normal way later, also after a restart, unless the person agrees to exactly that | `a_private_payment_is_not_repeated_in_the_open` |
| A choice that cannot be read is an error, not "normal" | `an_unreadable_choice_is_not_taken_for_normal` |
| New circuit (Tor) or identity (Nym) for every payment, every retry and every question about one payment; one for each account | `payments_and_accounts_do_not_share_circuits`, `real_tor_on_a_network_of_our_own`, `real_nym_clients_on_a_mixnet_of_our_own` |
| No name lookup: only number, onion and Nym addresses are accepted | `names_are_refused`; both `real_…` tests are killed by the kernel on any UDP socket |
| No clock, version or program name in a request, none in a node's answer | `a_request_says_nothing_about_the_sender`, `a_nodes_answer_does_not_show_its_clock` |
| Retry only with identical bytes; "no answer" is pending, never failed | `a_lost_answer_is_retried_with_the_same_bytes_on_a_new_circuit` |
| Nothing is sent before the route is ready; states are off, connecting (percent, reason), ready, failed (reason) | `nothing_is_sent_before_the_route_is_ready`, `a_lost_route_is_shown_and_stops_requests` |

Exception to "no name lookup": to learn which gateways exist, the Nym library asks Nym's web directory, and for that its own encrypted name service (Cloudflare or Quad9). They learn that Nym is used, nothing about BHRAM. Tor needs none.

## Tests
| | What is real | Guard |
|---|---|---|
| `tests/sealed.rs` | our code; Tor and Nym are pretended | the kernel refuses every internet socket |
| `tests/tornet.rs` | Arti as wallet and as node; three authorities and five relays of the `tor` program | a network with loopback only; UDP kills the process |
| `tests/nymnet.rs` | nym-sdk clients, Sphinx packets through two gateways and three mix nodes, reply packets | the same |

```
cargo test -p bhram-privnet --features host                  # light
cargo test -p bhram-privnet --features tor,own-mixnet        # all; needs Linux and the package "tor"
```
All three passed on 22 December 2026 on the build machine (Linux). On GitHub: workflow "Private routes". It also builds for Windows, macOS and Linux.

## On the real networks: one command
```
cargo run --release -p bhram-privnet --features host,tor,nym --bin bhram-route-check
```
It opens a small node and a wallet on this computer that can meet only through Tor, then through Nym, sends a question and two test payments (no money), checks that no two came by the same circuit, and prints `tor: WORKS` and `nym: WORKS` or the reason why not. The first run takes several minutes. `-- tor` or `-- nym` tries one; `-- <onion or Nym address>` asks a real node. **Not run yet: neither network can be reached from the build machine.**

## For the apps
```rust
let net = Privnet::open(
    Some(dir.join("route.json")),
    nodes,                                   // Vec<Target>: number, onion and Nym addresses
    vec![Arc::new(Direct::default()), Arc::new(Tor::open(&dir.join("tor"))?), Arc::new(Nym::default())],
    Limits::default(),
)?;
net.start().await?;                          // state: net.watch()
let node = net.account(&address)?;           // get(path), post(path, json): the wallet's `Node` trait
let outcome = net.pay(&signed_bytes).await;  // Answered, Pending or NotSent
net.settled(&signed_bytes)?;                 // when it is final or refused
net.switch(Route::Tor, Consent::No).await?;  // then start() again
```
* Take one `Session` for each account. One session for two accounts ties them together.
* If `open` fails, show it and stop. Do not delete the file.
* Payments sent with `post("/v1/tx", …)` get the same protection as `pay`, without its retries.
* The two folders `tor` of a wallet and of a node on the same computer must differ.
* The web wallet cannot do this: a browser gives no access to Tor or Nym.

## For nodes
```rust
let app = router(api, public_options);       // Access::Public, never the owner's
let tor = Arc::new(Tor::open(&data.join("tor"))?);
keep_serving(|| { let t = tor.clone(); async move { t.host(80).await } }, app.clone(), HostLimits::default(), report);
keep_serving(|| open_door(&data.join("nym")), app, HostLimits::default(), report);
```
The onion address stays the same as long as the folder does. Each circuit appears to the API as an address of its own (`fd00:…`), so its limits work for each visitor. Nym does not tell which visits belong together; there only the total (`HostLimits::visitors`) limits a flood.

## Nym inside the program
It can be embedded, together with Tor in one program. Two obstacles were solved here: nym-sdk's file storage brings a second SQLite that cannot be linked beside Arti's (so a node's Nym identity is kept in plain files, `nym::Kept`), and its default shutdown adds a panic hook for the whole program with every identity (so each identity gets its own).

What cannot be decided here: whether public Nym gateways serve clients without paid tickets. The library's default is to ask for free bandwidth, and that is what we use. If gateways refuse, `bhram-route-check` says so, and Nym tickets would have to be bought with NYM. Tor has no such condition.

## Limits
* Many streams at once from one Nym sender cannot be told apart from many senders.
* Anyone can keep an onion service busy; proof-of-work defence exists in Arti only as an experiment and is off.
* Where Tor itself is blocked, bridges are needed; they are not offered yet.
* An ordinary (public) payment names its sender's account in the payment. Tor and Nym hide the internet address, not the account; that is the private pool's work.
