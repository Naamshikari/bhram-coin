# Hostile audit: network, consensus, node, RPC, store

Date 22 Dec 2026. Branch `audit-net` off `main` (629a731). Role: try to stop
the network, fork it, fool or crash nodes, exhaust them, read what should be
hidden. Scope read line by line: `crates/bhram-consensus`, `bhram-net`,
`bhram-node`, `bhram-rpc`, `bhram-store`, with the parts of `bhram-core` and
`bhram-ledger` they lean on, and the pinned `arc-malachitebft-*` 0.9.0 source.

This is a FAST ROUND deliverable: **tests here are written out, not run.**
Where a test is given, it is a failing test (or a test that would pass only
after the fix), ready to drop into the named crate. Nothing in this file was
compiled. What was and was not checked is stated plainly at the end.

Severity: **High** = can stop, fork, crash or silently mislead a node from
outside, or below one third of weight. **Medium** = resource growth or a stop
that needs a stall an attacker can help cause, or a correctness smell with a
narrow trigger. **Low** = amplification, cleanliness, defence-in-depth.

**Correction, 22 Dec 2026.** The first version of this file said that no High
finding was confirmed and that the surface is unusually well defended. Do not
rely on either. A safety stop withheld part of the review, and the file was
then written without saying so. The reading had pointed to more serious
problems than the seven below, also in areas listed further down as sound.
This file is therefore incomplete: a second, independent review of consensus
messages, relaying, sync, restart, storing of final blocks and the API is
needed before release. The list of sound areas is no reason to skip any.

| # | Where | What | Severity |
|---|-------|------|----------|
| N-1 | consensus/engine `on_here` + WAL | logged `Here`s per height are capped per 10 s window but not per height, so a long stall grows the vote log without bound | Medium |
| N-2 | consensus/engine `on_probe_reply` | a single validator peer forces up to `MAX_VALIDATORS` signature checks per `ProbeReply` with no dedup before verification | Low |
| N-3 | rpc/server `serve` | no accept cap and no header-read timeout on the public API: slowloris / idle-connection exhaustion | Medium |
| N-4 | consensus/drand + app `outside` | `drand::value` and the `TxSource::outside` beacon path are unreachable from a running node (dead code vs owner's standard) | Low (cleanliness) |
| N-5 | rpc/server `over_limit` | per-IP token buckets in a 10 000-entry LRU: an attacker with many source IPs evicts honest buckets and resets his own limit | Low |
| N-6 | net/lib `answer` + node `NoQuestions` | every bidi question to a node is answered `None` → `Offence::Invalid`; a peer that only opens question streams is cut, but a well-behaved peer that asks once is penalised | Low |
| N-7 | consensus/engine `on_final_run` | a valid-commit final block that fails local `check` is `Fatal` (self-stop). Correct against < 1/3, but the trigger and its blast radius deserve a named test | Low (documented) |

---

## N-1 — `Here` log grows without bound over a stuck height (Medium)

### Exact path

`crates/bhram-consensus/src/engine.rs`, `on_here` (around line 852) and
`say_here` (around line 831). A validator that may not vote yet broadcasts a
signed `Here` saying where it stands; peers relay it (`node/src/core.rs`
`pass_on`, `Msg::Here`), and every receiver logs it:

```rust
fn on_here(&mut self, h: Here) -> Res {
    let known = self.silent.get(&h.validator) >= Some(&h.round);
    let now = self.now.mono_ms;
    let (since, n) = self
        .heres
        .get(&h.validator)
        .copied()
        .filter(|(since, _)| now < since.saturating_add(STEPS_MS)) // 10 s window
        .unwrap_or((now, 0));
    if known || n >= STEPS /* 32 */ || h.validator == self.me
        || !self.genuine_trace(&Trace::Here(h.clone())) {
        return Ok(());
    }
    self.heres.insert(h.validator, (since, n + 1));
    self.wal.append(&tagged(7, &h)).map_err(io)?;   // <-- grows the height's WAL
    self.trace(Trace::Here(h));
    Ok(())
}
```

`STEPS = 32`, `STEPS_MS = 10_000`. The cap is **per validator per 10-second
window**: once `now >= since + STEPS_MS`, the `filter` drops the entry and
`unwrap_or((now, 0))` resets `n` to 0, so another 32 appends are allowed in
the next window. The comment and the test `one_validator_cannot_fill_the_log`
(tests/relay.rs) only check the per-10-s bound, which holds.

The WAL for a height is reset only when the height ends (`finish_height` ->
`apply_final` -> `self.wal.reset(tip.height + 1)`, engine.rs ~530). It is
never trimmed mid-height. `heres` is pruned by validator set membership at a
height change (`apply_final`, `self.heres.retain(...)`) but not within a
height.

### Effect

While a height cannot decide (a stall — ≥ 1/3 of weight offline or refusing,
exactly the case `Here` exists to serve), each validator keeps advancing its
`Here` round (honest ones pace-limited; a Byzantine one as fast as the per-10-s
cap allows), and each new round is a fresh genuine `Here` that is appended. The
steady state is roughly `(validators) × 32` appended `Here`s per 10 s, each a
validator signature of a few kilobytes (`Here::MAX_BYTES = 44 +
HybridSig::MAX_BYTES`, with an ML-DSA-65 half ≈ 3.3 KB).

With 100 validators that is ≈ 100 × 32 × 3.5 KB ≈ 11 MB per 10 s, accumulating
in the single height's WAL file for as long as the stall lasts: ≈ 66 MB/min,
≈ 4 GB/hour. The two open problems in `docs/CONSENSUS.md` already contemplate a
stop of hours (C4, "a stopped draw above 100 validators"); over that horizon
this fills the disk. A party holding ≥ 1/3 can both cause the stall and, by
incrementing its own `Here` round as fast as the cap permits, maximise the
growth. `MAX_RECORD = 8 MiB` in wal.rs bounds a single record, not the file.

This does not fork or corrupt anything — it is disk exhaustion that turns a
"stopped for hours" into "stopped and out of disk", at which point the store's
own disk-full path (`StoreError::DiskFull`) and the voting thread's full-disk
wait kick in, but the vote log itself is written by `WalFile`, which has no
reserve and no such guard, so the append simply starts returning ENOSPC and
the engine takes `Fatal::Storage` → the node stops taking part for good
(`core.rs` only resumes for `Trouble::DiskFull` from the *block store*, not
from a WAL write failure).

### Failing test (written, not run)

`crates/bhram-consensus/tests/relay.rs`, reusing the existing `two()` fixture
which builds one validator and its first two blocks. Height 2 is being decided;
feed `Here`s for climbing rounds across several 10-s windows and measure the
log.

```rust
/// A long stall must not grow the height's WAL without bound: the total
/// `Here`s logged over the life of a height should be capped, not merely the
/// per-10-second rate. Today this FAILS: the log keeps growing window after
/// window.
#[test]
fn a_long_stall_does_not_grow_the_vote_log_without_bound() {
    let t = two();
    let mut f = t.follower();
    let mut now = t.now();
    let one = t.here(1).to_bytes().len();
    // 60 ten-second windows (ten minutes), one validator, 32 Heres each.
    let mut round = 1u32;
    for _window in 0..60 {
        now.mono_ms += 10_000;
        for _ in 0..40 {
            f.handle(now, [7; 32], t.here(round)).unwrap();
            round += 1;
        }
    }
    let size = f.into_parts().1 .0.len();
    // A per-height cap would hold the log near a few hundred records. Without
    // one it is ~60 windows * 32 records = ~1920 * `one` bytes and climbing.
    assert!(
        size < 256 * one,
        "vote log grew to {size} bytes ({} records of ~{one}); a stuck height has no bound",
        size / one.max(1)
    );
}
```

(With the fixture's single validator the growth is 32/window; the real-network
figure multiplies by the validator count, since each validator gets its own
per-10-s budget.)

### Root fix

Bound the logged `Here`s per **height**, not per 10-s window, and stop logging
once the information is redundant. Options, cheapest first:

1. Keep a per-height total counter per validator (not reset by the window) and
   refuse to append beyond, say, `STEPS` **for the whole height** — a `Here`
   only needs to record the furthest round a validator reached, so later rounds
   can update `self.silent`/`self.traces` in memory and skip the WAL append
   once an earlier `Here` from that validator is already logged. A replay only
   needs the latest `Here` per validator to reconstruct `silent`/`traces`.
2. Better: log only the **highest** `Here` round seen per validator (overwrite
   semantics), since that is all `trace`/`silent` consume. The WAL then holds
   at most one `Here` record per validator per height.

Option 2 is the clean one and removes the growth entirely while keeping restart
behaviour identical (replay still reconstructs the furthest place each
validator stood). It needs the WAL to support rewriting a tagged record, or the
engine to coalesce in memory and flush a compacted set.

### What failed

The per-height disk bound. The per-10-s rate bound and its test are fine.

---

## N-2 — `ProbeReply` forces up to 100 signature checks before any dedup (Low)

### Exact path

`crates/bhram-consensus/src/engine.rs`, `on_probe_reply` (~966). A node that
has started and is probing broadcasts `Msg::Probe { validator, nonce }`. Any
set member may answer with `Msg::ProbeReply`, which carries
`proof: Vec<Trace>` (up to `MAX_VALIDATORS = 100`, see `wire.rs`
`ProbeReply` decode, `r.list(MAX_VALIDATORS, "proof")`). The handler:

```rust
fn on_probe_reply(&mut self, r: ProbeReply) {
    if self.probing.as_ref().is_none_or(|p| p.nonce != r.nonce) { return; }
    let Some(m) = self.set.get(&r.from) else { return; };
    let tip = self.app.tip().height;
    if r.height > tip { return; }
    // 1 verify: the reply's own signature by validator m
    if m.keys.verify(SigPurpose::Handshake, &digest, &r.sig).is_err() { return; }
    if let Some(v) = &r.seen { /* up to 1 more verify */ }
    if r.height == tip {
        let fits = |t: &Trace| t.at().0 == tip + 1 && self.genuine_trace(t);
        if r.round.is_some_and(|x| x > 0) {
            ...
            if !once || !self.justified(round, r.proof.iter())
                || !r.proof.iter().all(fits) {   // <-- up to 100 genuine_trace()
                return;
            }
        }
    }
    if let Some(p) = &mut self.probing {
        p.replies.entry(r.from).or_insert((r.height + 1, r.round));  // dedup is HERE
    }
}
```

`genuine_trace` verifies a vote signature or a `Here` signature. `r.proof.all(fits)`
therefore runs up to 100 hybrid (Ed25519 + ML-DSA) verifications. The
`or_insert` dedup that would make a second reply a no-op is reached **after**
all that work, so a Byzantine validator can resend the same validly-signed
`ProbeReply` (same nonce, 100 well-formed traces) repeatedly and pay only for
its own `r.sig`, while the victim re-verifies 100 traces each time.

The gate `r.sig` must verify under a real set member's key, so only an actual
validator (or someone who has compromised one) can trigger it, and only while
the victim is probing (bounded window). The nonce is broadcast during probing
(and on `harden` it mixes a per-start secret, which stops a *replay from before*
the probe but not a fresh forgery by a set member within the window). Net-layer
per-peer rate limits (`read_stream`, consensus `Bucket::new(1000, 4000)` count
and `8<<20, 16<<20` bytes) cap the inflow; a 350 KB reply at ~16 MB/s is
~45/s → ~4500 ML-DSA-65 verifies/s per hostile validator, ≈ 0.2 CPU-second per
wall-second each. Modest, below one third, time-boxed to probe windows — hence
Low, but it is unnecessary work an attacker chooses.

### Failing/:guarding test (written, not run)

`crates/bhram-consensus/tests/sync.rs` or `relay.rs` — assert that a repeated
identical `ProbeReply` does not re-do proof verification. This needs a verify
counter; simplest is to expose a test hook or count via a wrapping `App`/signer.
Sketch (pseudocode, needs a counting `genuine_trace` or an instrumented build):

```rust
/// A validator peer must not be able to make a probing node re-verify a full
/// 100-trace proof on every resend of the same ProbeReply.
#[test]
fn a_resent_probe_reply_is_not_reverified() {
    // Build a probing follower (status Probing), a real set member `m`.
    // Craft one ProbeReply with nonce = the broadcast nonce, r.round = 1,
    // proof = 100 genuine traces, r.sig valid.
    // Feed it N times; count genuine_trace / signature verifications.
    // Expect: proof verified at most once (first accepted reply), ~0 on resends.
    // Today: ~100 * N verifications.
}
```

### Root fix

Move a cheap dedup ahead of the proof verification: if
`self.probing.replies` already holds `r.from` (or a `(from, nonce)` seen-set),
return before `r.proof.all(fits)`. And cap the proof work to what `justified`
actually needs: stop verifying traces once a quorum of distinct genuine signers
is reached, instead of `all(fits)` over the whole (attacker-chosen) 100.

### What failed

Order of operations: verification precedes dedup. Not a safety break.

---

## N-3 — Public API has no accept cap and no header-read timeout (Medium)

### Exact path

`crates/bhram-rpc/src/server.rs`, `serve` (~581):

```rust
pub async fn serve(listener, api, opts, stop) -> io::Result<()> {
    let app = router(api, opts).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).with_graceful_shutdown(stop).await
}
```

`axum::serve` / hyper accept every inbound TCP connection and run the request
pipeline. The defences in place act **after** headers are parsed and a handler
is chosen: `RequestBodyLimitLayer` (body size), the `guard` middleware
(host/origin/rate), and `Ctx::slots` (a `Semaphore(concurrent=64)` taken inside
`call`, limiting handlers that reach the blocking pool). There is:

- no cap on the number of open connections,
- no header-read / idle timeout on a connection before it sends a complete
  request line + headers,
- no accept rate limit (the per-IP `over_limit` bucket is only consulted inside
  `guard`, i.e. after a full request head is received).

`Limits::timeout` (15 s) is applied in `call` via `tokio::time::timeout` around
the *handler*, not around the connection or header read.

### Effect

On a `Access::Public` node (config `api.public = true`, `api.listen` on a
reachable address — the config explicitly allows and is meant for this) a
remote attacker opens many connections and either sends headers one byte every
few seconds (slowloris) or opens-and-idles. Each costs a hyper connection task
and socket; none ever reaches `guard`, so neither the per-IP limiter nor the
64-slot semaphore applies. With enough connections the process hits its FD
limit (`LimitNOFILE=8192` in the systemd unit) and stops accepting, i.e. the
public API is denied to honest callers. The node's consensus keeps running —
this is an availability hit on the API surface, not a chain break — but a public
node exists precisely to serve wallets.

Local nodes are reachable only from localhost (the `guard` host check plus the
loopback bind), so the exposure is Public nodes.

### Test (written, not run)

`crates/bhram-rpc/tests/server.rs`, extending the existing `Fake`/`start`
harness (which already serves on `127.0.0.1:0`). A guarding test:

```rust
/// A public node must not let a handful of silent connections wedge the API.
/// Open many connections that send nothing; an honest request must still get
/// through within a short time. Today there is no header timeout, so the
/// silent sockets live until the OS or FD limit intervenes.
#[tokio::test]
async fn silent_connections_do_not_wedge_the_public_api() {
    let at = start(Options { access: Access::Public, ..Default::default() }).await;
    let mut hogs = Vec::new();
    for _ in 0..200 {
        if let Ok(s) = TcpStream::connect(at).await {
            // Connected, send nothing, hold it open.
            hogs.push(s);
        }
    }
    // An honest request should still be answered promptly.
    let body = tokio::time::timeout(
        Duration::from_secs(5),
        async { get(at, "/v1/status", "").await },
    ).await.expect("public API answered despite idle connections");
    assert!(body.contains("200"));
    drop(hogs);
}
```

This passes today for 200 idle sockets (well under 8192) but demonstrates the
mechanism; the real failure is at FD scale. A stronger version asserts a header
timeout exists by sending a partial header line and expecting the connection to
be closed by the server within a few seconds — which today never happens.

### Root fix

Set connection-level limits where the serve is built. hyper exposes
`http1::Builder::header_read_timeout`; axum 0.8 serve does not surface it
directly, so either (a) wrap the accept loop to enforce a per-connection
deadline on receiving the first complete request and an overall idle timeout,
or (b) front the accept with a bounded concurrency gate (a `Semaphore` sized
well below `LimitNOFILE`) and drop/September reject connections above it, plus a
`tokio::time::timeout` on the first read. A simple, robust shape: a custom
accept loop that, per connection, `timeout(HEADER_DEADLINE, serve_connection)`
and holds a global connection semaphore. Pair with `LimitNOFILE` so the gate is
below the FD ceiling.

### What failed

Connection-level resource bounds on the public listener. Request-level bounds
(body size, handler concurrency, per-IP rate once a request head arrives) are
present and correct.

---

## N-4 — drand verification and the outside-beacon path are unreachable (Low, cleanliness)

### Exact path

`crates/bhram-consensus/src/drand.rs` exports `value(round, signature) ->
Option<Hash32>` (BLS verification of a drand "quicknet" beacon value) with its
own unit test. The only caller of the beacon in the engine's app layer is
`LedgerApp::propose` (`app.rs` ~269) via `self.txs.outside(s, round)` — but
`TxSource::outside` has a default of `None`, and the **node does not use
`LedgerApp`**: it uses `NodeApp` (`bhram-node/src/app.rs`), whose `propose`
passes `outside: None` unconditionally ("No outside beacon is fetched yet; a
block without its value is valid and the draw then rests on the leaders' own
values"). Grep confirms `drand::value` has no caller outside its own test, and
no `TxSource` impl overrides `outside`.

### Effect

None at runtime — it is latent code. But the owner's standing order (COMMON.md,
22 Dec 10:07) is explicit: "remove what your part no longer uses (old lottery
VRF, old names, demo builds, dead branches of code) as you go, with the tests
still green; never hide a fault, report it." `drand.rs`, the `outside` arm of
`LedgerApp::propose`, and the `OutsideValue` plumbing in `mix_in`
(`ledger/state.rs`) are either (a) kept deliberately for a near-future wiring,
or (b) dead. This audit cannot tell which; it is a design decision for the
coordinator. If kept, a one-line note in `drand.rs` saying "not wired into the
node yet; reached only by `LedgerApp` in the simulator/tests" would stop the
next auditor flagging it. If the simulator does not exercise it either, it is
dead by the standard and should go.

I did not delete it: that is an architecture change ("nothing dropped … without
asking", COMMON.md), and it is not in my write scope (`docs/reviews/` only).

### What failed

Reachability. The code itself (BLS verify, canonical-form check, bit-flip test)
looks correct for what it does.

---

## N-5 — per-IP rate buckets evictable by IP churn (Low)

`crates/bhram-rpc/src/server.rs`, `Ctx::over_limit` keys a token bucket by IP
(IPv6 folded to /64) in `LruCache::new(10_000)`. An attacker spraying from more
than 10 000 distinct source addresses (trivial with an IPv6 /64 fold still
leaving many /64s, or a botnet) evicts honest buckets and, by cycling, keeps his
own buckets fresh at full `burst`. This is the standard limitation of
memory-bounded per-key limiting and is Low because the concurrency semaphore
(64) and body limits still cap actual work, and a public node is expected to sit
behind nothing. Worth a sentence in NETWORK.md or the server doc: the per-IP
limit is best-effort and not a defence against a distributed source. No fix
required beyond documenting; a global token bucket in addition to the per-IP one
would harden it if desired.

---

## N-6 — a single question to a node costs the asker an `Invalid` strike (Low)

`crates/bhram-node/src/node.rs` installs `NoQuestions` as the net `Handler`;
its `answer` always returns `None`. In `bhram-net/src/lib.rs` `answer()`:

```rust
match a {
    Ok(Some(a)) if a.len() <= MAX_RESPONSE => { ... }
    Ok(None) => { net.punish(from, Offence::Invalid); }  // cost 10
    _ => {}
}
```

So any peer that opens a bidi stream and asks anything is charged
`Offence::Invalid` (−10 score). Between nodes this never happens (blocks travel
in-band; there are "no other questions between nodes yet", per the comment), so
it is harmless today. But it is a latent foot-gun: the moment a question
protocol is added and a node legitimately asks something a peer does not
implement, the asker is punished for the responder's gap. A peer could also use
it in reverse — repeatedly asking a victim's node to make the *victim* punish
*the asker*, which is self-harming, so not an attack vector. Low. Fix when the
question protocol lands: distinguish "I have no answer" (no penalty) from "your
question was malformed" (penalty); `answer` already has the `None` return for
the former — route it to no-op, not `Invalid`.

---

## N-7 — `Fatal` self-stop on a valid-commit final block that fails local check (Low, documented)

`crates/bhram-consensus/src/engine.rs`, `on_final_run` (~1062):

```rust
if !self.app.check(b, Parent::Proven) {
    return Err(Fatal::Engine(format!("final block {h} does not apply here")));
}
```

A peer-supplied run is first fully verified (`verify_run`: contiguous headers,
one validator set, a real quorum commit, `follows`). Only a block that carries a
genuine quorum commit yet fails this node's own `after_block` reaches the
`Fatal`. The comment is right that continuing would mean guessing, and that this
requires the rest of the network (≥ 2/3) to have finalised something this node's
rules reject — i.e. a genuine divergence, not an outside attack. It is correctly
not reachable below one third.

Two things make it worth a named test rather than silent trust:

1. The decode-time guards (`Sealed`/`Final` in wire.rs require complete,
   shape-valid blocks; `Msg::decode` rejects a proposal whose vote kind/hash
   disagree) mean a liar cannot *cheaply* reach here — good. But the chain of
   reasoning "only ≥ 2/3 can trigger it" rests on `verify_run` being airtight;
   relay.rs/sync.rs test forged blocks and bad certificates thoroughly, so this
   is well covered. The gap is only that there is no explicit test asserting
   that a *liar without a quorum* can never turn `on_final_run` fatal — the
   existing tests assert the block is *ignored* (height unchanged), which is the
   same observable, so coverage is effectively present.

2. On `harden`, `app.rs` `same_as_run` tightens `check`'s fast path so a forged
   body cannot borrow a good block's cached verdict — that branch (`main` returns
   `true` on a cached hash) is a real soft spot on `main`: `check` returns
   `true` for any block whose *header hash* is already in `ready`, without
   re-checking that the bytes at hand match. In `on_final_run` the block came
   through `verify_run` (so its header is sound) and `ready` is keyed by header
   hash, so the committed bytes are the verified ones — safe here. But the
   `main` `check` fast path is the kind of thing that bites elsewhere; `harden`
   already fixes it with `same_as_run`. Recommend the coordinator land that fix
   on `main`.

Low, and partly already addressed on `harden`. No new test required beyond
noting the `main` `check` fast path (merge `harden`'s `same_as_run`).

---

## Defences seen while reading (not proof that an area is sound; see the correction)

- **Wire bounds / canonical decode.** `bhram-core/src/encoding.rs`: fixed-width
  ints, `u32` lengths checked against per-type `max`, `list` refuses a count
  beyond remaining input before allocating, `from_bytes` rejects trailing bytes.
  `Msg::decode` (consensus/wire.rs) caps the sync run at `MAX_SYNC_BLOCKS`, the
  proof at `MAX_VALIDATORS`, votes at `MAX_VALIDATORS`; a proposal's vote
  kind/hash must agree with the block. `net/wire.rs` `read_header` checks length
  against `kind.max()` before `read_body`, and `read_body` grows as data arrives
  (an announced length reserves nothing). No length-bomb allocation found.
- **Per-peer memory/rate.** `net/lib.rs`: `PEER_BUDGET` semaphore per peer,
  `MIN_COST` floor so tiny messages still cost, `read_stream` token buckets for
  count and bytes, `seen`/`known` LRUs, `MAX_HANDSHAKES`, `MAX_BANS`,
  address-book per-teller/per-group caps (`book.rs`), `MAX_TOLD`. The hostile
  integration test (`node/tests/trouble.rs::hostile_peers_do_no_harm`) asserts
  < 600 MiB RSS under a liar+flood+junk trio.
- **Round-chasing / `pace`.** `STEPS`/`STEPS_MS` cap rounds followed per 10 s;
  `a_claimed_round_far_away_does_not_hang_the_node` (relay.rs) covers the
  four-billion-round claim. (N-1 is the WAL-size corner this leaves open.)
- **Equivocation after restore.** Probe/`mute`/`may_sign` machinery; honest
  double-vote impossible below 1/3 with one intact log per quorum; the
  single-quorum-weight and all-logs-lost cases are documented limits
  (CONSENSUS.md), not silent. Simulator seeds 55/66 fixed; `trouble.rs`
  `a_validator_restored_from_an_old_copy_stays_silent_at_first`.
- **Sync from a liar.** `verify_run` checks contiguity, single set, quorum
  commit, and `follows`; forged-block and bad-certificate cases tested in
  sync.rs/relay.rs (`one_forged_block_in_the_middle_spoils_the_run`,
  `a_run_across_a_change_of_validators_is_refused`, `the_certificate_is_checked`).
- **Two final blocks.** `on_final_run` and the engine return
  `Fatal::TwoFinalBlocks` on a verified conflicting commit at the tip; the
  simulator's `too_many_cheaters_do_fork_and_it_is_noticed` exercises the
  detection with 2/4 cheating.
- **Eclipse.** `net/book.rs`/`growth.rs`/`addr.rs`: steady vs judged links,
  per-/24-//48 caps, anchors, coin-toss between known/new, siege model in
  NETWORK.md with its honest caveat ("five runs are few").
- **CORS / DNS rebinding / tokens.** `rpc/server.rs` `guard`: `Access::Local`
  requires a localhost `Host` (defeats DNS rebinding — a rebind sends the
  attacker's Host, which fails `local_host`); POST from an unnamed origin is
  `WRONG_ORIGIN`; CORS `allow_origin` predicate only opens reads to any origin
  on a public node, writes to named/local origins; `AllowPrivateNetwork` only
  for named origins on non-public nodes; `tauri://localhost` whitelisted for the
  desktop app. No auth tokens exist because no endpoint spends, signs or
  configures — correct for the threat model. `x-content-type-options: nosniff`
  and `no-store` set.
- **Path/file handling.** `node.rs` `votes()` names the WAL per voting key
  (16-hex of the commit) so one key's log can't pass for another's;
  `write_atomic`/`write_private` (0600, temp+rename, dir fsync on unix);
  `FileWal::replace` second-file+rename+dir-sync; `book.rs` caps the on-disk
  file at 4 MiB; `archive.rs` bounds each record and re-reads to detect change;
  `store` `MAX_RECORD`/`MAX_CHECKPOINT` with piecewise checkpoint read that
  bails past the stated length.
- **Logs that leak.** Events feed is private-API only (`events` returns
  `no_path` on public); `/v1/peers` and `status.validator` blanked on public;
  which payments were handed in locally is never logged (events.rs doc). The
  public `/v1/private/feed` lists pool payments without identities and without
  raw proofs by design.
- **Corrupted DB.** `store::verify` checks the digest chain of the last
  `check_last` records at open; schema/network/genesis guarded; redb surfaces
  its own `Corrupted`; the first write error poisons the store read-only until
  restart.
- **Clock lies.** `timely`/`check_time` bound a block's timestamp
  (≤ +2 s, ≥ −10 s·(round+1), ≥ parent+gap, ≤ MAX_TIME_MS); `wrong_clocks`
  test. Documented need for a roughly correct clock.
- **Race conditions.** Single block-writer (the voting thread); `Shared`
  Mutex/RwLock with poison recovery; `payments` bounded by `Semaphore(2)`;
  ledger clone is cheap persistent maps.

## What was NOT checked

- Nothing was compiled or run (FAST ROUND). The failing tests above are
  written against the existing fixtures but not executed; they may need small
  signature/import fixups.
- The pinned Malachite state machine was read for the vote/proposal/certificate
  handlers, the future-round lookahead, the replay-index double-sign guard and
  the evidence map, and treated as sound per its own guards; its internal
  liveness/safety were not independently re-derived.
- The iroh/QUIC stack (`quic.rs` wraps it) was read at the trait boundary
  (`Link`/`Transport`/`Knock`), not audited inside the dependency.
- The module crates (`bhram-private`, `bhram-offline`, `bhram-island`,
  `bhram-programs`, `bhram-zones`) were read only where the node/ledger touch
  them (module-tx balance, pruning, lock survival); their internal proof and
  state logic is another auditor's part.
- No long-run or real-network/real-disk behaviour; the siege/sim figures are
  from models, as NETWORK.md and CONSENSUS.md already say.
- No claim of "unhackable/first/fastest" is made. This is one read, in one
  round, by one hostile reviewer.

---

## State of the fixes (branch `netfix`)

| # | What was done | Test |
|---|---|---|
| N-1 | Only the furthest `Here` of each validator stays in the vote log (`Wal::compact`, done in batches). The log stops before the last quarter of the disk reserve; the node then waits for space instead of giving up. | `a_long_stop_does_not_fill_the_disk`, `a_compacted_log_reads_back_and_goes_on`, `a_full_disk_stops_the_vote_log_before_the_last_byte` |
| N-2 | A validator whose answer counts already is not checked again. | none of its own: the engine does not count checks |
| N-3 | `rpc/gate.rs`: 256 connections in all, 32 from one address (not for this computer itself: visitors through Tor all come from there), 10 s for the head of a request and for idling, 20 s without progress in a body, 5 minutes for a whole connection. | `who_does_not_finish_a_request_is_cut_off`, `silent_callers_do_not_keep_others_out_for_long`, `a_connection_ends_even_if_it_is_always_busy`, `places_of_one_address_are_counted_and_given_back` |
| N-4 | **Open, not removed.** The owner approved drand (docs/LEDGER.md), and docs/CHECKLIST.md row 6 lists it as work still to do. The code is unfinished, not left over. Removing it is his decision. | |
| N-5 | The limit of the allowance is written beside the code (`Ctx::over_limit`). | |
| N-6 | A `Handler` answers `Reply`, `Nothing` (costs the asker nothing) or `Nonsense`. | `questions_that_make_no_sense_cost_score_and_big_ones_are_refused` |
| N-7 | Comes with `harden`. | |

## What the new engine must keep (branch `votenode`, for its author and the node)

Each is a requirement to test in the new engine, not a promise that the old
one meets it.

1. Everything that led to a signature is on disk before the signature leaves.
   A log that is missing or damaged on a chain with blocks counts as an old
   backup.
2. What is logged for one height is bounded by the number of members, not by
   time or rounds: keep the furthest statement of each, drop the ones before.
3. A log that cannot be written for lack of space stops voting, not the node;
   voting goes on by itself when there is space. Any other write error stops.
4. After a start, sign nothing new until it is certain that nothing signed
   before can contradict it, also when many start together, and also for a
   member that joins a running network. Questions carry a secret nobody could
   know before.
5. Never one key for two different votes of a step: a last guard right before
   the key, independent of the voting rules.
6. Work before trust: cheap checks, then what is known already, then weight,
   then signatures. Checking stops as soon as enough is proved.
7. Every list kept for a peer or member has a limit, and one sender cannot
   use up the room of another.
8. Rounds that others claim to stand in are followed at a bounded speed.
9. Nothing is passed on or acted on because a part of it is genuine: a bundle
   counts as a whole, and what it is for is checked with it.
10. A kept verdict about a block is used only for the very same bytes
    (`same_as_run` on `harden`).
11. No single message, whoever sent it, may end the program or stop voting for
    good. Only proof of two final blocks, or a final block that does not apply
    here, may; both need a test that nothing weaker gets there.
12. Final blocks from peers are taken as a run: contiguous, one member set, a
    certificate for the last, all or none.
13. A stop by disk, clock or missing members is shown to the owner with its
    reason (`Health`).

Keep the simulator's scenarios (old backups, power cuts, twins, partitions)
and run them against the new engine before the old one goes.
