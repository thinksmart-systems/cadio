// Run on a logged-in Mac with Screen Recording permission. Build the production
// binary and --example native_viewport_probe with --no-default-features --features nsh.
// swift scripts/tests/native-viewport-macos.swift /path/to/cadio [/output/directory] [--software] [--pixels-only] [--editor]
// --pixels-only captures the shipping binary. The interactive run uses the same
// shell_nsh::launch with an AppKit event queue in a separate test executable.
import AppKit
import CoreGraphics
import Foundation

struct Failure: Error, CustomStringConvertible {
  let description: String
  init(_ s: String) { description = s }
}
func require(_ ok: Bool, _ why: String) throws { if !ok { throw Failure(why) } }
func execute(_ url: URL, _ args: [String], _ env: [String: String]? = nil) throws -> Data {
  let p = Process()
  let out = Pipe()
  p.executableURL = url
  p.arguments = args
  p.environment = env
  p.standardOutput = out
  try p.run()
  // Never leave the diagnostic runner waiting on an unresponsive engine.
  let timeout = DispatchWorkItem { if p.isRunning { p.terminate() } }
  DispatchQueue.global().asyncAfter(deadline: .now() + 8, execute: timeout)
  defer { timeout.cancel() }
  let data = out.fileHandleForReading.readDataToEndOfFile()
  p.waitUntilExit()
  try require(
    p.terminationStatus == 0,
    "\(url.lastPathComponent) \(args) failed, \(String(decoding:data,as:UTF8.self))")
  return data
}
typealias Object = [String: Any]
func parse(_ data: Data) throws -> Object {
  guard let json = try JSONSerialization.jsonObject(with: data) as? Object else {
    throw Failure("invalid JSON")
  }
  return json
}
func window(_ pid: pid_t) throws -> (Int, CGRect) {
  guard let rows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [Object],
    let row = rows.first(where: {
      ($0[kCGWindowOwnerPID as String] as? Int) == Int(pid)
        && ($0[kCGWindowName as String] as? String) == "Cadio"
        && ($0[kCGWindowLayer as String] as? Int) == 0
    }),
    let id = row[kCGWindowNumber as String] as? Int,
    let dict = row[kCGWindowBounds as String] as? NSDictionary,
    let rect = CGRect(dictionaryRepresentation: dict), rect.width >= 640, rect.height >= 400
  else { throw Failure("window not ready") }
  return (id, rect)
}
func click(_ input: FileHandle, _ id: Int, _ x: CGFloat, _ y: CGFloat) throws {
  for step in ["down", "up"] {
    try input.write(contentsOf: Data("\(step) \(id) \(x) \(y)\n".utf8))
    Thread.sleep(forTimeInterval: 0.14)
  }
}
func sample(_ image: CGImage, _ x: CGFloat, _ y: CGFloat) throws -> [Int] {
  guard let cropped = image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)) else {
    throw Failure("sample at (\(x), \(y)) outside window image \(image.width)x\(image.height)")
  }
  var channels = [UInt8](repeating: 0, count: 4)
  guard
    let ctx = CGContext(
      data: &channels, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else { throw Failure("sRGB context") }
  ctx.draw(cropped, in: CGRect(x: 0, y: 0, width: 1, height: 1))
  return channels.map(Int.init)
}
func distance(_ a: [Int], _ b: [Int]) -> Int {
  zip(a.prefix(3), b.prefix(3)).map { abs($0 - $1) }.max() ?? 0
}
func wait<T>(_ f: () throws -> T?) throws -> T {
  let deadline = Date().addingTimeInterval(60)
  var last: Error?
  while Date() < deadline {
    do { if let value = try f() { return value } } catch { last = error }
    Thread.sleep(forTimeInterval: 0.12)
  }
  throw last ?? Failure("timed out waiting for the native window")
}
func run() throws {
  let argv = Array(CommandLine.arguments.dropFirst())
  guard let binary = argv.first else { throw Failure("missing path to cadio binary") }
  try require(
    CGPreflightScreenCaptureAccess(),
    "logged-in Mac with Screen Recording access required")
  let fm = FileManager.default
  let dir = URL(fileURLWithPath: "/tmp").appendingPathComponent(
    "cv-" + UUID().uuidString.prefix(12))
  let out =
    argv.dropFirst().first.flatMap { $0.hasPrefix("--") ? nil : URL(fileURLWithPath: $0) } ?? dir
  let exe = URL(fileURLWithPath: binary)
  let cpu = argv.contains("--software")
  try fm.createDirectory(at: dir, withIntermediateDirectories: true)
  try fm.createDirectory(at: out, withIntermediateDirectories: true)
  let doc = dir.appendingPathComponent("annulus.cadio")
  try """
  # cadio-document 2
  ! id document
  ! name Annulus
  ! units mm
  + h1 doc.create_body {"above":3.0,"below":3.0,"height":24.0,"name":"Plate","width":24.0} -> {"created":["f1"],"target":["f1"]}
  + h2 doc.cut_hole {"id":"f1","radius":5.0} -> {"target":["f1"]}

  """.write(to: doc, atomically: true, encoding: .utf8)
  let agent = dir.appendingPathComponent("agent")
  try fm.createDirectory(
    at: agent, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
  let bin = Process()
  let log = out.appendingPathComponent(cpu ? "software.log" : "metal.log")
  fm.createFile(atPath: log.path, contents: nil)
  let logFile = try FileHandle(forWritingTo: log)
  defer { try? logFile.close() }
  var env = ProcessInfo.processInfo.environment
  env["CADIO_DATA_HOME"] = dir.appendingPathComponent("data").path
  env["CADIO_NO_UPDATE_CHECK"] = "1"
  env["CADIO_AGENT"] = "1"
  env["CADIO_AGENT_DIR"] = agent.path
  env["NSH_AGENT_BACKGROUND"] = "1"
  env["CADIO_SOFTWARE_RENDERING"] = cpu ? "1" : "0"
  env["CADIO_TRACE_VIEW"] = "1"
  let pixelsOnly = argv.contains("--pixels-only")
  let events = Pipe()
  let driver = exe.deletingLastPathComponent().appendingPathComponent(
    "examples/native_viewport_probe")
  if !pixelsOnly {
    try require(
      fm.isExecutableFile(atPath: driver.path), "build --example native_viewport_probe first")
    bin.standardInput = events
  }
  bin.executableURL = pixelsOnly ? exe : driver
  bin.arguments = pixelsOnly ? ["--nsh", doc.path] : [doc.path]
  bin.environment = env
  bin.standardOutput = logFile
  bin.standardError = logFile
  try bin.run()
  defer {
    if bin.isRunning {
      bin.terminate()
      bin.waitUntilExit()
    }
    if out != dir { try? fm.removeItem(at: dir) }
  }
  func call(_ id: String, _ params: String = "{}") throws -> Object {
    let resp = try parse(execute(exe, ["agent", "call", id, params], env))
    guard resp["ok"] as? Bool == true, let result = resp["result"] as? Object else {
      throw Failure("agent refused \(id): \(resp)")
    }
    return result
  }
  let (id, rect) = try wait { try window(bin.processIdentifier) }
  let _: Bool = try wait {
    (fm.fileExists(atPath: agent.appendingPathComponent("agent.sock").path)
      && fm.fileExists(atPath: agent.appendingPathComponent("agent.token").path)) ? true : nil
  }
  if argv.contains("--editor") {
    try require(!pixelsOnly, "--editor needs the AppKit event driver")
    let frame = NSWindow.contentRect(
      forFrameRect: CGRect(origin: .zero, size: rect.size),
      styleMask: [.titled, .resizable, .closable, .miniaturizable])
    let title = rect.height - frame.height
    let seed =
      "use cadio_design::Part;\npub fn plate() -> Part { Part::new(\"plate\").box_(\"base\", 12.0, 10.0, 2.0, 3.0) }\n// x"
    let expected = String(seed.dropLast()) + "尺寸"
    let before = try call("observe.report")["volume"] as? Double
    let arg = try JSONSerialization.data(withJSONObject: ["active": true, "text": seed])
    _ = try call("ui.rust_edit", String(decoding: arg, as: UTF8.self))
    func handle(_ name: String) throws -> Object {
      let p = try JSONSerialization.data(withJSONObject: ["prefix": name])
      let list =
        try call("observe.handles", String(decoding: p, as: UTF8.self))["handles"] as? [Object]
      guard let h = list?.first(where: { $0["name"] as? String == name }) else {
        throw Failure("missing editor control \(name)")
      }
      return h
    }
    let h: Object = try wait {
      let h = try handle("source:rust:edit"); return (h["height"] as? Double ?? 0) > 50 ? h : nil
    }
    guard let x = h["x"] as? Double, let y = h["y"] as? Double else {
      throw Failure("missing editor coordinates")
    }
    try click(events.fileHandleForWriting, id, x + 40, title + y + 12)
    func key(_ action: String, _ data: String = "-") throws {
      try events.fileHandleForWriting.write(contentsOf: Data("key \(id) \(action) \(data)\n".utf8))
      Thread.sleep(forTimeInterval: 0.16)
    }
    try key("document-end")
    try key("select-left")
    for rune in "尺寸".unicodeScalars { try key("input", String(rune.value, radix: 16)) }
    let draft = try handle("source:rust:apply")["params"] as? Object
    let staged = draft?["source"] as? String
    try require(
      staged == expected, "AppKit selection and typing left the draft as \(staged.debugDescription)"
    )
    let old = try call("observe.report")["volume"] as? Double
    try require(old == before, "typing before Apply mutated the live geometry")
    try key("apply")
    let _: Bool = try wait {
      let authored = try call("observe.rust_dsl")["source"] as? String
      guard authored == expected else {
        throw Failure(
          "Cmd+Return did not commit the edited Rust source; authored=\(authored.debugDescription)")
      }
      return true
    }
    guard let volume = try call("observe.report")["volume"] as? Double, abs(volume - 600) < 1e-4
    else { throw Failure("committed 12 × 10 × 5 solid must have volume 600") }
    let result: Object = [
      "window": "Cadio", "input": "process-local NSEvent keyDown/keyUp",
      "modifiers": ["Command+Down", "Shift+Left", "Command+Return"], "replacement": "x → 尺寸",
      "unchangedBeforeApply": true, "authoredSource": expected, "volume": volume,
    ]
    let json = try JSONSerialization.data(
      withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
    try json.write(to: out.appendingPathComponent("macos-rust-editor.json"))
    print(String(decoding: json, as: UTF8.self))
    return
  }
  let vp: [Double] = try wait {
    let v = try call("observe.ui")["viewport"] as? [Double]
    return v?.count == 4 && v![2] > 10 ? v : nil
  }
  let screen = NSScreen.screens.first { screen in
    guard
      let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber
    else { return false }
    return CGDisplayBounds(CGDirectDisplayID(number.uint32Value)).contains(
      CGPoint(x: rect.midX, y: rect.midY))
  }
  guard let backing = screen?.backingScaleFactor else { throw Failure("No display for window") }
  let deviceViewport = vp.map { $0 * backing }
  let docInfo = try call("observe.document")
  try require(docInfo["path"] as? String == doc.path, "CLI did not open the fixture")
  _ = try call("view.named", #"{"name":"top"}"#)
  _ = try call("view.fit")
  let ui = try call("observe.ui")
  if ui["grid"] as? Bool == true { _ = try call("view.toggle_grid") }
  let marker = cpu ? "software" : "native-gpu"
  let _: Bool = try wait {
    _ = try call("observe.ui")
    guard (try String(contentsOf: log, encoding: .utf8)).contains("CADIO_VIEWPORT \(marker)") else {
      throw Failure("no first frame from \(marker)")
    }
    return true
  }
  let frame = NSWindow.contentRect(
    forFrameRect: CGRect(origin: .zero, size: rect.size),
    styleMask: [.titled, .resizable, .closable, .miniaturizable])
  let title = rect.height - frame.height
  let midX = vp[0] + vp[2] / 2
  let midY = title + vp[1] + vp[3] / 2
  // The Z-up orthographic top view looks down the bore. Normals and dimensions are
  // independent of the displayed pixels. The bore, cap, outside and HUD are sampled separately.
  guard let camera = ui["camera"] as? Object, let distanceToTarget = camera["distance"] as? Double
  else { throw Failure("no camera") }
  let scale = vp[3] / (2 * tan(35 * Double.pi / 360) * distanceToTarget)
  let faceX = midX + 8 * scale
  let bgX = vp[0] + vp[2] * 0.05
  let bgY = title + vp[1] + vp[3] * 0.12
  func shot(_ suffix: String) throws -> CGImage {
    let path = out.appendingPathComponent("\(marker)-\(suffix).png")
    if fm.fileExists(atPath: path.path) { try fm.removeItem(at: path) }
    // Some releases return a nonzero status even after writing the window.
    // Always decode a new file. An old screenshot can never satisfy a retry.
    do {
      _ = try execute(
        URL(fileURLWithPath: "/usr/sbin/screencapture"), ["-x", "-o", "-l", String(id), path.path])
    } catch { if !fm.fileExists(atPath: path.path) { throw error } }
    guard let data = try? Data(contentsOf: path), let rep = NSBitmapImageRep(data: data),
      let image = rep.cgImage
    else { throw Failure("no captured AppKit window") }
    return image
  }
  fputs("Window \(id) \(rect), viewport \(vp), title \(title), cap at \(faceX),\(midY)\n", stderr)
  func clearPointerAtBore(_ x: Double, _ y: Double) throws {
    try click(events.fileHandleForWriting, id, x, y)
    let _: Bool = try wait {
      let ui = try call("observe.ui")
      return ui["preselect"] is NSNull && (ui["selection"] as? [Object])?.isEmpty == true
        ? true : nil
    }
  }
  if !pixelsOnly { try clearPointerAtBore(midX, midY) }
  let pixels: ([Int], [Int], [Int], Int) = try wait {
    let image = try shot("plate")
    func at(_ x: CGFloat, _ y: CGFloat) throws -> [Int] {
      try sample(
        image, x * CGFloat(image.width) / rect.width, y * CGFloat(image.height) / rect.height)
    }
    let hole = try at(midX, midY)
    let outside = try at(bgX, bgY)
    let cap = try at(faceX, midY)
    // On Metal the sheet is visible through the bore with a soft contact shadow.
    let clear = cpu ? distance(hole, outside) <= 12 : zip(hole.prefix(3), outside.prefix(3)).allSatisfy {
      Double($0) >= 0.68 * Double($1) - 3 && Double($0) <= 0.86 * Double($1) + 3
    }
    guard clear && distance(cap, outside) > 32 && distance(cap, hole) > 12 else {
      throw Failure(
        "unexpected pixels: bore \(hole), outside \(outside), cap \(cap), vp \(vp), title \(title)")
    }
    // Sample the orientation gizmo at the upper right of the GPU surface.
    // Looking up the label in the element tree cannot detect occluded glyphs.
    var hudInk = 0
    for y in stride(from: 16, to: 92, by: 2) {
      for x in stride(from: 16, to: 92, by: 2) {
        if distance(try at(vp[0] + vp[2] - Double(x), title + vp[1] + Double(y)), outside) > 20 {
          hudInk += 1
        }
      }
    }
    guard hudInk > 3 else { throw Failure("Orientation gizmo did not appear over the viewport") }
    return (hole, outside, cap, hudInk)
  }
  if pixelsOnly {
    let report: Object = [
      "backend": marker, "productWindow": true, "viewportPoints": vp, "bore": pixels.0,
      "background": pixels.1, "cap": pixels.2, "hudInkSamples": pixels.3,
    ]
    let json = try JSONSerialization.data(
      withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try json.write(to: out.appendingPathComponent(marker + "-product.json"))
    print(String(decoding: json, as: UTF8.self))
    return
  }
  if !cpu {
    try events.fileHandleForWriting.write(contentsOf: Data("surface \(id) \(vp[2]) \(vp[3])\n".utf8))
    let _: Bool = try wait {
      (try String(contentsOf: log, encoding: .utf8)).contains("CADIO_PROBE IOSurface=true") ? true : nil
    }
  }
  try click(events.fileHandleForWriting, id, faceX, midY)
  let selection: [Object] = try wait {
    let picks = try call("observe.ui")["selection"] as? [Object] ?? []
    return picks.first?["entity"] as? String == "f1" && picks.first?["kind"] as? String == "face"
      ? picks : nil
  }
  let selectedCap: [Int] = try wait {
    let selected = try shot("selected")
    let rgba = try sample(
      selected, faceX * CGFloat(selected.width) / rect.width,
      midY * CGFloat(selected.height) / rect.height)
    return distance(rgba, pixels.2) > 3 ? rgba : nil
  }
  // Keep the input ray inside the bore while avoiding the selected face's center gizmo.
  try click(events.fileHandleForWriting, id, midX-2.5*scale, midY+1.8*scale)
  let _: Bool = try wait {
    (try call("observe.ui")["selection"] as? [Object])?.isEmpty == true ? true : nil
  }
  if !cpu {
    let output = try String(contentsOf: log, encoding: .utf8)
    try require(
      output.contains("CADIO_VIEWPORT id-pick Some((\"f1\",")
        && output.contains("CADIO_VIEWPORT id-pick None edge=false"),
      "native clicks did not resolve through the GPU identity buffer")
  }
  try events.fileHandleForWriting.write(
    contentsOf: Data("size \(id) \(rect.width-96) \(rect.height-title-72)\n".utf8))
  let resized: [Double] = try wait {
    guard let v = try call("observe.ui")["viewport"] as? [Double], v.count == 4, v[2] < vp[2] - 60,
      v[3] < vp[3] - 40
    else { throw Failure("viewport did not follow a native resize") }
    return v
  }
  let afterRect = try window(bin.processIdentifier).1
  try clearPointerAtBore(resized[0] + resized[2] / 2, title + resized[1] + resized[3] / 2)
  let resizedPair: ([Int], [Int]) = try wait {
    let img = try shot("resized")
    func at(_ x: Double, _ y: Double) throws -> [Int] {
      try sample(
        img, x * CGFloat(img.width) / afterRect.width, y * CGFloat(img.height) / afterRect.height)
    }
    let x = resized[0] + resized[2] / 2
    let y = title + resized[1] + resized[3] / 2
    let hole = try at(x, y)
    let cap = try at(x + 8 * scale * resized[3] / vp[3], y)
    guard distance(hole, pixels.0) <= 12 && distance(cap, pixels.2) <= 24 else {
      throw Failure("resized bore \(hole) and cap \(cap) differ from \(pixels.0), \(pixels.2)")
    }
    return (hole, cap)
  }
  let report: Object = [
    "backend": marker, "appKitEvents": true, "viewportPoints": vp, "viewportPixels": deviceViewport,
    "viewportIOSurfaceVerified": !cpu, "pixelRatio": backing, "bore": pixels.0, "background": pixels.1, "cap": pixels.2,
    "selectedCap": selectedCap, "selected": selection, "clearedAtBore": true,
    "resizedViewportPoints": resized, "resizedCap": resizedPair.1, "resizedBore": resizedPair.0,
    "hudInkSamples": pixels.3,
  ]
  let json = try JSONSerialization.data(
    withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
  try json.write(to: out.appendingPathComponent(marker + ".json"))
  print(String(decoding: json, as: UTF8.self))
  print("Artifacts:", out.path)
}
do { try run() } catch {
  fputs("FAIL: \(error)\n", stderr)
  exit(1)
}
