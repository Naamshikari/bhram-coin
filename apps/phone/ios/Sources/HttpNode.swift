import Foundation

/// The chosen node. Anything but a complete answer is "no answer".
final class HttpNode: NSObject, NodeLink, URLSessionTaskDelegate, @unchecked Sendable {
    /// Cleaned by `nodeAddress` of the core.
    var address: String?
    private lazy var session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 20; c.timeoutIntervalForResource = 60; c.requestCachePolicy = .reloadIgnoringLocalCacheData; c.httpShouldSetCookies = false
        return URLSession(configuration: c, delegate: self, delegateQueue: nil)
    }()
    private let most = 32_000_000

    private func ask(_ path: String, _ json: String?) throws -> NodeReply {
        guard let base = address, let url = URL(string: base + path) else { throw DeviceError.Failed(reason: "no node chosen") }
        var r = URLRequest(url: url)
        if let json { r.httpMethod = "POST"; r.httpBody = Data(json.utf8); r.setValue("application/json", forHTTPHeaderField: "Content-Type") }
        let done = DispatchSemaphore(value: 0); var out: Result<NodeReply, DeviceError> = .failure(.Failed(reason: "no answer"))
        session.dataTask(with: r) { [most] d, h, e in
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
