"""Drives the Rust wallet through generated bindings, from a language that is
not Rust. Kotlin and Swift use the same generator and the same calls.
Run by ./check.sh"""
import sys, time, unittest
sys.path.insert(0, sys.argv.pop(1))
import bhram_phone as b

GENESIS = "11" * 32
CODE = "4071958263"
WORDS = ("abandon " * 23 + "art").strip()


class Store(b.DeviceStore):
    def __init__(self): self.data, self.broken = {}, False
    def load(self, slot):
        if self.broken: raise b.DeviceError.Failed("phone is locked")
        return self.data.get(slot)
    def swap(self, slot, expect, new):
        now = self.data.get(slot)
        if expect.is_nothing() and now is not None: return False
        if expect.is_digest() and (now is None or b.sha3_256(now) != expect.sha3_256): return False
        self.data[slot] = new
        return True


class Offline(b.NodeLink):
    def get(self, path): raise b.DeviceError.Failed("no signal")
    def post(self, path, json): raise RuntimeError("a bug in the app")


def wallet(store): return b.PhoneWallet(store, Offline(), GENESIS)


class Proof(unittest.TestCase):
    def code(self, want, call, *args):
        with self.assertRaises(b.PhoneError.Wallet) as e: call(*args)
        self.assertEqual(e.exception.code, want)
        return e.exception.text

    def test_create_restart_unlock_and_words(self):
        s = Store(); w = wallet(s)
        self.assertEqual(w.presence(), b.PhonePresence.NONE)
        address = w.create(CODE).address
        self.assertTrue(address.startswith("bhr1"))
        words = w.reveal(CODE)
        self.assertEqual(len(words.split()), 24)
        saved = s.data[b.StoreSlot.WALLET]
        self.assertIn(b"argon2id", saved.lower())
        for secret in (CODE, words.split()[0] + " " + words.split()[1]):
            self.assertNotIn(secret.encode(), saved)
        again = wallet(s)
        self.assertEqual(again.presence(), b.PhonePresence.LOCKED)
        self.code("LOCKED", again.reveal, CODE)
        self.assertEqual(again.unlock(CODE).address, address)
        self.code("WALLET_EXISTS", again.create, CODE)
        self.assertEqual(wallet(Store()).restore(CODE, words).address, address)

    def test_delay_survives_restart(self):
        s = Store(); address = wallet(s).create(CODE).address
        for _ in range(3): self.code("WRONG_PASSWORD", wallet(s).unlock, "9999999999")
        # Even the right code has to wait, also in a freshly started app.
        self.assertIn("seconds", self.code("TRY_LATER", wallet(s).unlock, CODE))
        time.sleep(5.1)
        self.code("WRONG_PASSWORD", wallet(s).unlock, "9999999999")
        self.assertRegex(self.code("TRY_LATER", wallet(s).unlock, CODE), r"\b(9|10) seconds")
        time.sleep(10.1)
        self.assertEqual(wallet(s).unlock(CODE).address, address)

    def test_weak_codes_are_refused(self):
        for bad in ("123456", "99999", "1234567890", "9876543210", "1111111111", "1212121212", "123123123123", "abc", "password2026"):
            with self.assertRaises(b.PhoneError.WeakPasscode, msg=bad): wallet(Store()).create(bad)
        s = Store(); w = wallet(s); w.create(CODE)
        with self.assertRaises(b.PhoneError.WeakPasscode): w.change_passcode(CODE, "123456")
        w.change_passcode(CODE, "river lamp tuesday")
        self.code("WRONG_PASSWORD", wallet(s).unlock, CODE)
        wallet(s).unlock("river lamp tuesday")

    def test_device_and_network_failures_are_errors_not_crashes(self):
        s = Store(); w = wallet(s); w.create(CODE)
        self.code("OFFLINE", w.sync)
        s.broken = True
        self.assertIn("phone is locked", self.code("STORAGE", wallet(s).unlock, CODE))
        self.code("BAD_WORDS", wallet(Store()).restore, CODE, WORDS.replace("art", "zoo"))

    def test_this_phones_offline_side_is_not_in_a_backup(self):
        s = Store(); w = wallet(s); w.create(CODE); w.offline()
        file = w.export_backup(CODE, "backup password")
        t = Store(); u = wallet(t)
        self.assertEqual(u.import_backup(file, "backup password", CODE), w.info().address)
        self.assertNotIn(b.StoreSlot.PHONE, t.data)
        # Another phone of the same person asks for another chip key.
        self.assertEqual(self.code("OFFLINE", u.chip_challenge), "Could not reach the node.")

    def test_split_backup(self):
        s = Store(); w = wallet(s); address = w.create(CODE).address
        parts = w.reveal_shares(CODE, 2, 3); self.assertEqual(len(parts), 3)
        self.assertEqual(wallet(Store()).restore_shares(CODE, [parts[2], parts[0]]).address, address)
        self.code("BAD_SHARES", wallet(Store()).restore_shares, CODE, [parts[1]])

    def test_requests_and_amounts(self):
        w = wallet(Store()); a = w.create(CODE).address
        link = w.write_request(b.MoneyRequest(to=a, private=False, amount=1_500_000, note="tea"))
        r = w.read_request(link); self.assertEqual((r.to, r.amount, r.note), (a, 1_500_000, "tea"))
        self.assertEqual(w.read_request(" " + a).to, a)
        self.code("BAD_ADDRESS", w.read_request, a[:-1] + ("q" if a[-1] != "q" else "p"))
        self.assertEqual((b.parse_amount("12.5"), b.format_amount(12_500_000)), (12_500_000, "12.5"))
        q = b.make_qr(link); self.assertEqual(len(q.dark), q.size ** 2)
        scan = b.CodeScanner(w)
        self.assertEqual(scan.read(link).request, r)
        self.assertTrue(scan.read("https://example.com").is_other())

    def test_a_long_private_address_in_moving_pictures(self):
        w = wallet(Store()); p = w.create(CODE).private_address
        self.assertGreater(len(p), 2000)
        # The pictures themselves are read by a real decoder in test_pictures.
        self.assertTrue(w.read_request(p).private)
        n = b.private_check_number(p); self.assertEqual(len(n.split()), 8); self.assertIn(n.replace(' ', ''), p)
        self.assertIsNone(b.private_check_number(p[:-1]))
        m = b.MovingCode(p)
        sizes = {m.next().size for _ in range(20)}
        self.assertLessEqual(max(sizes), 97)


# ---- against the real ledger: private pool and offline cash ----

import json, os, random, subprocess, threading, urllib.error, urllib.request


class Http(b.NodeLink):
    def __init__(self, base): self.base, self.up = base, True
    def ask(self, path, data=None):
        if not self.up: raise b.DeviceError.Failed("no signal")
        try:
            r = urllib.request.build_opener(urllib.request.ProxyHandler({})).open(urllib.request.Request(self.base + path, data), timeout=20)
            return b.NodeReply(status=r.status, body=r.read())
        except urllib.error.HTTPError as e: return b.NodeReply(status=e.code, body=e.read())
        except OSError as e: raise b.DeviceError.Failed(str(e))
    def get(self, path): return self.ask(path)
    def post(self, path, json): return self.ask(path, json.encode())


class Person:
    def __init__(self, base, genesis):
        self.store, self.link, self.w_genesis = Store(), Http(base), genesis
        self.w = b.PhoneWallet(self.store, self.link, genesis)
        self.address = self.w.create(CODE).address
        self.w.offline()
    def twin(self):
        """A thief's second phone: every byte of this one, opened again."""
        s = Store(); s.data = dict(self.store.data); link = Http(self.link.base); link.up = False
        w = b.PhoneWallet(s, link, self.w_genesis); w.unlock(CODE); w.offline(); return w
    def act(self, action):
        p = self.w.confirm(self.w.prepare(action).draft)
        end = time.time() + 90
        while time.time() < end:
            r = self.w.sync(); assert r.private_error is None and r.offline_error is None, r
            l = next((l for l in self.w.overview().lines if l.id == p.id), None)
            if l and l.state == b.PaymentState.FINAL: return l
            time.sleep(0.3)
        raise AssertionError(f"not final: {l}")


def carry(giver, taker, radios, rng, seconds=60):
    """Both phones pump packets over bad radios until both sides are quiet or
    a person has to decide. Returns the events of each."""
    events = ([], []); talks = (giver, taker); end = time.time() + seconds
    def until(done):
        while not done(events):
            if time.time() > end: raise AssertionError(f"stuck: {events}")
            for me in (0, 1):
                for mtu, lose in radios:
                    p = talks[me].next_packet(mtu)
                    if p is None: continue
                    assert len(p) <= mtu
                    if rng.randrange(100) < lose: continue
                    if rng.randrange(10) == 0: p = bytearray(p); p[rng.randrange(len(p))] ^= 1 << rng.randrange(8); p = bytes(p)
                    for _ in range(1 + (rng.randrange(6) == 0)): events[1 - me].extend(talks[1 - me].packet(p))
        return events
    return until


@unittest.skipUnless(os.environ.get("BHRAM_DEVNET"), "BHRAM_DEVNET is not set")
class RealLedger(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.net = subprocess.Popen([os.environ["BHRAM_DEVNET"]], stdout=subprocess.PIPE, text=True, env={**os.environ, "BHRAM_DEVNET_DAYS_AGO": "9"})
        cls.genesis, port = cls.net.stdout.readline().split(); cls.base = f"http://127.0.0.1:{port}"
    @classmethod
    def tearDownClass(cls): cls.net.kill(); cls.net.wait()

    def test_private_and_offline(self):
        A = b.WalletAction; coin = 1_000_000
        a, c = Person(self.base, self.genesis), Person(self.base, self.genesis)
        for _ in range(3): a.act(A.FAUCET(100 * coin))
        # In the past, so that the account is older than seven days today.
        a.act(A.OFFLINE_DEPOSIT(150 * coin)); a.act(A.OFFLINE_REGISTER(None))
        self.assertGreater(a.w.offline_account().can_make_from_ms, 0)

        # Private: in, across, and seen only by the two.
        self.assertEqual(a.act(A.PRIVATE_IN(40 * coin)).title, "Made private")
        self.assertEqual(a.w.overview().balance.private, 40 * coin)
        # Private money that just came in rests for a minute.
        def rest():
            a.link.post("/test/minutes", '{"count":2}')
            for p in (a, c): p.w.sync()
        rest()
        l = a.act(A.PRIVATE_SEND(c.w.info().private_address, 7 * coin, None))
        self.assertEqual((l.title, l.amount, l.private), ("Sent privately", "−7", True))
        c.w.sync(); o = c.w.overview()
        self.assertEqual((o.balance.private, o.lines[0].title, o.lines[0].amount), (7 * coin, "Received privately", "+7"))
        rest()
        self.assertEqual(c.act(A.PRIVATE_OUT(2 * coin, None)).title, "Made public")
        # The note and the history can come with two looks at the chain.
        for _ in range(20):
            if c.w.overview().balance.available: break
            time.sleep(0.5); c.w.sync()
        self.assertEqual(c.w.overview().balance.available, 2 * coin)

        # Offline: prepare online, then nobody has internet.
        a.link.post("/test/today", "{}")
        for p in (a, c): self.assertIsNone(p.w.sync().offline_error)
        acc = a.w.offline_account()
        self.assertEqual((acc.note_limit, acc.bond_times, acc.chip), (25 * coin, 5, False))
        a.act(A.OFFLINE_MAKE(20 * coin))
        for p in (a, c): p.link.up = False
        # Another note amount is refused before anything is said.
        for seed, radios in ((1, [(240, 80), (512, 60), (1400, 50), (452, 40)]), (2, [(452, 30)])):
            rng = random.Random(seed)
            taker, giver = b.Talk.ask(c.w, 20 * coin, b"their token"), b.Talk.pay(a.w, b"my token")
            until = carry(giver, taker, radios, rng)
            g, t = until(lambda e: all(any(x.is_measure() for x in s) for s in e))
            gm, tm = giver.meeting(), taker.meeting()
            self.assertEqual((gm.number, gm.amount), (tm.number, 20 * coin))
            # The giver sees the other phone's key, not its wallet.
            self.assertTrue(gm._with.startswith('bhr1')); self.assertNotIn(gm._with, (a.address, c.address))
            self.assertEqual((tm._with, len(tm.number), tm.warned), (a.address, 6, False))
            gx, tx = (next(x for x in s if x.is_measure()) for s in (g, t))
            self.assertEqual((gx.key, gx.token, gx.i_start), (tx.key, b"their token", True)); self.assertEqual(tx.token, b"my token")
            now = int(time.time() * 1000)
            def far(cm, double=True, key=b.RangingKey.OURS): return giver.how_far(b.RangingReport(key=key, double_sided=double, started_ms=now, ended_ms=now, samples_cm=[cm] * 20))
            self.assertEqual((far(40), far(900), far(40, False), far(40, True, b.RangingKey.UNKNOWN), giver.how_far(None)),
                (b.HowFar.NEAR, b.HowFar.FAR, b.HowFar.NOT_CHECKED, b.HowFar.NOT_CHECKED, b.HowFar.NOT_CHECKED))
            with self.assertRaises(b.PhoneError): giver.give()  # they have not said yes
            # Is there a second phone with this note? The giver's own stays
            # silent, a stranger's too, a copy of it gives itself away.
            q = taker.nearby_question(); self.assertEqual((len(q), giver.nearby_question()), (48, None))
            self.assertEqual((a.w.nearby_reply(q), c.w.nearby_reply(q), a.w.nearby_reply(b"junk")), (None, None, None))
            twin = a.twin(); r = twin.nearby_reply(q)
            self.assertFalse(taker.nearby_is_copy(r[:-1])); self.assertFalse(taker.meeting().warned)
            self.assertTrue(taker.nearby_is_copy(r)); self.assertTrue(taker.meeting().warned)
            if seed == 1:
                taker.decide(False); until(lambda e: any(x.is_refused() for x in e[0]))
                self.assertEqual(a.w.offline().notes[0].role, b.NoteRole.READY)
                giver.stop(); taker.stop()
        taker.decide(True); until(lambda e: any(x.is_agreed() for x in e[0]))
        giver.give()
        g, t = until(lambda e: any(x.is_delivered() for x in e[0]))
        got = next(x for x in t if x.is_received())
        self.assertEqual((got.amount, got.state), (20 * coin, b.PaymentState.BONDED))
        self.assertEqual(a.w.offline().notes[0].role, b.NoteRole.GIVEN)
        # The same note cannot be given again, not even to the next asker.
        d = Person(self.base, self.genesis); d.w.sync(); d.link.up = False
        again, other = b.Talk.pay(a.w, b""), b.Talk.ask(d.w, 20 * coin, b"")
        with self.assertRaises(b.PhoneError): carry(again, other, [(1400, 0)], rng)(lambda e: e[0])
        # Back online: it settles by itself.
        c.link.up = True; c.w.sync()
        self.assertEqual(c.w.settle_offline(False), b.Settled(sent=1, waiting=0)); self.assertEqual(c.w.settle_offline(False), b.Settled(sent=0, waiting=0))
        end = time.time() + 60
        while c.w.offline().notes[0].state != b.PaymentState.SETTLING:
            self.assertLess(time.time(), end); c.w.sync(); time.sleep(0.3)
        self.assertGreater(c.w.offline().notes[0].settles_ms, now)


if __name__ == "__main__": unittest.main(verbosity=2)
