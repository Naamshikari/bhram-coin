import Foundation

let codeHint = "At least 10 digits, or a few unrelated words. It opens the wallet on this phone. Nobody can reset it."

/// "1,234.5"
func money(_ micro: UInt64) -> String { grouped(formatAmount(micro: micro)) }
/// Groups thousands in what the core wrote, sign included.
func grouped(_ t: String) -> String {
    let sign = t.prefix { !$0.isNumber }, n = t.dropFirst(sign.count).split(separator: ".", maxSplits: 1)
    guard let whole = n.first else { return t }
    var out = ""
    for (i, c) in whole.reversed().enumerated() { if i > 0, i % 3 == 0 { out.append(",") }; out.append(c) }
    return "\(sign)\(String(out.reversed()))" + (n.count > 1 ? ".\(n[1])" : "")
}
func date(_ ms: UInt64) -> String { Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened) }
func nowMs() -> UInt64 { UInt64(Date().timeIntervalSince1970 * 1000) }
/// "2 hours", "25 minutes": rounded down, at least a minute.
func span(_ ms: UInt64) -> String {
    let m = max(1, ms / 60_000)
    func n(_ v: UInt64, _ w: String) -> String { "\(v) \(w)\(v == 1 ? "" : "s")" }
    return m < 60 ? n(m, "minute") : m < 48 * 60 ? n(m / 60, "hour") : n(m / 1440, "day")
}
func until(_ ms: UInt64) -> String { span(ms > nowMs() ? ms - nowMs() : 0) }
func word(_ s: PaymentState) -> String {
    switch s { case .draft: return "Ready"; case .pending: return "Pending"; case .bonded: return "Bonded"; case .settling: return "Settling"; case .final: return "Final"; case .refused: return "Refused" }
}
func short(_ a: String) -> String { shortAddress(address: a) }
