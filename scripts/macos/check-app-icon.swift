// Compare the Finder icon with the running bundled application after rendering
// its first frame. This probes only a newly launched, isolated QA instance.
import AppKit
import Foundation

func fail(_ message: String) -> Never {
    fputs("Icon smoke test: \(message)\n", stderr)
    exit(1)
}

guard CommandLine.arguments.count == 4 else {
    fail("usage: check-app-icon <app> <fixture> <work-directory>")
}
let appURL = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let fixture = CommandLine.arguments[2]
let work = URL(fileURLWithPath: CommandLine.arguments[3])
let screenshot = work.appendingPathComponent("live.png")
guard !FileManager.default.fileExists(atPath: screenshot.path),
      NSImage(contentsOf: appURL.appendingPathComponent("Contents/Resources/NefKon.icns")) != nil else {
    fail("missing bundle icon or non-empty work directory")
}

func raster(_ image: NSImage) -> Data {
    let n = 128
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: n, pixelsHigh: n,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: n * 4, bitsPerPixel: 32)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    image.draw(in: NSRect(x: 0, y: 0, width: n, height: n), from: .zero,
        operation: .copy, fraction: 1)
    NSGraphicsContext.restoreGraphicsState()
    return Data(bytes: rep.bitmapData!, count: n * n * 4)
}
let finder = raster(NSWorkspace.shared.icon(forFile: appURL.path))
let config = NSWorkspace.OpenConfiguration()
config.createsNewApplicationInstance = true
config.arguments = ["--settings-dir", work.appendingPathComponent("settings").path,
    "--capture-size=1620x1050", "--capture-ui", screenshot.path,
    "--view=single", fixture]
var app: NSRunningApplication?
var launchError: Error?
var launchDone = false
NSWorkspace.shared.openApplication(at: appURL, configuration: config) { instance, error in
    app = instance
    launchError = error
    launchDone = true
}
func waitFor(_ seconds: Double, _ condition: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(seconds)
    while !condition() && Date() < deadline {
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
    }
    return condition()
}

guard waitFor(10, { launchDone }), let instance = app else {
    fail("unable to launch app: \(String(describing: launchError))")
}
guard instance.bundleURL?.resolvingSymlinksInPath() == appURL else {
    fail("unexpected application instance")
}
func finish(_ error: String?) -> Never {
    if !instance.isTerminated {
        instance.terminate()
        if !waitFor(10, { instance.isTerminated }) {
            instance.forceTerminate() // Only the isolated instance launched above.
            _ = waitFor(2, { instance.isTerminated })
            fail("test instance did not quit normally")
        }
    }
    if let error { fail(error) }
    if !instance.isTerminated { fail("test instance is still running") }
    exit(0)
}

guard waitFor(25, { NSImage(contentsOf: screenshot) != nil || instance.isTerminated }),
      !instance.isTerminated, NSImage(contentsOf: screenshot) != nil else {
    finish("first frame capture timed out")
}
// Compare the same system rendering at a fixed size; icon services may apply
// a platform-specific treatment to the raw ICNS so that comparison is not used.
for sample in 1...3 {
    guard let image = instance.icon else { finish("running icon unavailable") }
    let candidate = raster(image)
    let total = zip(finder, candidate).reduce(0) { $0 + abs(Int($1.0) - Int($1.1)) }
    let mean = Double(total) / Double(finder.count)
    print("Finder/running icon sample \(sample), mean channel difference: \(mean)")
    if mean > 1 { finish("running icon does not match Finder icon") }
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.25))
}
finish(nil)
