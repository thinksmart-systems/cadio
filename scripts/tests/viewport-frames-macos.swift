// Print the monotonic arrival time when the central model pixels change in one Cadio window.
// This helper never captures the desktop, writes pixels to disk, or reads other windows.
import AppKit
import CoreMedia
import CoreVideo
import ScreenCaptureKit
import Foundation

final class Frames: NSObject, SCStreamOutput {
    var last: UInt64?
    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, let buffer = sample.imageBuffer else { return }
        let received = DispatchTime.now().uptimeNanoseconds
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let bytes = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else { return }
        let w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer), row = CVPixelBufferGetBytesPerRow(buffer)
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
