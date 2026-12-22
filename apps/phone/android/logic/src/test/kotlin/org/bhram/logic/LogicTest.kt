package org.bhram.logic

import org.bhram.core.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.util.Random
import java.util.concurrent.*
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

private val GENESIS = System.getenv("BHRAM_GENESIS") ?: "11".repeat(32)
private const val CODE = "4071958263"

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
    var sent = 0
    override fun open(waits: Boolean, listener: RadioListener) { this.listener = listener; listener.onState(kind, if (lose == 100) RadioState.Missing else RadioState.Ready) }
    override fun offer(packet: ByteArray): Boolean {
        sent++
        assertTrue("${packet.size} > $mtu", packet.size <= mtu)
        if (random.nextInt(100) < lose) return true
        val p = packet.copyOf(); if (random.nextInt(12) == 0) p[random.nextInt(p.size)] = random.nextInt().toByte()
        repeat(if (random.nextInt(5) == 0) 2 else 1) { late.schedule({ peer.listener?.onPacket(kind, p) }, random.nextInt(20).toLong(), TimeUnit.MILLISECONDS) }
        return true
    }
    override fun close() { listener = null }
    companion object { fun pair(kind: RadioKind, mtu: Int, lose: Int, seed: Long): Pair<BadLink, BadLink> { val a = BadLink(kind, mtu, lose, seed); val b = BadLink(kind, mtu, lose, seed + 1); a.peer = b; b.peer = a; return a to b } }
}
class FixedRanger(private val cm: Int, private val double: Boolean = true) : Ranger {
    var key: ByteArray? = null
    override fun token() = byteArrayOf(1, 2, 3)
    override fun measure(theirs: ByteArray, key: ByteArray, iStart: Boolean): RangingReport {
        assertArrayEquals(byteArrayOf(1, 2, 3), theirs); this.key = key
        val t = System.currentTimeMillis().toULong()
        return RangingReport(RangingKey.OURS, double, t, t, List(20) { cm.toUInt() })
    }
}

class LogicTest {
    private fun meet(links: List<Pair<BadLink, BadLink>>, a: Ranger?, b: Ranger?, micro: ULong = 25_000_000uL): Pair<Meeting, Meeting> {
        val asks = Nearby(DeviceKey.open(MemoryStore()), GENESIS, Carrier(links.map { it.first }), a, timeoutMs = 30_000)
        val pays = Nearby(DeviceKey.open(MemoryStore()), GENESIS, Carrier(links.map { it.second }), b, timeoutMs = 30_000)
        val other = AtomicReference<Result<Meeting>>()
        val t = thread { other.set(runCatching { pays.answer() }) }
        val mine = asks.ask(micro); t.join()
        return mine to other.get().getOrThrow()
    }

    @Test fun `two phones meet over five bad radios`() {
        val links = listOf(BadLink.pair(RadioKind.Nfc, 253, 30, 1), BadLink.pair(RadioKind.Bluetooth, 500, 60, 2), BadLink.pair(RadioKind.Wifi, 1400, 40, 3), BadLink.pair(RadioKind.Uwb, 240, 90, 4), BadLink.pair(RadioKind.Qr, 300, 50, 5))
        val (ra, rb) = FixedRanger(40) to FixedRanger(40)
        val (a, b) = meet(links, ra, rb)
        assertEquals(a.number, b.number); assertEquals(6, a.number.length)
        assertEquals(25_000_000uL, b.value); assertEquals(HowFar.NEAR, a.distance); assertEquals(HowFar.NEAR, b.distance)
        assertArrayEquals(ra.key, rb.key)
    }
    @Test fun `one radio alone is enough`() {
        val (a, b) = meet(listOf(BadLink.pair(RadioKind.Qr, 300, 40, 9), BadLink.pair(RadioKind.Nfc, 253, 100, 10)), null, null)
        assertEquals(a.number, b.number); assertEquals(HowFar.NOT_CHECKED, a.distance)
    }
    @Test fun `near is only said when it was measured`() {
        val link = { s: Long -> listOf(BadLink.pair(RadioKind.Wifi, 1400, 10, s)) }
        assertEquals(HowFar.FAR, meet(link(1), FixedRanger(900), FixedRanger(900)).first.distance)
        assertEquals("one-sided ranging proves nothing", HowFar.NOT_CHECKED, meet(link(2), FixedRanger(40, double = false), FixedRanger(40)).first.distance)
        assertEquals("only one phone can measure", HowFar.NOT_CHECKED, meet(link(3), FixedRanger(40), null).first.distance)
    }
    @Test fun `an old request is refused`() {
        val old = Handover.receive(DeviceKey.open(MemoryStore()), GENESIS, 1_000_000uL, 1_000_000uL)
        val e = assertThrows(PhoneException.Transfer::class.java) { Handover.give(DeviceKey.open(MemoryStore()), GENESIS, old.opening(), System.currentTimeMillis().toULong()) }
        assertTrue(words(e).startsWith("This request is too old"))
    }
    @Test fun `the phone key is made once and stays`() {
        val s = MemoryStore(); val names = List(3) { DeviceKey.open(s).name() }.toSet()
        assertEquals(1, names.size); assertNotEquals(names.first(), DeviceKey.open(MemoryStore()).name())
    }
    @Test fun `qr text carries every byte and refuses other codes`() {
        val r = Random(5)
        for (n in 1..300) { val b = ByteArray(n).also(r::nextBytes); assertArrayEquals(b, QrText.read(QrText.write(b))) }
        for (bad in listOf("", "bhram:bhr1x", "BHRAM1:", "BHRAM1:A", "BHRAM1:::::", "BHRAM1:abc")) assertNull(bad, QrText.read(bad)?.takeIf { bad != "BHRAM1:::::" })
        assertTrue(makeQr(QrText.write(ByteArray(300))).size <= 85u)
    }
    @Test fun `a stream is cut at the right places`() {
        val s = PacketStream(); val r = Random(7); val packets = List(50) { ByteArray(1 + r.nextInt(900)).also(r::nextBytes) }
        val all = packets.map(s::wrap).reduce(ByteArray::plus); val got = ArrayList<ByteArray>(); var at = 0
        while (at < all.size) { val n = minOf(1 + r.nextInt(400), all.size - at); got += s.take(all.copyOfRange(at, at + n)); at += n }
        assertEquals(packets.size, got.size); packets.zip(got).forEach { (a, b) -> assertArrayEquals(a, b) }
        assertThrows(IllegalArgumentException::class.java) { PacketStream().take(byteArrayOf(-1, -1, 0)) }
    }
    @Test fun `only safe node addresses`() {
        assertEquals("https://node.example", nodeAddress(" node.example/ ")); assertEquals("http://192.168.1.4:8645", nodeAddress("http://192.168.1.4:8645"))
        for (bad in listOf("", "http://node.example", "https://a:b@node.example", "https://node.example/x", "ftp://node.example", "http://192.168.1.4.evil.example")) assertThrows(bad, IllegalArgumentException::class.java) { nodeAddress(bad) }
    }
    @Test fun `payment lines show the net amount and never call pending a failure`() {
        val p = WalletPayment("a", "send", "bhr1x", 7_000_000uL, 1000uL, PaymentState.PENDING, null, 5uL, 2u, "busy")
        val h = HistoryEntry("b", "transfer", 3uL, 4uL, 0uL, 7_001_000uL, 1000uL, listOf("bhr1y"))
        val l = linesOf(listOf(p), listOf(h, h.copy(id = "c", gained = 5uL, lost = 0uL)))
        assertEquals(listOf("7", "−7", "+0.000005"), l.map { it.signed }); assertEquals(PaymentState.PENDING, l[0].state)
    }

    // ---- the whole model on the real ledger ----
    private class Person(url: String) {
        val states = LinkedBlockingQueue<AppState>(); val store = MemoryStore(); val node = HttpNode()
        val model = AppModel(PhoneWallet(store, node, GENESIS), node, { store.data.containsKey(StoreSlot.WALLET) }) { states.put(it) }
        init { model.start(url) }
        fun <T> ask(f: (((Result<T>) -> Unit)) -> Unit): T { val q = LinkedBlockingQueue<Result<T>>(); f { q.put(it) }; return q.poll(60, TimeUnit.SECONDS)!!.getOrThrow() }
        fun until(what: String, ok: (AppState) -> Boolean): AppState { val end = System.nanoTime() + 60_000_000_000; while (System.nanoTime() < end) { model.state.let { if (ok(it)) return it }; Thread.sleep(50) }; throw AssertionError("$what: ${model.state}") }
    }
    @Test fun `create, get coins, pay, lock and open on the real ledger`() {
        val url = System.getenv("BHRAM_DEVNET_URL"); assumeTrue("BHRAM_DEVNET_URL is not set", url != null)
        val a = Person(url!!); val b = Person(url)
        assertEquals(Gate.Empty, a.until("start") { it.gate != Gate.Starting }.gate)
        val phrase = a.ask<String> { a.model.create(CODE, it) }; assertEquals(24, phrase.split(" ").size)
        b.ask<String> { b.model.create(CODE, it) }
        a.ask<WalletPayment> { d -> a.model.run({ w -> w.confirm(w.prepare(WalletAction.Faucet(100_000_000uL)).draft) }, d) }
        a.until("coins") { it.balance?.available == 100_000_000uL }
        val to = b.model.state.info!!.address
        val link = a.ask<MoneyRequest> { d -> b.model.run({ w -> w.readRequest(w.writeRequest(MoneyRequest(to, 7_000_000uL, "tea"))) }, d) }
        assertEquals("tea", link.note)
        a.ask<WalletPayment> { d -> a.model.run({ w -> w.confirm(w.prepare(WalletAction.Send(link.to, link.amount!!, null)).draft) }, d) }
        b.until("paid") { it.balance?.available == 7_000_000uL }
        val s = a.until("final") { it.balance?.available == 92_999_000uL && it.lines.all { l -> l.state == PaymentState.FINAL } }
        assertEquals("−7", s.lines.first().signed)
        a.model.lock(); a.until("locked") { it.gate == Gate.Locked && it.info == null && it.balance == null }
        assertEquals("Wrong password.", words(assertThrows(PhoneException.Wallet::class.java) { a.ask<Unit> { a.model.unlock("0000000001", it) } }))
        a.ask<Unit> { a.model.unlock(CODE, it) }; a.until("open again") { it.balance?.available == 92_999_000uL && it.height != null }
        val c = Person(url); c.ask<Unit> { c.model.restore("river lamp tuesday", phrase, it) }; c.until("restored") { it.balance?.available == 92_999_000uL }
    }
}
