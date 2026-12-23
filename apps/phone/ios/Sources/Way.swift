import SwiftUI

/// Asks the node about one payment on a thread of its own, until it is over
/// or nobody looks any more.
final class Follower: @unchecked Sendable {
    private let gate = NSLock()
    private var on = true
    private var going: Bool { gate.lock(); defer { gate.unlock() }; return on }
    init(_ p: Passage) {
        let t = Thread { [weak self] in
            while self?.going == true {
                let from = Date()
                guard (try? p.listen()) == true else { return }
                // A node that answers at once is not asked without a pause.
                let rest = 0.4 - Date().timeIntervalSince(from); if rest > 0 { Thread.sleep(forTimeInterval: rest) }
            }
        }
        t.name = "passage"; t.start()
    }
    func stop() { gate.lock(); on = false; gate.unlock() }
}

/// A payment on its way, drawn from what the node really saw. The note leaves
/// your seal, other computers have it, it stands in a block before the
/// validators. One pillar is one validator: the lower half lights when it
/// accepts the block, the upper half when it signs for good. The beam above
/// fills with the share of the vote, a red notch shows how much is needed. A
/// pillar whose signature never arrived stays dark.
struct WayView: View {
    let id: String, to: String, amount: UInt64
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var passage: Passage?; @State private var follower: Follower?; @State private var v: PassageView?; @State private var round = 0
    private var line: PaymentLine? { model.shown.view?.lines.first { $0.id == id } }
    private var state: PaymentState { line?.state ?? .pending }
    private struct Turn: Equatable { let state: PaymentState, round: Int, ready: Bool }
    var body: some View {
        Page {
            if let x = v { VStack(spacing: 8) {
                Text(x.scene == .final ? "Paid" : x.scene == .refused ? "Refused" : "On its way").font(mona(30, 800, 125, .largeTitle)).foregroundStyle(C.bone).accessibilityAddTraits(.isHeader)
                PassagePicture(v: x, from: model.shown.view?.info.address ?? "", to: to, sum: money(amount))
                Text(x.middle).font(mona(17, 600, 100, .headline)).foregroundStyle(C.bone).accessibilityAddTraits(.updatesFrequently)
                Text(x.here + "\nTo " + x.there).font(mona(14, 400, 100, .footnote)).foregroundStyle(C.soft)
                if !x.marks.isEmpty { Times(marks: x.marks).padding(.top, 10) }
                if let t = x.took { Text(t).font(mona(14, 400, 100, .footnote)).foregroundStyle(C.soft) }
            }.multilineTextAlignment(.center).frame(maxWidth: .infinity) }
            if state == .pending, let t = line?.nodeSaid { Small("The node said: \(t)") }
            if state == .refused { Problem("Nothing left your wallet.") }
            Buttons { Press("Done", .primary) { nav.done() }; if let x = v, x.over, x.marks.count > 2 { Press("Play slowly", .quiet) { try? passage?.again(nowMs: nowMs()); round += 1 } } }
        }
        .onAppear { if passage == nil { let p = Passage(wallet: model.wallet, payment: id, to: to); passage = p; follower = Follower(p) } }
        .onDisappear { follower?.stop() }
        .task(id: Turn(state: state, round: round, ready: passage != nil)) {
            guard let p = passage else { return }
            while !Task.isCancelled { if let x = try? p.look(nowMs: nowMs(), state: state) { if x != v { v = x }; if x.over { return } }; try? await Task.sleep(for: .milliseconds(40)) }
        }
        // The wallet proves the end for itself; it is asked soon.
        .task { while !Task.isCancelled && state == .pending { try? await Task.sleep(for: .seconds(1.5)); model.refreshSoon() } }
    }
}

private struct PassagePicture: View {
    let v: PassageView, from: String, to: String, sum: String
    private var y: CGFloat { switch v.scene { case .signed, .refused: return 112; case .handed: return 124; case .inBlock, .again: return 146; case .agreed: return 265; case .final: return 404 } }
    var body: some View {
        Drawing(v: v, mine: SealPaths(from), theirs: SealPaths(to), plate: notePlate(width: 150, height: 82, seed: to, focus: 0.8), sum: sum, y: y, fill: CGFloat(v.signed), there: v.scene == .final ? 0 : 1)
            .aspectRatio(360 / 470, contentMode: .fit).animation(.easeInOut(duration: 0.65), value: v.scene).animation(.easeOut(duration: 0.25), value: v.signed)
            .accessibilityElement(children: .ignore).accessibilityLabel(v.middle)
    }
    /// The three moving numbers glide; all else is drawn as it is.
    private struct Drawing: View, Animatable {
        let v: PassageView, mine: SealPaths, theirs: SealPaths, plate: PlateArt, sum: String
        var y: CGFloat, fill: CGFloat, there: CGFloat
        var animatableData: AnimatablePair<CGFloat, AnimatablePair<CGFloat, CGFloat>> { get { .init(y, .init(fill, there)) } set { y = newValue.first; fill = newValue.second.first; there = newValue.second.second } }
        private let top: CGFloat = 198, floor: CGFloat = 332, middle: CGFloat = 180
        var body: some View {
            Canvas { c, size in
                c.scaleBy(x: size.width / 360, y: size.width / 360)
                let metal = gold(.zero, CGPoint(x: 360, y: 470))
                func line(_ x: CGFloat, _ a: CGFloat, _ z: CGFloat) -> Path { var p = Path(); p.move(to: CGPoint(x: x, y: a)); p.addLine(to: CGPoint(x: x, y: z)); return p }
                c.stroke(line(middle, 90, 380), with: .color(C.shade), style: StrokeStyle(lineWidth: 1, dash: [1, 7])); if gone > 0 { c.stroke(line(middle, 90, 90 + 290 * gone), with: .color(C.gold), lineWidth: 1) }
                mine.draw(c, CGPoint(x: middle, y: 46), 42); theirs.draw(c, CGPoint(x: middle, y: 424), 42, v.scene == .refused ? 0.4 : 1)
                peers(c); pillars(c, metal)
                if v.scene == .inBlock { block(c) }
                if there > 0.01 { note(c, metal) }
            }
        }
        /// How much of the way is behind it.
        private var gone: CGFloat { switch v.scene { case .signed, .refused: return 0; case .handed, .inBlock, .again: return 0.2; case .agreed: return 0.5; case .final: return 1 } }
        /// Computers that have it.
        private func peers(_ c: GraphicsContext) {
            guard v.scene == .handed else { return }
            for i in 0..<min(Int(v.peers), 24) {
                let k = i / 2, x = middle + (i % 2 == 0 ? -1 : 1) * (96 + CGFloat(k % 3) * 24), y = 104 + CGFloat(k / 3) * 22 + CGFloat(k % 3) * 7
                var p = Path(); p.addLines([CGPoint(x: x, y: y - 7), CGPoint(x: x + 5, y: y), CGPoint(x: x, y: y + 7), CGPoint(x: x - 5, y: y)]); p.closeSubpath()
                c.fill(p, with: .color(v.everywhere ? C.gold : C.deep)); c.stroke(p, with: .color(C.gold), lineWidth: 1.1)
            }
        }
        private func pillars(_ c: GraphicsContext, _ metal: GraphicsContext.Shading) {
            let n = max(1, v.pillars.count), step = min(30, 300 / CGFloat(n)), half = CGFloat(n) * step / 2 + 14, left = middle - half, mid = (top + floor) / 2
            let stone = v.scene == .refused ? C.bad : C.shade
            for (i, p) in v.pillars.enumerated() {
                let w = max(1, step * 0.56 * CGFloat(p.width)), at = middle + (CGFloat(i) - CGFloat(n - 1) / 2) * step - w / 2, cap = min(4, step * 0.16)
                for (d, lit) in [(CGFloat(1), p.accepts), (CGFloat(-1), p.signed)] {
                    let end = mid + d * 56; var s = Path()
                    s.addLines([CGPoint(x: at, y: mid), CGPoint(x: at, y: end), CGPoint(x: at - cap, y: end), CGPoint(x: at - cap, y: end + d * 6), CGPoint(x: at + w + cap, y: end + d * 6), CGPoint(x: at + w + cap, y: end), CGPoint(x: at + w, y: end), CGPoint(x: at + w, y: mid)]); s.closeSubpath()
                    c.fill(s, with: lit ? bar(at, at + w) : .color(C.deep)); c.stroke(s, with: .color(lit ? C.light : stone), lineWidth: 0.8)
                    if w > 9 { for q in [0.25, 0.5, 0.75] as [CGFloat] { var f = Path(); f.move(to: CGPoint(x: at + w * q, y: mid)); f.addLine(to: CGPoint(x: at + w * q, y: end)); c.stroke(f, with: .color(lit ? C.groove : C.shade), lineWidth: 0.6) } }
                }
            }
            for edge in [top - 9, floor] { let r = Path(CGRect(x: left, y: edge, width: half * 2, height: 9)); c.fill(r, with: .color(C.deep)); c.stroke(r, with: metal, lineWidth: 1) }
            c.fill(Path(CGRect(x: left, y: top - 9, width: half * 2 * fill, height: 9)), with: .color(C.hex(0xE6CA96)))
            if let need = v.needed { let at = left + half * 2 * CGFloat(need); var p = Path(); p.move(to: CGPoint(x: at, y: top - 14)); p.addLine(to: CGPoint(x: at, y: top + 4)); c.stroke(p, with: .color(C.red), lineWidth: 2) }
        }
        private func block(_ c: GraphicsContext) {
            let r = CGRect(x: middle - 84, y: y - 48, width: 168, height: 96); var p = Path(r)
            p.addLines([CGPoint(x: r.minX, y: r.minY), CGPoint(x: r.minX + 7, y: r.minY - 7), CGPoint(x: r.maxX + 7, y: r.minY - 7), CGPoint(x: r.maxX, y: r.minY)])
            p.addLines([CGPoint(x: r.maxX + 7, y: r.minY - 7), CGPoint(x: r.maxX + 7, y: r.maxY - 7), CGPoint(x: r.maxX, y: r.maxY)])
            c.stroke(p, with: .color(C.gold), lineWidth: 1.1)
            if let h = v.height { c.draw(Text("Block \(h)").font(mona(12, 600)).foregroundStyle(C.bone), at: CGPoint(x: middle, y: r.minY - 17)) }
        }
        private func note(_ context: GraphicsContext, _ metal: GraphicsContext.Shading) {
            var c = context; c.opacity = Double(there); c.translateBy(x: middle - 75, y: y - 41)
            let r = Path(CGRect(x: 0, y: 0, width: 150, height: 82))
            c.fill(r, with: .color(C.deep)); c.stroke(drawn(plate.field), with: .color(C.gold.opacity(0.45)), lineWidth: 0.4); c.stroke(drawn(plate.edge), with: .color(C.gold.opacity(0.9)), lineWidth: 0.5); c.stroke(r, with: metal, lineWidth: 1)
            theirs.draw(c, CGPoint(x: 120, y: 41), 21, Double(there))
            c.draw(Text(sum).font(mona(sum.count > 7 ? 13 : 19, 800, 125)).foregroundStyle(C.bone), at: CGPoint(x: 15, y: 41), anchor: .leading)
        }
    }
}

/// Every step at its real time; the short strokes are single votes.
private struct Times: View {
    let marks: [Mark]
    var body: some View { VStack(spacing: 4) {
        Canvas { c, s in
            let y = s.height / 2; var p = Path(); p.move(to: CGPoint(x: 0, y: y)); p.addLine(to: CGPoint(x: s.width, y: y)); c.stroke(p, with: .color(C.strong), lineWidth: 1)
            for m in marks { let x = CGFloat(m.at) * (s.width - 2) + 1, h: CGFloat = m.name == nil ? 5 : 11; var l = Path(); l.move(to: CGPoint(x: x, y: y - h)); l.addLine(to: CGPoint(x: x, y: m.name == nil ? y : y + h)); c.stroke(l, with: .color(m.name == nil ? C.shade : C.light), lineWidth: 1) }
        }.frame(height: 26).accessibilityHidden(true)
        Text(marks.compactMap(\.name).joined(separator: "  ·  ")).font(mona(13, 400, 100, .footnote)).foregroundStyle(C.quiet)
    } }
}
