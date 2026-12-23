# Hiding the sender's internet address

Tor and Nym are inside the program `bhram-route` (crate `crates/bhram-privnet`), which is installed beside `bhram` and the desktop app. Nothing else has to be installed or running.

| Route | How | Hidden from the node | Still visible |
|---|---|---|---|
| Normal | this computer's own node hands the payment quietly through other nodes (`bhram-net/src/stem.rs`) | nothing; the first node on the walk may guess where it began | peers see this computer's address |
| Tor | Arti, to a node's onion address | internet address | the internet provider sees Tor being used; one who watches both ends can match time and size |
| Nym | nym-sdk, to a node's Nym address | internet address, and timing much better than Tor | the Nym gateway sees the address, the clock and the volume, never the target. Sends filler, up to about 8 MB a minute for each identity |
| Own proxy | the app's requests go through a SOCKS5 proxy of the person's own to a node's web address | depends on the proxy | depends on the proxy |

Neither Tor (Arti 0.49) nor Nym protects its layers against a future quantum computer. An ordinary payment names its sender's account in the payment itself; hiding that is the private pool's work.

## Why a program of its own
* Nym needs `blake3` below 1.8.4 and the private pool's proof library needs 1.8.4 or later. One lock file cannot hold both, so the crate is its own workspace with its own `Cargo.lock`.
* About 700 more crates stay out of the program that holds the node's keys.
* It contains no way to reach a node except Tor and Nym, so there is nothing it could fall back to.

## How the parts use it
**Desktop app** (Settings, Connection). With Tor or Nym chosen, the person names a node by its onion or Nym address. The app starts `bhram-route` in place of its own node, on a local port the system picks, and the wallet asks it as it would ask a node. Each start has a new random key, handed over through standard input: a question without its mark is refused, so no web page and no other program can use the route, and an answer without it is not believed. The own node is off, because its peers would see this computer. While the route is not up the app says so, with percent or reason, and payments wait.

**A node** (`config.toml`):
```toml
[route]
way = "tor"                      # or "nym"; default "normal"
ask = ["<56 letters>.onion"]     # nodes that take this node's payments
visitors = ["tor", "nym"]        # let others reach this node's public API this way
open_waiting = false
```
With `way` set, the node goes on following the chain with its peers, and every payment handed to it by its owner leaves only by that way, never to a peer. If the way is down the payment waits and is tried again every minute. `way` and `visitors` work alone or together. The addresses for visitors are shown by `bhram status` and kept in the node's folder (`route/tor-address`, `route/nym-address`); they stay the same as long as the folder does.

**By hand**: `bhram-route run --dir FOLDER` reads `FOLDER/config.json`:
```json
{ "ask": { "way": "tor", "nodes": ["….onion"], "api": "127.0.0.1:8645" },
  "visitors": { "ways": ["tor"], "to": "127.0.0.1:PORT" } }
```
Any program that can ask a node can ask `api` instead (`bhram-cli --node http://127.0.0.1:8645`). `GET /route` tells the state.

The web wallet in a browser cannot do this: a browser gives no access to Tor or Nym, and `bhram-route` answers no web page.

## Rules, and the test that holds each
| Rule | Test |
|---|---|
| A route that is not up sends nothing, and no other way is taken | `sealed.rs`: `a_failed_route_sends_nothing_and_recovers_by_itself`, `nothing_is_sent_before_the_route_is_ready`; `tornet.rs` and `nymnet.rs` with the network switched off; node: `a_payment_leaves_by_tor_or_not_at_all`; app: `a_wallet_lives_behind_tor`, `with_tor_only_the_program_for_it_runs` |
| A payment once given to Tor or Nym never goes out the normal way later, also after a restart, unless the person agrees to exactly that | `a_private_payment_is_written_down_before_it_is_sent`; node: `what_was_once_private_stays_off_the_normal_way`, `a_payment_leaves_by_tor_or_not_at_all`; app: `a_wallet_lives_behind_tor`, "Tor asks for a node inside Tor, and going back into the open asks first" |
| Settings that cannot be read stop the start; they are not taken for "normal" | `an_unreadable_list_or_a_wrong_address_stops_the_start`; node: `mistakes_are_named`; app: `saves_and_loads_and_holds_back_when_damaged` |
| New circuit (Tor) or identity (Nym) for every payment, every repetition and every question about one payment; one for each account | `payments_and_accounts_do_not_share_circuits`, `tornet.rs`, `nymnet.rs` |
| No name lookup: only onion and Nym addresses are accepted | `names_and_numbers_are_refused`; in `tornet.rs` and `nymnet.rs` the kernel ends a process that makes a UDP socket |
| No clock, version or program name in a request, none in a node's answer | `a_request_says_nothing_about_the_sender`, `a_nodes_answer_does_not_show_its_clock` |
| "No answer" is never "not sent", and a lost connection is never a node's decision about a payment | `no_answer_is_never_called_not_sent`, `the_local_side_answers_only_programs_here_and_never_decides_a_payment` |
| Visitors reach the public API only, limited by circuit | `visitors_are_limited_by_their_circuit_and_get_the_public_side`, `one_circuit_cannot_take_all_of_a_nodes_seats` |

Exception to "no name lookup": to learn which gateways exist, the Nym library asks Nym's web directory, and for that its own encrypted name service (Cloudflare or Quad9). They learn that Nym is used, nothing about BHRAM. Tor needs none.

## Tests
From `crates/bhram-privnet`:
```
cargo test --no-default-features --features host             # light, no network at all
cargo test --features own-network,own-mixnet                 # all; Linux and the package "tor"
```
`tests/tornet.rs`: two `bhram-route` programs, three authorities and five relays of the real `tor` program. `tests/nymnet.rs`: real nym-sdk clients, Sphinx packets through two gateways and three mix nodes; only the registration at a gateway is left out. Both run in a network with loopback only. With Nym the parts inside the program were tested, not a finished `bhram-route` with a node beside it: a gateway of our own cannot be had. `sh crates/bhram-node/tests/route.sh` does the same with five real nodes, one of which pays by Tor, and `sh apps/desktop/src-tauri/tests/tor.sh` with four nodes and the app; the scripts say what to build first. On GitHub: workflow "Private routes".

## What only the real networks can show
Neither can be reached from the build machine. One command does the first five; it uses no money and no wallet:
* Windows: `powershell -ExecutionPolicy Bypass -File crates\bhram-privnet\real-networks.ps1`
* Linux, macOS: `sh crates/bhram-privnet/real-networks.sh`
* or `bhram-route check` from an installed copy, or the workflow with "real" ticked.

1. That Arti connects to today's Tor network and the onion address is published and found.
2. That two payments and a question arrive by different Tor circuits there, and how long they take.
3. Whether public Nym gateways serve clients without paid tickets. The library asks for the free allowance by default. If gateways refuse, Nym tickets have to be bought with NYM.
4. That a node keeps its Nym address when it starts again (registration at a real gateway).
5. That the program builds and runs on Windows, and its size.

By hand, with two computers:

6. A node with `visitors = ["tor", "nym"]` on one, the app set to its address on the other: a payment becomes final; with the first computer off, the app says so and the payment waits.
7. The same behind a phone's hotspot and after the computer slept.

## Limits
* A wallet's proofs for single coins share one circuit with its general questions. The app has one account, so this ties nothing together; someone who asks for several accounts through one `bhram-route` should know it.
* On "own proxy" the app does not hold back payments first given to Tor or Nym: they go through the proxy.
* Many streams at once from one Nym sender cannot be told apart from many senders; there only the total number of visitors limits a flood.
* Anyone can keep an onion service busy; Arti's proof-of-work defence is an experiment and is off.
* Where Tor itself is blocked, bridges are needed; they are not offered yet.
* Zones, the event feed and becoming a validator need the normal connection.

In the app the visitors' side is the switch "Let others reach my node by Tor or Nym" under Nodes: off at first, by Tor, by Nym or by both. The addresses stand below it once the way is ready.
