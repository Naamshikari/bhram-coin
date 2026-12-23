import SwiftUI

/// One meaning each, unlike CGPoint(x:y:) and CGRect(x:y:width:height:): in a
/// long expression the compiler would try every one of theirs.
func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
func box(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> CGRect { CGRect(x: x, y: y, width: width, height: height) }
/// Lines from the core as one path. The same drawings as on the desktop.
func drawn(_ o: [PenLine]) -> Path {
    var p = Path()
    for l in o {
        let q = l.xy; p.move(to: point(CGFloat(q[0]), CGFloat(q[1])))
        for i in stride(from: 2, to: q.count - 1, by: 2) { p.addLine(to: point(CGFloat(q[i]), CGFloat(q[i + 1]))) }
        if l.closed { p.closeSubpath() }
    }
    return p
}
private func stops(_ s: [(Double, UInt32)]) -> Gradient { Gradient(stops: s.map { .init(color: C.hex($0.1), location: $0.0) }) }
private let goldStops = stops([(0, 0xF8E9C8), (0.3, 0xD8B981), (0.55, 0xA58353), (0.75, 0xDCBF89), (1, 0x86683F)])
private let patinaStops = stops([(0, 0x6B5236), (0.5, 0x38291B), (1, 0x1C140D)])
private let barStops = stops([(0, 0x8A6A43), (0.35, 0xF6E6C2), (1, 0x8D6C43)])
func gold(_ a: CGPoint, _ b: CGPoint) -> GraphicsContext.Shading { .linearGradient(goldStops, startPoint: a, endPoint: b) }
func bar(_ left: CGFloat, _ right: CGFloat) -> GraphicsContext.Shading { .linearGradient(barStops, startPoint: point(left, 0), endPoint: point(right, 0)) }
private func pen(_ w: CGFloat) -> StrokeStyle { StrokeStyle(lineWidth: w, lineCap: .round, lineJoin: .round) }
private let evenOdd = FillStyle(eoFill: true)
func circle(_ r: CGFloat, _ at: CGPoint = .zero) -> Path { Path(ellipseIn: box(at.x - r, at.y - r, 2 * r, 2 * r)) }

private final class Struck {
    let turn: Angle, line: Path, body: Path, fine: Path
    init(_ e: EmblemArt) { turn = .degrees(Double(e.turn)); line = drawn(e.line); body = drawn(e.body); fine = drawn(e.fine) }
    /// Used only by the screen, so by one thread.
    @MainActor static var all: [String: Struck] = [:]
    @MainActor static func of(_ name: String) -> Struck { if let s = all[name] { return s }; let s = Struck(emblem(name: name)!); all[name] = s; return s }
}
private enum Ground { static let rays = drawn(medal().ground), mill = drawn(medal().mill), band = drawn(medal().band) }

/// For lists. `lit`: the place where the person is.
struct Emblem: View {
    let name: String; var lit = false; var size: CGFloat = 26
    var body: some View {
        let e = Struck.of(name)
        Canvas { c, s in
            c.scaleBy(x: s.width / 24, y: s.width / 24); c.translateBy(x: 12, y: 12); c.rotate(by: e.turn); c.translateBy(x: -12, y: -12)
            c.fill(e.body, with: .color((lit ? C.red : C.gold).opacity(lit ? 0.75 : 0.2)), style: evenOdd)
            c.stroke(e.line, with: .color(lit ? C.light : C.gold), style: pen(1.35))
        }.frame(width: size, height: size).accessibilityHidden(true)
    }
}
/// The same emblem struck as a medal.
struct Medal: View {
    let name: String; var size: CGFloat = 72
    var body: some View {
        let e = Struck.of(name)
        Canvas { c, s in
            c.translateBy(x: s.width / 2, y: s.height / 2); c.scaleBy(x: s.width / 120, y: s.width / 120)
            let metal = gold(point(-60, -60), point(60, 60))
            c.fill(circle(47.5), with: .radialGradient(stops([(0, 0xA32B2D), (0.5, 0x741A1E), (1, 0x360C10)]), center: point(-14, -19), startRadius: 0, endRadius: 86))
            c.fill(circle(40.5), with: .color(C.deep))
            c.stroke(Ground.rays, with: .color(C.hex(0x8A6A43, 0.5)), lineWidth: 0.35); c.stroke(Ground.mill, with: metal, lineWidth: 1.1); c.stroke(Ground.band, with: .color(C.hex(0xEACB94, 0.9)), lineWidth: 0.42)
            c.stroke(circle(59), with: metal, lineWidth: 1.7); for r in [55.2, 47.8, 40.5] as [CGFloat] { c.stroke(circle(r), with: metal, lineWidth: 0.9) }
            c.rotate(by: e.turn); c.scaleBy(x: 2.85, y: 2.85); c.translateBy(x: -12, y: -12)
            let a = CGPoint.zero, b = point(24, 24)
            c.fill(e.body, with: .linearGradient(patinaStops, startPoint: a, endPoint: b), style: evenOdd); c.stroke(e.line, with: gold(a, b), style: pen(0.85)); c.stroke(e.fine, with: .color(C.hex(0xE2C58F, 0.75)), style: pen(0.26))
        }.frame(width: size, height: size).accessibilityHidden(true)
    }
}
/// The top of a page: medal, name and one sentence.
struct Head: View {
    let t: String, sign: String, lead: String?
    init(_ t: String, _ sign: String, _ lead: String? = nil) { self.t = t; self.sign = sign; self.lead = lead }
    var body: some View { VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 16) { Medal(name: sign, size: 64); Text(t).font(mona(30, 800, 125, .largeTitle)).tracking(-0.6).foregroundStyle(C.bone).accessibilityAddTraits(.isHeader) }
        if let lead { Soft(lead) }
    }.padding(.bottom, 6) }
}

/// The seal that belongs to one address: in the middle its sign.
struct SealPaths {
    let code: Path, ink: Path, star: Path, sign: Path
    init(_ address: String, small: Bool = false) { let s = seal(address: address, small: small); code = drawn(s.code); ink = drawn(s.ink); star = drawn(s.star); sign = drawn(s.sign) }
    func draw(_ context: GraphicsContext, _ middle: CGPoint, _ radius: CGFloat, _ tint: Double = 1) {
        var c = context; c.translateBy(x: middle.x, y: middle.y); c.scaleBy(x: radius / 102, y: radius / 102)
        let metal = gold(point(-100, -100), point(100, 100))
        c.fill(circle(100), with: .color(C.void)); c.opacity *= tint
        c.stroke(circle(100), with: metal, lineWidth: 1); c.stroke(code, with: metal, lineWidth: 1.4)
        c.stroke(ink, with: metal, lineWidth: 0.8); c.stroke(star, with: .color(C.light.opacity(0.7)), lineWidth: 0.7)
        c.fill(circle(27), with: .color(C.wine)); c.stroke(circle(27), with: metal, lineWidth: 1); c.stroke(sign, with: .color(C.light), style: pen(1.6))
    }
}
struct SealOf: View {
    let address: String; var size: CGFloat = 96
    var body: some View { let s = SealPaths(address); Canvas { c, z in s.draw(c, point(z.width / 2, z.height / 2), z.width / 2) }.frame(width: size, height: size).accessibilityHidden(true) }
}
/// In lists only the outline and the sign can be told apart.
struct SmallSeal: View {
    let address: String; var bad = false; var size: CGFloat = 34
    var body: some View { let s = SealPaths(address, small: true)
        Canvas { c, z in c.translateBy(x: z.width / 2, y: z.height / 2); c.scaleBy(x: z.width / 200, y: z.width / 200)
            c.stroke(s.ink, with: .color(bad ? C.red : C.gold), lineWidth: 4.5); c.stroke(s.sign, with: .color(bad ? C.bad : C.light), style: pen(6)) }.frame(width: size, height: size).accessibilityHidden(true) }
}

/// One offline note as paper. `left`: how much of its time is left; it burns
/// from the right. `bad`: the same note was given twice.
struct Banknote: View {
    let amount: String, seed: String; var left: Float = 1; var bad = false
    var body: some View {
        let art = notePlate(width: 320, height: 132, seed: seed, focus: 0.78), field = drawn(art.field), frame = drawn(art.edge), s = SealPaths(seed), edge = burntEdge(part: left, seed: seed)
        ZStack(alignment: .leading) {
            Canvas { c, z in
                c.scaleBy(x: z.width / 320, y: z.width / 320)
                let metal: GraphicsContext.Shading = bad ? .color(C.red) : gold(.zero, point(320, 132)), all = box(0, 0, 320, 132)
                func paper(_ context: GraphicsContext, _ a: Double) {
                    var c = context; c.opacity = a; c.fill(Path(all), with: .color(C.deep))
                    var faint = c; faint.opacity = a * 0.45; faint.stroke(field, with: metal, lineWidth: 0.5)
                    c.stroke(frame, with: metal, lineWidth: 0.6); c.stroke(Path(all.insetBy(dx: 0.5, dy: 0.5)), with: metal, lineWidth: 1); s.draw(c, point(250, 66), 42)
                }
                paper(c, 0.22)
                let line = stride(from: 0, to: edge.count - 1, by: 2).map { point(CGFloat(edge[$0]) * 320, CGFloat(edge[$0 + 1]) * 132) }
                var keep = Path(); keep.move(to: .zero); line.forEach { keep.addLine(to: $0) }; keep.addLine(to: point(0, 132)); keep.closeSubpath()
                var whole = c; whole.clip(to: keep); paper(whole, 1)
                if left > 0, left < 1 { var burning = Path(); burning.addLines(line); c.stroke(burning, with: .color(C.ember), lineWidth: 1.4) }
            }
            Text(amount).font(mona(amount.count > 6 ? 24 : 36, 800, 125, .title1)).foregroundStyle(C.bone).lineLimit(1).minimumScaleFactor(0.5).padding(.leading, 26).frame(maxWidth: 190, alignment: .leading)
        }.aspectRatio(320 / 132, contentMode: .fit).accessibilityElement(children: .combine)
    }
}
/// How much of something is left. Only a drawing; the sum stands beside it.
struct Meter: View { let part: Double
    var body: some View { GeometryReader { g in ZStack(alignment: .leading) { C.strong; LinearGradient(gradient: barStops, startPoint: .leading, endPoint: .trailing).frame(width: g.size.width * CGFloat(min(1, max(0, part)))) } }.frame(height: 3).accessibilityHidden(true) } }
