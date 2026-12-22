"""Drives the Rust wallet through generated bindings, from a language that is
not Rust. Kotlin and Swift use the same generator and the same calls.
Run by ./check.sh"""
import sys, time, unittest
sys.path.insert(0, sys.argv.pop(1))
import bhram_phone_proof as b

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
        address = w.create(CODE)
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
        self.assertEqual(again.unlock(CODE), address)
        self.code("WALLET_EXISTS", again.create, CODE)
        self.assertEqual(wallet(Store()).restore(CODE, words), address)

    def test_delay_survives_restart(self):
        s = Store(); address = wallet(s).create(CODE)
        for _ in range(3): self.code("WRONG_PASSWORD", wallet(s).unlock, "9999999999")
        # Even the right code has to wait, also in a freshly started app.
        self.assertIn("seconds", self.code("TRY_LATER", wallet(s).unlock, CODE))
        time.sleep(5.1)
        self.code("WRONG_PASSWORD", wallet(s).unlock, "9999999999")
        self.assertRegex(self.code("TRY_LATER", wallet(s).unlock, CODE), r"\b(9|10) seconds")
        time.sleep(10.1)
        self.assertEqual(wallet(s).unlock(CODE), address)

    def test_weak_codes_are_refused(self):
        for bad in ("123456", "99999", "1234567890", "9876543210", "1111111111", "1212121212", "123123123123"):
            with self.assertRaises(b.PhoneError.WeakPasscode, msg=bad): wallet(Store()).create(bad)
        self.code("PASSWORD_TOO_SHORT", wallet(Store()).create, "abc")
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


if __name__ == "__main__": unittest.main(verbosity=2)
