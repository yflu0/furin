import Darwin
import Foundation

private func unixListener(_ path: String) throws -> Int32 {
  var address = sockaddr_un()
  let bytes = Array(path.utf8CString)
  guard bytes.count <= MemoryLayout.size(ofValue: address.sun_path) else {
    throw SpikeError("socket_path_too_long")
  }
  address.sun_family = sa_family_t(AF_UNIX)
  address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
  withUnsafeMutableBytes(of: &address.sun_path) { dst in
    bytes.withUnsafeBytes { dst.copyBytes(from: $0) }
  }
  var info = stat()
  if lstat(path, &info) == 0 {
    guard info.st_mode & S_IFMT == S_IFSOCK, info.st_uid == geteuid(), unlink(path) == 0 else {
      throw SpikeError("unexpected_socket_path")
    }
  }
  let fd = socket(AF_UNIX, SOCK_STREAM, 0)
  guard fd >= 0 else { throw SpikeError("socket_failed") }
  let bound = withUnsafePointer(to: &address) {
    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
      bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
    }
  }
  guard bound == 0, chmod(path, 0o600) == 0, listen(fd, 16) == 0 else {
    close(fd)
    throw SpikeError("bind_failed")
  }
  return fd
}

private func receive(_ fd: Int32) throws -> Data {
  var data = Data()
  var buf = [UInt8](repeating: 0, count: 8192)
  while data.count < 256 * 1024 {
    let n = read(fd, &buf, buf.count)
    guard n > 0 else { throw SpikeError("invalid_request") }
    if let end = buf[..<n].firstIndex(of: 10) {
      data.append(contentsOf: buf[..<end])
      return data
    }
    data.append(contentsOf: buf[..<n])
  }
  throw SpikeError("invalid_request")
}

func validateParams(_ method: String, _ p: [String: Any]) throws {
  let allowed: Set<String>
  switch method {
  case "ping", "status", "windows": allowed = []
  case "capture": allowed = ["window_id", "region", "include_image"]
  case "locate": allowed = ["window_id", "text", "source"]
  case "ax_read": allowed = ["window_id", "region"]
  case "notify": allowed = ["title", "body"]
  default: throw SpikeError("method_not_found")
  }
  guard Set(p.keys).isSubset(of: allowed) else { throw SpikeError("invalid_params") }
  if allowed.contains("window_id") {
    guard let n = p["window_id"] as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID(),
      let id = UInt32(exactly: n.doubleValue), id > 0
    else { throw SpikeError("invalid_params") }
  }
  if let source = p["source"] {
    guard let s = source as? String, ["ocr", "ax"].contains(s) else {
      throw SpikeError("invalid_params")
    }
  }
  if let flag = p["include_image"] {
    guard let n = flag as? NSNumber, CFGetTypeID(n) == CFBooleanGetTypeID() else {
      throw SpikeError("invalid_params")
    }
  }
  if method == "locate" {
    guard let text = p["text"] as? String, !text.isEmpty else { throw SpikeError("invalid_params") }
  }
  if p["region"] != nil { _ = try region(p) }
}

@MainActor
private func reply(_ bytes: Data) async -> Data {
  var id: Any = NSNull()
  var response: [String: Any]
  do {
    let raw = try JSONSerialization.jsonObject(with: bytes)
    guard let r = raw as? [String: Any], r["jsonrpc"] as? String == "2.0",
      Set(r.keys) == Set(["jsonrpc", "id", "method", "params"]), let rid = r["id"],
      rid is String
        || ((rid as? NSNumber).map {
          CFGetTypeID($0) != CFBooleanGetTypeID() && $0.doubleValue.rounded() == $0.doubleValue
        } ?? false), let method = r["method"] as? String,
      let params = r["params"] as? [String: Any]
    else { throw SpikeError("invalid_request") }
    id = rid
    try validateParams(method, params)
    response = ["jsonrpc": "2.0", "id": id, "result": try await senseMethod(method, params)]
  } catch {
    let type =
      (error as? SpikeError)?.code
      ?? ((error as NSError).domain == NSCocoaErrorDomain ? "parse_error" : "sense_unavailable")
    let code =
      [
        "parse_error": -32700, "invalid_request": -32600, "method_not_found": -32601,
        "invalid_params": -32602,
      ][type] ?? -32000
    response = ["jsonrpc": "2.0", "id": id, "error": ["code": code, "message": type]]
  }
  return ((try? JSONSerialization.data(withJSONObject: response)) ?? Data()) + Data([10])
}

private func session(_ fd: Int32) async {
  defer { close(fd) }
  var uid = uid_t.max
  var gid = gid_t.max
  var yes: Int32 = 1
  var timeout = timeval(tv_sec: 5, tv_usec: 0)
  guard getpeereid(fd, &uid, &gid) == 0, uid == geteuid() else { return }
  setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout.size(ofValue: yes)))
  setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout.size(ofValue: timeout)))
  setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, socklen_t(MemoryLayout.size(ofValue: timeout)))
  guard let bytes = try? receive(fd) else { return }
  let data = await reply(bytes)
  data.withUnsafeBytes { buffer in
    var sent = 0
    while sent < buffer.count {
      let n = write(fd, buffer.baseAddress!.advanced(by: sent), buffer.count - sent)
      guard n > 0 else { break }
      sent += n
    }
  }
}

func serve() async throws {
  umask(0o077)
  let dir = ProcessInfo.processInfo.environment["FURIN_HOME"] ?? NSHomeDirectory() + "/.furin"
  try FileManager.default.createDirectory(
    atPath: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
  var info = stat()
  guard lstat(dir, &info) == 0, info.st_uid == geteuid(), info.st_mode & S_IFMT == S_IFDIR,
    info.st_mode & 0o077 == 0
  else { throw SpikeError("invalid_state_directory") }
  let lock = open(dir + "/sense.lock", O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
  defer { if lock >= 0 { close(lock) } }
  guard lock >= 0, flock(lock, LOCK_EX | LOCK_NB) == 0 else { throw SpikeError("already_running") }
  Task(priority: .utility) { await VisionWorker.shared.warm() }
  let fd = try unixListener(dir + "/sense.sock")
  defer {
    close(fd)
    unlink(dir + "/sense.sock")
  }
  // Blocking accept runs off the cooperative executor. Bound slow local clients.
  let slots = DispatchSemaphore(value: 8)
  try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
    DispatchQueue.global(qos: .userInitiated).async {
      while true {
        slots.wait()
        let client = accept(fd, nil, nil)
        if client < 0 {
          slots.signal()
          if errno == EINTR { continue }
          continuation.resume(throwing: SpikeError("accept_failed"))
          return
        }
        Task.detached {
          await session(client)
          slots.signal()
        }
      }
    }
  }
}
