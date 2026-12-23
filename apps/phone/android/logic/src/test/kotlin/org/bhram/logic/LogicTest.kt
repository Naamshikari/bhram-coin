package org.bhram.logic

import org.bhram.core.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.net.URI
import java.util.Random
import java.util.concurrent.*

private val GENESIS = System.getenv("BHRAM_GENESIS") ?: "11".repeat(32)
private const val CODE = "4071958263"
private const val COIN = 1_000_000uL

class MemoryStore : DeviceStore {
    val data = ConcurrentHashMap<StoreSlot, ByteArray>()
    override fun load(slot: StoreSlot): ByteArray? = data[slot]
    @Synchronized override fun swap(slot: StoreSlot, expect: StoreExpect, new: ByteArray): Boolean {
        val now = data[slot]
        val fits = when (expect) {
            is StoreExpect.Anything -> true
            is StoreExpect.Nothing -> now == null
            is StoreExpect.Digest -> now != null && sha3256(now).contentEquals(expect.sha3256)
        }
        if (fits) data[slot] = new
        return fits
    }
}

/** Two ends of a bad radio: loses, doubles, damages and delays packets. */
class BadLink(override val kind: RadioKind, override val mtu: Int, private val lose: Int, seed: Long) : Radio {
    lateinit var peer: BadLink
    private var listener: RadioListener? = null
    private val random = Random(seed)
    private val late = Executors.newSingleThreadScheduledExecutor { Thread(it).apply { isDaemon = true } }
    override fun open(asks: Boolean, listener: RadioListener) { this.listener = listener; listener.onState(kind, if (lose == 100) RadioState.Missing else RadioState.Ready) }
    override fun free() = true
    override fun send(packet: ByteArray) {
        assertTrue("${packet.size} > $mtu", packet.size <= mtu)
        if (random.nextInt(100) < lose) return
        val p = packet.copyOf(); if (random.nextInt(12) == 0) p[random.nextInt(p.size)] = random.nextInt().toByte()
        repeat(if (random.nextInt(5) == 0) 2 else 1) { late.schedule({ peer.listener?.onPacket(kind, p) }, random.nextInt(20).toLong(), TimeUnit.MILLISECONDS) }
    }
    override fun close() { listener = null; late.shutdown() }
    companion object { fun pair(kind: RadioKind, mtu: Int, lose: Int, seed: Long): Pair<BadLink, BadLink> { val a = BadLink(kind, mtu, lose, seed); val b = BadLink(kind, mtu, lose, seed + 1); a.peer = b; b.peer = a; return a to b } }
}
class FixedRanger(private val cm: Int) : Ranger {
    override fun token() = byteArrayOf(1, 2, 3)
    override fun measure(theirs: ByteArray, key: ByteArray, iStart: Boolean): RangingReport {
        assertArrayEquals(byteArrayOf(1, 2, 3), theirs); assertEquals(16, key.size)
        val t = System.currentTimeMillis().toULong()
        return RangingReport(RangingKey.OURS, true, t, t, List(20) { cm.toUInt() })
    }
}

/** Answers one request as a SOCKS5 proxy and as the node behind it. */
class OneProxy {
    private val door = java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())
    val port get() = door.localPort
    @Volatile var asked = ""
    private val work = Thread { door.accept().use { s ->
        val i = java.io.DataInputStream(s.getInputStream()); val o = s.getOutputStream()
        i.readByte(); i.skipBytes(i.readUnsignedByte()); o.write(byteArrayOf(5, 0))
        i.skipBytes(3)
        // Kind 3: the name itself, so nobody here was asked where it is.
        asked = if (i.readByte().toInt() == 3) String(ByteArray(i.readUnsignedByte()).also(i::readFully)) + ":" + i.readUnsignedShort() else "an address"
        o.write(byteArrayOf(5, 0, 0, 1, 0, 0, 0, 0, 0, 0))
        val r = i.bufferedReader(); while (r.readLine().orEmpty().isNotEmpty()) { }
        o.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi".toByteArray()); o.flush()
    } }.apply { isDaemon = true; start() }
    fun close() { door.close(); work.join(2_000) }
}

class LogicTest {
    @Test fun `a proxy is asked by name and nothing goes around it`() {
        val p = OneProxy(); val n = HttpNode().apply { address = "http://node.invalid:8645"; proxy = "127.0.0.1:${p.port}" }
        assertEquals("hi", String(n.get("/v1/status").body)); assertEquals("node.invalid:8645", p.asked)
        p.close()
        // The node can be reached openly now, the proxy cannot.
        java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress()).use { open ->
            n.address = "http://127.0.0.1:${open.localPort}"; open.soTimeout = 500
            assertThrows(DeviceException::class.java) { n.get("/v1/status") }
            assertThrows(java.net.SocketTimeoutException::class.java) { open.accept() }
        }
    }
    @Test fun `errors are words for a person`() {
        assertEquals("No node chosen", words(assertThrows(DeviceException::class.java) { HttpNode().get("/v1/status") }))
        assertTrue(words(IllegalStateException("x.y.Z")).startsWith("Something went wrong"))
        val w = PhoneWallet(MemoryStore(), HttpNode(), GENESIS)
        assertTrue(words(assertThrows(PhoneException::class.java) { w.create("123456") }).contains("10 digits"))
    }

    private class Person(url: String?) {
        val store = MemoryStore(); val node = HttpNode()
        val model = AppModel(PhoneWallet(store, node, GENESIS), node, { store.data.containsKey(StoreSlot.WALLET) }) { }
        init { model.start(url) }
        fun <T> ask(f: ((Result<T>) -> Unit) -> Unit): T { val q = LinkedBlockingQueue<Result<T>>(); f { q.put(it) }; return q.poll(90, TimeUnit.SECONDS)!!.getOrThrow() }
        fun until(what: String, ok: (AppState) -> Boolean): AppState { val end = System.nanoTime() + 90_000_000_000; while (System.nanoTime() < end) { model.state.let { if (ok(it)) return it }; Thread.sleep(50) }; throw AssertionError("$what: ${model.state}") }
        fun act(a: WalletAction) { val p = ask<WalletPayment> { model.act(a, it) }; until("final: $a, ${p.nodeSaid}") { s -> s.view!!.lines.any { it.id == p.id && it.state == PaymentState.FINAL } } }
        val available get() = model.state.view?.balance?.available
    }

    @Test fun `drawings and ready contracts come from the core`() {
        for (n in listOf("home", "send", "receive", "history", "private", "offline", "zones", "budgets", "safe", "programs", "earn", "node", "recovery", "validator", "settings")) assertTrue(n, emblem(n)!!.line.isNotEmpty())
        assertNotEquals(seal("bhr1a", false), seal("bhr1b", false)); assertTrue(notePlate(320f, 132f, "a", .78f).field.isNotEmpty())
        val c = readyContract(readyContracts().first().id); assertTrue(c.actions.isNotEmpty() && c.`package`.isNotEmpty())
        assertThrows(PhoneException::class.java) { openCode(byteArrayOf(1, 2), false) }
    }

    /** The whole app logic, twice, on the real ledger of apps/web/devnet. */
    @Test fun `two people create, pay, lock, restore and hand over a note offline`() {
        val url = System.getenv("BHRAM_DEVNET_URL"); assumeTrue("BHRAM_DEVNET_URL is not set", url != null)
        val a = Person(url!!); val b = Person(url)
        assertEquals(Gate.Empty, a.until("start") { it.gate != Gate.Starting }.gate)
        val phrase = a.ask<String> { a.model.create(CODE, it) }; assertEquals(24, phrase.split(" ").size)
        b.ask<String> { b.model.create(CODE, it) }
        repeat(2) { a.act(WalletAction.Faucet(100uL * COIN)) }
        a.act(WalletAction.OfflineDeposit(100uL * COIN))
        // A chip the network does not know: the phone is registered without.
        val fakeChip = object : SecurityChip { override fun sign(message: ByteArray) = ByteArray(70) }
        a.ask<WalletPayment> { a.model.registerPhone({ androidEvidence(listOf(ByteArray(300), ByteArray(300))).let { e -> fakeChip to e } }, it) }
        a.until("registered") { it.account?.deviceRegistered == true }; assertFalse(a.model.state.account!!.chip); assertNull(a.model.chip)

        val to = b.model.state.view!!.info.address
        val r = a.ask<MoneyRequest> { d -> b.model.run({ w -> w.readRequest(w.writeRequest(MoneyRequest(to, false, 7uL * COIN, "tea"))) }, d) }
        val sent = a.ask<WalletPayment> { a.model.act(WalletAction.Send(r.to, r.amount!!, null), it) }
        // The way of this payment: followed until the wallet itself says final.
        val passage = Passage(a.model.wallet, sent.id, r.to); val follower = Follower(passage)
        a.until("final") { s -> s.view!!.lines.any { it.id == sent.id && it.state == PaymentState.FINAL } }; b.until("paid") { b.available == 7uL * COIN }
        val end = System.nanoTime() + 20_000_000_000; var way = passage.look(0uL, PaymentState.FINAL); var clock = 0uL
        while (!way.over) { assertTrue("the way ends", System.nanoTime() < end); Thread.sleep(20); clock += 2_000uL; way = passage.look(clock, PaymentState.FINAL) }
        follower.stop(); assertEquals(WayPoint.FINAL, way.scene)
        a.until("network") { (it.network?.height ?: 0uL) > 0uL }
        assertEquals("−7", a.model.state.view!!.lines.first { it.title == "Sent" }.amount)
        val left = a.available
        a.model.lock(); a.until("locked") { it.gate == Gate.Locked && it.view == null && it.offline == null }
        assertEquals("Wrong password.", words(assertThrows(PhoneException.Wallet::class.java) { a.ask<Unit> { a.model.unlock("0000000001", it) } }))
        a.ask<Unit> { a.model.unlock(CODE, it) }; a.until("open again") { a.available == left && it.height != null }
        val c = Person(url); c.ask<Unit> { c.model.restore("river lamp tuesday", phrase, it) }; c.until("restored") { c.available == left }
        c.model.lock()

        // Seven days later.
        (URI("$url/test/today").toURL().openConnection() as java.net.HttpURLConnection).run { requestMethod = "POST"; doOutput = true; outputStream.use { it.write("{}".toByteArray()) }; assertEquals(200, responseCode) }
        a.act(WalletAction.OfflineMake(20uL * COIN))
        a.until("note ready") { it.offline!!.notes.any { n -> n.role == NoteRole.READY } }
        b.until("fresh") { it.offline!!.freshUntilMs > System.currentTimeMillis().toULong() }
        for (p in listOf(a, b)) { p.model.quiet = true; p.node.address = null }

        val links = listOf(BadLink.pair(RadioKind.Nfc, 240, 50, 1), BadLink.pair(RadioKind.Bluetooth, 512, 60, 2), BadLink.pair(RadioKind.Wifi, 1400, 100, 3), BadLink.pair(RadioKind.Qr, pictureBytes().toInt(), 40, 5))
        val taker = Exchange(Talk.ask(b.model.wallet, 20uL * COIN, byteArrayOf(1, 2, 3)), links.map { it.first }, FixedRanger(40)) { }
        val giver = Exchange(Talk.pay(a.model.wallet, byteArrayOf(1, 2, 3)), links.map { it.second }, FixedRanger(900)) { }
        fun until(e: Exchange, what: String, ok: (ExchangeState) -> Boolean) { val end = System.nanoTime() + 60_000_000_000; while (!ok(e.state)) { if (System.nanoTime() > end) throw AssertionError("$what: ${e.state}"); Thread.sleep(20) } }
        taker.start(); giver.start()
        until(taker, "taker met") { it.stage == Stage.Compare && it.distance != null }; until(giver, "giver met") { it.stage == Stage.Compare && it.distance != null }
        assertEquals(taker.state.meeting!!.number, giver.state.meeting!!.number)
        assertEquals("each phone says only what it measured itself", HowFar.NEAR to HowFar.FAR, taker.state.distance to giver.state.distance)
        assertEquals(RadioState.Missing, taker.state.radios[RadioKind.Wifi])
        taker.decide(true); Thread.sleep(500); assertEquals("the giver has not compared yet", Stage.Compare, giver.state.stage)
        giver.confirm(); until(giver, "agreed") { it.stage == Stage.HandOver }
        giver.give(); until(giver, "delivered") { it.stage == Stage.Delivered }; until(taker, "received") { it.stage == Stage.Received }
        taker.stop(); giver.stop()

        b.node.address = url; b.model.quiet = false
        b.until("settles by itself") { it.offline!!.notes.singleOrNull()?.state == PaymentState.SETTLING }
    }
}
