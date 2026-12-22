# The peer network

Written by `nodes`. Code: `crates/bhram-net`. Every number here is printed by a test; the command is beside it. They come from models of a network, not from a real one with thousands of nodes.

## Links
QUIC with TLS 1.3, key exchange X25519MLKEM768, each side proves the key that names it. A node listens on IPv4 and IPv6; if the computer lacks one of them it goes on with the other. A taken port is named in the error, unless the node takes no incoming links: then any free port will do.

## Growing (`growth.rs`)
Up to 8 outgoing links. Five are steady: drawn at random, never judged by speed. Three are judged by what they delivered first and by their round trip; the poorest is given up after a new one had its trial of 3 minutes. About every 10 minutes one more link is tried.

Test: `cargo test --release -p bhram-net --test growth -- --nocapture`.

## Not being surrounded
An attacker who holds all links of a node can hide the chain from it. What stands in his way:
- at most two outgoing links into one neighbourhood (/24 or /48), four incoming;
- the address book keeps at most 64 unproven addresses from one teller, 256 from one teller's neighbourhood, 16 in one neighbourhood;
- each new link is, by a coin toss, one that worked before or one never tried, so whoever once filled the book with his own does not stay for ever;
- the two steady links that lasted longest are the first ones after a restart;
- if no block came for three minutes, one extra link a minute is tried.

`BHRAM_SIEGES=5 cargo test -p bhram-net siege -- --nocapture`, eight hours of model time replaced by four, five runs each, 400 honest nodes of which 30 % are away:

| Attacker's neighbourhoods | Anchors | His share of the 8 links after a restart | Surrounded |
|---|---|---|---|
| 4 | no / yes | 0.8 / 1.0 | 0 / 0 of 5 |
| 40 | no / yes | 5.2 / 4.0 | 0 / 0 of 5 |
| 400 | no / yes | 6.6 / 5.6 | 1 / 0 of 5 |

Read it as it is: five runs are few. Whoever holds as many neighbourhoods as there are honest nodes gets most links, and only the anchors and luck keep the victim connected. If both anchors are away at the restart, they do not help. A new node has no anchors: it depends on its seeds.

## The quiet first leg (`stem.rs`)
A payment made here first goes from node to node, one at a time, and only then to everyone (Dandelion++). It hides who made it from those who watch the network, not from the first node it is handed to: that one knows an address, though not whether the payment started there. Hiding the address needs Tor or Nym.

Test: `cargo test --release -p bhram-net spies -- --nocapture`. Result: not measured yet.
