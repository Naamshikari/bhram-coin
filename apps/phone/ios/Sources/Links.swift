import Foundation

/// Packets over byte streams: Bluetooth channels. Several phones may connect
/// while it is not known which one is the right one; the core tells them apart.
final class StreamLink: NSObject, StreamDelegate {
    private let input: InputStream, output: OutputStream
    private let cut = PacketStream()
    private let onPacket: (Data) -> Void, onEnd: (StreamLink) -> Void
    private var waiting = Data(), ended = false
    private let gate = NSLock()
    private var thread: Thread!

    init(_ i: InputStream, _ o: OutputStream, onPacket: @escaping (Data) -> Void, onEnd: @escaping (StreamLink) -> Void) {
        input = i; output = o; self.onPacket = onPacket; self.onEnd = onEnd
        super.init()
        // Streams need a run loop of their own; the main one is for the screen.
        thread = Thread { [weak self] in
            guard let self else { return }
            for s in [self.input, self.output] as [Stream] { s.delegate = self; s.schedule(in: .current, forMode: .default); s.open() }
            while !self.isOver, RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) { self.flush() }
            for s in [self.input, self.output] as [Stream] { s.close(); s.remove(from: .current, forMode: .default) }
            self.onEnd(self)
        }
        thread.start()
    }
    private var isOver: Bool { gate.lock(); defer { gate.unlock() }; return ended }
    func close() { gate.lock(); ended = true; gate.unlock() }
    func free() -> Bool { gate.lock(); defer { gate.unlock() }; return !ended && waiting.count < 4_096 }
    func send(_ p: Data) { guard let w = try? cut.wrap(packet: p) else { return }; gate.lock(); waiting.append(w); gate.unlock() }

    private func flush() {
        while output.hasSpaceAvailable {
            gate.lock(); let some = waiting.prefix(4_096); gate.unlock()
            if some.isEmpty { return }
            let n = some.withUnsafeBytes { output.write($0.bindMemory(to: UInt8.self).baseAddress!, maxLength: some.count) }
            if n <= 0 { if n < 0 { close() }; return }
            gate.lock(); waiting = Data(waiting.dropFirst(n)); gate.unlock()
        }
    }
    func stream(_ s: Stream, handle e: Stream.Event) {
        switch e {
        case .hasBytesAvailable:
            var b = [UInt8](repeating: 0, count: 4_096)
            let n = input.read(&b, maxLength: b.count)
            if n > 0 { if let p = try? cut.take(bytes: Data(b.prefix(n))) { p.forEach(onPacket) } else { close() } } else if n < 0 { close() }
        case .hasSpaceAvailable: flush()
        case .errorOccurred, .endEncountered: close()
        default: break
        }
    }
}
