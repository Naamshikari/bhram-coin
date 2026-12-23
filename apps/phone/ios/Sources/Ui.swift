import CoreText
import SwiftUI
import UIKit

/// docs/DESIGN.md: the void is the only background, structure comes from
/// hairlines and space, colour is only ever light on metal.
enum C {
    static func hex(_ v: UInt32, _ a: Double = 1) -> Color { Color(.sRGB, red: Double(v >> 16 & 255) / 255, green: Double(v >> 8 & 255) / 255, blue: Double(v & 255) / 255, opacity: a) }
    static let void = Color.black, field = hex(0x0B0A09), bone = hex(0xF2EEE6), soft = hex(0xBAB4A9), quiet = hex(0x969085)
    static let line = hex(0xF2EEE6, 0.12), strong = hex(0xF2EEE6, 0.26), bad = hex(0xEE8F86)
    /// The painted coin's aged gold, in light.
    static let light = hex(0xF6E6C2), gold = hex(0xD8B981), shade = hex(0x7A664C), groove = hex(0x5A4229)
    /// Enamel, the dark inside a medal, and a burning edge.
    static let red = hex(0xC0393B), wine = hex(0x741A1E), deep = hex(0x0D0906), ember = hex(0xFFB45E)
}
/// Mona Sans with its two axes, growing with the text size of the phone.
func mona(_ size: CGFloat, _ weight: CGFloat = 400, _ width: CGFloat = 100, _ style: UIFont.TextStyle = .body) -> Font {
    func tag(_ t: String) -> Int { t.utf8.reduce(0) { $0 << 8 | Int($1) } }
    let d = UIFontDescriptor(fontAttributes: [.name: "MonaSans-ExtraLight", UIFontDescriptor.AttributeName(rawValue: kCTFontVariationAttribute as String): [tag("wght"): weight, tag("wdth"): width],
        .featureSettings: [[UIFontDescriptor.FeatureKey.type: kNumberSpacingType, .selector: kMonospacedNumbersSelector]]])
    return Font(UIFontMetrics(forTextStyle: style).scaledFont(for: UIFont(descriptor: d, size: size)) as CTFont)
}

struct Title: View { let t: String; init(_ t: String) { self.t = t }
    var body: some View { Text(t).font(mona(32, 800, 125, .largeTitle)).tracking(-0.6).foregroundStyle(C.bone).accessibilityAddTraits(.isHeader).padding(.bottom, 8) } }
struct Section_: View { let t: String; init(_ t: String) { self.t = t }
    var body: some View { Text(t).font(mona(16, 700, 112, .headline)).foregroundStyle(C.bone).accessibilityAddTraits(.isHeader).padding(.top, 28).padding(.bottom, 4) } }
struct Plain: View { let t: String; init(_ t: String) { self.t = t }; var body: some View { Text(t).font(mona(16)).foregroundStyle(C.bone).lineSpacing(3).textSelection(.enabled) } }
struct Soft: View { let t: String; init(_ t: String) { self.t = t }; var body: some View { Text(t).font(mona(16)).foregroundStyle(C.soft).lineSpacing(3) } }
struct Small: View { let t: String; init(_ t: String) { self.t = t }; var body: some View { Text(t).font(mona(14, 400, 100, .footnote)).foregroundStyle(C.quiet).lineSpacing(2) } }
struct Problem: View { let t: String?; init(_ t: String?) { self.t = t }
    var body: some View { if let t { Text(t).font(mona(15, 400, 100, .callout)).foregroundStyle(C.bad).lineSpacing(2).padding(.vertical, 4).onAppear { UIAccessibility.post(notification: .announcement, argument: t) } } } }
struct Rule: View { var body: some View { Rectangle().fill(C.line).frame(height: 1) } }

/// "1,204" large and ".5 BHRAM" beside it.
struct Sum: View {
    let micro: UInt64?; var size: CGFloat = 56
    var body: some View {
        let t = micro.map(money), p = (t ?? "—").split(separator: ".", maxSplits: 1).map(String.init)
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(p[0]).font(mona(size, 800, 125, .largeTitle)).tracking(-1)
            if p.count > 1 { Text("." + p[1]).font(mona(size / 2, 700, 112, .title1)).foregroundStyle(C.soft) }
            Text("  BHRAM").font(mona(15, 500)).foregroundStyle(C.quiet)
        }
        // A long balance becomes smaller, never cut.
        .lineLimit(1).minimumScaleFactor(0.35).foregroundStyle(C.bone)
        .accessibilityElement(children: .ignore).accessibilityLabel("\(t ?? "unknown") BHRAM")
    }
}

enum Look { case primary, plain, quiet }
struct Press: View {
    let t: String, look: Look, go: () -> Void
    init(_ t: String, _ look: Look = .plain, go: @escaping () -> Void) { self.t = t; self.look = look; self.go = go }
    var body: some View { Button(action: go) { Text(t).font(mona(16, 600)) }.buttonStyle(Style(look: look)) }
    private struct Style: ButtonStyle {
        let look: Look; @Environment(\.isEnabled) var on
        func makeBody(configuration c: Configuration) -> some View {
            c.label.multilineTextAlignment(.center).padding(.horizontal, look == .quiet ? 4 : 22).frame(minHeight: 52)
                .foregroundStyle(look == .primary ? C.void : look == .plain ? C.bone : C.soft).background(look == .primary ? C.bone : .clear)
                .overlay(Rectangle().stroke(look == .plain ? C.strong : .clear, lineWidth: 1)).opacity(on ? (c.isPressed ? 0.75 : 1) : 0.4).contentShape(Rectangle())
        }
    }
}

struct Field: View {
    let label: String; @Binding var value: String; var hint: String?; var secret = false; var keys = UIKeyboardType.default; var lines = 1
    init(_ label: String, _ value: Binding<String>, hint: String? = nil, secret: Bool = false, keys: UIKeyboardType = .default, lines: Int = 1) { self.label = label; _value = value; self.hint = hint; self.secret = secret; self.keys = keys; self.lines = lines }
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(mona(14, 500, 100, .footnote)).foregroundStyle(C.soft)
            Group { if secret { SecureField("", text: $value).textContentType(.password) } else { TextField("", text: $value, axis: lines > 1 ? .vertical : .horizontal).lineLimit(lines...max(lines, 6)) } }
                .font(mona(17)).foregroundStyle(C.bone).tint(C.bone).keyboardType(keys).textInputAutocapitalization(.never).autocorrectionDisabled()
                .padding(16).background(C.field).overlay(Rectangle().stroke(C.strong, lineWidth: 1)).accessibilityLabel(label).accessibilityIdentifier(label)
            if let hint { Small(hint) }
        }.padding(.vertical, 6)
    }
}
struct Amount: View { @Binding var value: String; var label = "Amount"; var hint: String?
    var body: some View { Field(label, Binding(get: { value }, set: { value = $0.replacingOccurrences(of: ",", with: ".") }), hint: hint, keys: .decimalPad) } }

/// One row of a list: two lines on the left, a figure on the right.
struct Row: View {
    let title: String, under: String?; var figure = ""; var bad = false; var sign: AnyView?; var go: (() -> Void)?
    var body: some View {
        let inside = HStack(alignment: .center, spacing: 14) {
            if let sign { sign }
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(mona(16, 500)).foregroundStyle(C.bone)
                if let under { Text(under).font(mona(14, 400, 100, .footnote)).foregroundStyle(bad ? C.bad : C.quiet).multilineTextAlignment(.leading) }
            }
            Spacer(minLength: 0)
            if !figure.isEmpty { Text(figure).font(mona(17, 600)).foregroundStyle(C.bone).lineLimit(1).fixedSize() }
        }.padding(.vertical, 12).contentShape(Rectangle()).accessibilityElement(children: .combine)
        VStack(spacing: 0) { if let go { Button(action: go) { inside }.buttonStyle(.plain) } else { inside }; Rule() }
    }
}
struct Fact: View { let name: String, value: String; init(_ n: String, _ v: String) { name = n; value = v }
    var body: some View { HStack(alignment: .firstTextBaseline) { Text(name).foregroundStyle(C.quiet); Spacer(minLength: 16); Text(value).foregroundStyle(C.bone).multilineTextAlignment(.trailing) }.font(mona(15, 400, 100, .callout)).padding(.vertical, 5).accessibilityElement(children: .combine) } }
/// What a word means, in the words of the person.
struct Term: View { let name: String, meaning: String; init(_ n: String, _ m: String) { name = n; meaning = m }
    var body: some View { VStack(alignment: .leading, spacing: 2) { Text(name).font(mona(15, 600, 100, .callout)).foregroundStyle(C.bone); Text(meaning).font(mona(15, 400, 100, .callout)).foregroundStyle(C.soft).lineSpacing(2) }.padding(.vertical, 6) } }

struct Page<Inside: View>: View {
    @ViewBuilder let inside: Inside
    var body: some View { ScrollView { VStack(alignment: .leading, spacing: 8) { inside }.frame(maxWidth: 560, alignment: .leading).padding(.horizontal, 20).padding(.top, 24).padding(.bottom, 32).frame(maxWidth: .infinity) }.scrollDismissesKeyboard(.interactively).background(C.void) }
}
/// Buttons side by side, or below each other when the text is large.
struct Buttons<Inside: View>: View {
    @ViewBuilder let inside: Inside
    var body: some View { ViewThatFits(in: .horizontal) { HStack(spacing: 10) { inside }; VStack(alignment: .leading, spacing: 10) { inside } }.padding(.top, 10) }
}
