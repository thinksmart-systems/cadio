// Print the monotonic arrival time when the central model pixels change in one Cadio window.
// This helper never captures the desktop, writes pixels to disk, or reads other windows.
import AppKit
import CoreMedia
import CoreVideo
import ScreenCaptureKit
import Foundation

final class Frames: NSObject, SCStreamOutput {
    var last: UInt64?
    let marker = ProcessInfo.processInfo.environment["CADIO_GLINT_MARKER"] == "1"
    var position: (Int,Int)?

    // A 12-bit sync word and a 20-bit frame ID, followed by their inverse
    // one row below. Reject partially overwritten or rescaled words.
    func decode(_ pixels: UnsafeMutablePointer<UInt8>, _ w: Int, _ h: Int, _ row: Int) -> UInt64? {
        guard w >= 256 && h >= 16 else { return nil }
        func word(_ x: Int, _ y: Int) -> UInt64? {
            if x < 0 || y < 0 || x+248 >= w || y+8 >= h { return nil }
            var bits: UInt64 = 0
            for bit in 0..<32 {
                let i = y*row+(x+bit*8)*4
                let a = pixels[i+1], b = pixels[i+row*8+1]
                guard (a < 40 && b > 215) || (b < 40 && a > 215) else { return nil }
                bits = (bits << 1) | (a > b ? 1 : 0)
                if bit == 11 && bits != 0xA5D { return nil }
            }
            return bits & 0xFFFFF
        }
        if let (x,y) = position, let n = word(x,y) { return n }
        for y in stride(from:h/4, to:h*3/4, by:4) {
            for x in stride(from:0, to:w-248, by:4) {
                if let n = word(x,y) { position = (x,y); return n }
            }
        }
        return nil
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, let buffer = sample.imageBuffer else { return }
        let received = DispatchTime.now().uptimeNanoseconds
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let bytes = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else { return }
        let w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer), row = CVPixelBufferGetBytesPerRow(buffer)
        if marker {
            if let n = decode(bytes,w,h,row), n != last {
                last = n
                FileHandle.standardOutput.write(Data("marker \(received) \(n)\n".utf8))
            }
            return
        }
        var digest: UInt64 = 14695981039346656037
        for y in stride(from:h/3,to:h*2/3,by:4) {
            for x in stride(from:w*2/5,to:w*3/5,by:4) {
                let i = y*row + x*4
                for j in 0..<3 { digest = (digest ^ UInt64(bytes[i+j])) &* 1099511628211 }
            }
        }
        if digest != last {
            last = digest
            FileHandle.standardOutput.write(Data("\(received) \(digest)\n".utf8))
        }
    }
}
@main struct Main {
    @MainActor static func main() async throws {
        _ = NSApplication.shared
        guard CGPreflightScreenCaptureAccess() else { fputs("Screen Recording permission is required for this benchmark.\n", stderr); exit(4) }
        guard CommandLine.arguments.count == 2, let pid = pid_t(CommandLine.arguments[1]) else { exit(2) }
        var chosen: SCWindow?
        for _ in 0..<40 {
           let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
           chosen=content.windows.first(where: {$0.owningApplication?.processID == pid && $0.isOnScreen && $0.windowLayer == 0 && $0.frame.width > 600})
           if chosen != nil { break }
           try await Task.sleep(nanoseconds:150_000_000)
        }
        guard let window=chosen else {
            FileHandle.standardError.write(Data("No capturable window for PID \(pid), preflight=\(CGPreflightScreenCaptureAccess())\n".utf8))
            exit(3)
        }
        fputs("Measuring window \(window.windowID) for PID \(pid), \(window.frame.size)\n", stderr)
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        config.width = Int(window.frame.width); config.height = Int(window.frame.height)
        if ProcessInfo.processInfo.environment["CADIO_GLINT_MARKER"] == "1" {
            config.width = Int(window.frame.width * CGFloat(filter.pointPixelScale))
            config.height = Int(window.frame.height * CGFloat(filter.pointPixelScale))
        }
        config.showsCursor = false
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.minimumFrameInterval = CMTime(value:1,timescale:120)
        config.queueDepth = 3
        let stream = SCStream(filter:filter,configuration:config,delegate:nil)
        let frames = Frames()
        try stream.addStreamOutput(frames,type:.screen,sampleHandlerQueue:DispatchQueue(label:"Cadio viewport samples"))
        try await stream.startCapture()
        while true { try await Task.sleep(nanoseconds:1_000_000_000) }
    }
}
