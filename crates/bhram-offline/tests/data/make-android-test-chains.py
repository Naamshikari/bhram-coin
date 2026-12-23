#!/usr/bin/env python3
"""Makes android-made-up.txt: attestation chains under a root made here.

They have the shape of real ones but are not from any phone. Needs
openssl. Usage: make-android-test-chains.py WORKDIR > android-made-up.txt
"""
import os, subprocess, sys

os.chdir(sys.argv[1])


def ln(n):
    if n < 128:
        return bytes([n])
    b = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([128 + len(b)]) + b


def tlv(t, v):
    return (t if isinstance(t, bytes) else bytes([t])) + ln(len(v)) + v


def num(n, t=2):
    b = n.to_bytes(n.bit_length() // 8 + 1, "big")
    return tlv(t, b)


def ctx(n, v):
    if n < 31:
        t = bytes([0xA0 + n])
    else:
        t = bytes([0xBF, 0x80 | n >> 7, n & 127])
    return tlv(t, v)


def octets(b):
    return tlv(4, b)


seq = lambda *p: tlv(0x30, b"".join(p))
sett = lambda *p: tlv(0x31, b"".join(p))


def description(level=1, key_level=2, locked=True, state=0, purposes=(2,), origin=0,
                package=b"org.bhram.wallet", version=5, signer=b"\x22" * 32,
                patch=202611, challenge=b"\x11" * 32, uses=None, soft_uses=None):
    app = seq(sett(seq(octets(package), num(version))), sett(octets(signer)))
    limit = lambda n: b"" if n is None else ctx(405, num(n))
    sw = seq(limit(soft_uses), ctx(701, num(1790000000000)), ctx(709, octets(app)))
    boot = seq(octets(b"\x33" * 32), tlv(1, b"\xff" if locked else b"\0"), num(state, 10), octets(b"\x44" * 32))
    hw = seq(ctx(1, sett(*[num(p) for p in purposes])), ctx(2, num(3)), ctx(3, num(256)),
             ctx(5, sett(num(4))), ctx(10, num(1)), limit(uses), ctx(503, tlv(5, b"")), ctx(702, num(origin)),
             ctx(704, boot), ctx(705, num(160000)), ctx(706, num(patch)))
    return seq(num(400), num(level, 10), num(400), num(key_level, 10), octets(challenge), octets(b""), sw, hw)


def run(*a):
    subprocess.run(["openssl", *a], check=True, stderr=subprocess.DEVNULL)


def cert(name, subject, issuer, ext, curve):
    run("ecparam", "-name", curve, "-genkey", "-noout", "-out", name + ".key")
    run("req", "-new", "-key", name + ".key", "-subj", subject, "-out", name + ".csr")
    open(name + ".ext", "w").write(ext)
    how = ["-signkey", name + ".key"] if issuer is None else ["-CA", issuer + ".pem", "-CAkey", issuer + ".key"]
    run("x509", "-req", "-in", name + ".csr", *how, "-set_serial", "0x" + os.urandom(8).hex(), "-days", "36500",
        "-sha384" if curve == "secp384r1" else "-sha256", "-extfile", name + ".ext", "-out", name + ".pem")
    run("x509", "-in", name + ".pem", "-outform", "DER", "-out", name + ".der")
    return open(name + ".der", "rb").read().hex()


CA = "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n"
OID = "1.3.6.1.4.1.11129.2.1.17=DER:"
print("root", cert("root", "/CN=Test root", None, CA, "secp384r1"))
print("mid", cert("mid", "/CN=Test intermediate", "root", CA, "prime256v1"))
print("notca", cert("notca", "/CN=Not a CA", "root", "basicConstraints=critical,CA:FALSE\n", "prime256v1"))
leaf = lambda name, by="mid", **k: print(name, cert(name, "/CN=Android Keystore Key", by, "keyUsage=digitalSignature\n" + OID + description(**k).hex() + "\n", "prime256v1"))
leaf("good")
leaf("one-use", uses=1)
leaf("two-uses", uses=2)
leaf("one-use-in-software", soft_uses=1)
leaf("software", key_level=0)
leaf("software-attested", level=0)
leaf("unlocked", locked=False)
leaf("yellow", state=1)
leaf("imported", origin=2)
leaf("decrypts-too", purposes=(1, 2))
leaf("other-app", package=b"org.evil.wallet")
leaf("repackaged", signer=b"\x23" * 32)
leaf("old-version", version=4)
leaf("old-patch", patch=202401)
leaf("other-challenge", challenge=b"\x12" * 32)
leaf("by-notca", by="notca")
# A key attested by a phone, abused to sign for another key.
leaf("extended", by="good")
