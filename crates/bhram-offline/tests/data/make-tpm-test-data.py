#!/usr/bin/env python3
"""Makes tpm-emulated.txt: statements of a TPM about NV indexes.

The structures and signatures come from swtpm, the reference TPM in
software, driven by tpm2-tools; the certificates from a root made here.
They have the shape of a real chip's but vouch for nothing. Needs swtpm,
tpm2-tools and openssl. Usage: make-tpm-test-data.py WORKDIR > tpm-emulated.txt
"""
import os, struct, subprocess, sys, time

os.chdir(sys.argv[1])
os.makedirs("state", exist_ok=True)
PORT = 23210
# What bhram-selfname asks for: `hardware::Subject::challenge` for genesis
# 01.., owner 02.., bond 03.., epoch 5, on network bhram-testnet-4.
BOND = "dfcb53fdc59d79d20cc3cbee22e74d00ff6e81ecc86bbf33b5f771814b2d9909"
env = dict(os.environ, TPM2TOOLS_TCTI=f"swtpm:host=127.0.0.1,port={PORT}")


def run(*a):
    subprocess.run(a, check=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def say(name, data):
    print(name, data.hex())


def read(p):
    return open(p, "rb").read()


chip = subprocess.Popen(["swtpm", "socket", "--tpm2", "--tpmstate", "dir=state", "--flags", "not-need-init,startup-clear",
                         "--server", f"type=tcp,port={PORT}", "--ctrl", f"type=tcp,port={PORT + 1}"])
try:
    time.sleep(1)
    restricted = "fixedtpm|fixedparent|sensitivedataorigin|userwithauth|restricted|sign|noda"
    for name, alg in [("rsa", "rsa2048:rsassa-sha256:null"), ("ecc", "ecc256:ecdsa-sha256:null")]:
        run("tpm2_createprimary", "-C", "o", "-G", alg, "-g", "sha256", "-a", restricted, "-c", name + ".ctx")
        run("tpm2_readpublic", "-c", name + ".ctx", "-f", "pem", "-o", name + ".pub")
        run("tpm2_flushcontext", "-t")
    BASE = 0x00060006  # owner and auth, read and write
    bits = {"plain": 0, "orderly": 1 << 26, "stclear": 1 << 27}
    names = {"plain": "", "orderly": "|orderly", "stclear": "|clear_stclear"}
    rows = [("good", "plain", 32, "rsa"), ("good-ecc", "plain", 32, "ecc"), ("orderly", "orderly", 32, "rsa"),
            ("stclear", "stclear", 32, "rsa"), ("short", "plain", 16, "rsa"), ("counter", "counter", 8, "rsa"),
            ("other-challenge", "plain", 32, "rsa"), ("bond", "plain", 32, "ecc")]
    for i, (row, kind, size, ak) in enumerate(rows):
        index = 0x01500100 + i
        extra = "|nt=1" if kind == "counter" else names[kind]
        run("tpm2_nvdefine", hex(index), "-C", "o", "-s", str(size), "-g", "sha256",
            "-a", "ownerread|ownerwrite|authread|authwrite" + extra)
        if kind == "counter":
            run("tpm2_nvincrement", hex(index), "-C", "o")
        else:
            open("w", "wb").write(bytes([0x5A]) * size)
            run("tpm2_nvwrite", hex(index), "-C", "o", "-i", "w")
        q = {"other-challenge": "12" * 32, "bond": BOND}.get(row, "11" * 32)
        run("tpm2_nvcertify", "-C", ak + ".ctx", "-c", "o", "-g", "sha256", "-s", "rsassa" if ak == "rsa" else "ecdsa",
            "-f", "tss", "-o", row + ".sig", "--attestation", row + ".att", "--size", str(size), "-q", q, hex(index))
        run("tpm2_flushcontext", "-t")
        attributes = BASE | bits.get(kind, 0x10) | 1 << 29
        say(row + ".index", struct.pack(">IHIHH", index, 0x000B, attributes, 0, size))
        say(row + ".attest", read(row + ".att"))
        say(row + ".signature", read(row + ".sig"))
finally:
    chip.terminate()

open("ca.ext", "w").write("basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n")
run("openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "ca.key")
run("openssl", "req", "-new", "-x509", "-key", "ca.key", "-subj", "/CN=Test TPM root", "-days", "36500", "-sha256", "-out", "ca.pem",
    "-addext", "keyUsage=critical,keyCertSign")
run("openssl", "x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der")
say("root", read("ca.der"))
run("openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes", "-keyout", "x.key", "-subj", "/", "-out", "x.csr")
for name, ak, maker, use in [("ak-rsa", "rsa", b"INTC", True), ("ak-ecc", "ecc", b"INTC", True),
                             ("ak-virtual", "rsa", b"MSFT", True), ("ak-no-use", "rsa", b"INTC", False)]:
    open("ak.ext", "w").write(
        ("extendedKeyUsage=2.23.133.8.3\n" if use else "") +
        "basicConstraints=critical,CA:FALSE\nsubjectAltName=critical,dirName:who\n[who]\n"
        f"x.2.23.133.2.1=id:{maker.hex().upper()}\n")
    run("openssl", "x509", "-req", "-in", "x.csr", "-force_pubkey", ak + ".pub", "-CA", "ca.pem", "-CAkey", "ca.key",
        "-set_serial", "0x" + os.urandom(8).hex(), "-days", "36500", "-sha256", "-extfile", "ak.ext", "-out", "ak.pem")
    run("openssl", "x509", "-in", "ak.pem", "-outform", "DER", "-out", "ak.der")
    say(name, read("ak.der"))
