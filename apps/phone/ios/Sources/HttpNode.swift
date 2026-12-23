import Foundation
import Network

/// The chosen node. Anything but a complete answer is "no answer".
final class HttpNode: NSObject, NodeLink, URLSessionTaskDelegate, @unchecked Sendable {
    /// Cleaned by `nodeAddress` of the core.
    var address: String?
    /// A SOCKS5 proxy, cleaned by `proxyAddress`. If it stops, so does this:
    /// nothing goes around it.
    var proxy: String? { didSet { gate.lock(); session?.finishTasksAndInvalidate(); session = nil; gate.unlock() } }
    private let gate = NSLock()
    private var session: URLSession?
    private func open() throws -> URLSession {
        gate.lock(); defer { gate.unlock() }
        if let session { return session }
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 20; c.timeoutIntervalForResource = 60; c.requestCachePolicy = .reloadIgnoringLocalCacheData; c.httpShouldSetCookies = false
        if let proxy {
            let p = proxy.split(separator: ":").map(String.init)
            guard p.count == 2, let n = UInt16(p[1]), let port = NWEndpoint.Port(rawValue: n) else { throw DeviceError.Failed(reason: "the proxy's address is not valid") }
            var way = ProxyConfiguration(socksv5Proxy: .hostPort(host: NWEndpoint.Host(p[0]), port: port)); way.allowFailover = false
            c.proxyConfigurations = [way]
        }
        let s = URLSession(configuration: c, delegate: self, delegateQueue: nil); session = s
        return s
    }
    private let most = 32_000_000

    private func ask(_ path: String, _ json: String?) throws -> NodeReply {
        guard let base = address, let url = URL(string: base + path) else { throw DeviceError.Failed(reason: "no node chosen") }
        var r = URLRequest(url: url)
        if let json { r.httpMethod = "POST"; r.httpBody = Data(json.utf8); r.setValue("application/json", forHTTPHeaderField: "Content-Type") }
        let done = DispatchSemaphore(value: 0); var out: Result<NodeReply, DeviceError> = .failure(.Failed(reason: "no answer"))
        try open().dataTask(with: r) { [most] d, h, e in
            if let h = h as? HTTPURLResponse, let d, e == nil, d.count <= most { out = .success(NodeReply(status: UInt16(clamping: h.statusCode), body: d)) }
            else if let e { out = .failure(.Failed(reason: e.localizedDescription)) }
            done.signal()
        }.resume()
        done.wait()
        return try out.get()
    }
    func get(path: String) throws -> NodeReply { try ask(path, nil) }
    func post(path: String, json: String) throws -> NodeReply { try ask(path, json) }
    // A node has no reason to send us elsewhere.
    func urlSession(_ s: URLSession, task: URLSessionTask, willPerformHTTPRedirection r: HTTPURLResponse, newRequest: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
}
