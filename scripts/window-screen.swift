// Gives GitHub's Mac a screen that a window of 1440 points fits on. It starts with 1024 x 768.
import CoreGraphics

let screen = CGMainDisplayID()
let modes = (CGDisplayCopyAllDisplayModes(screen, nil) as? [CGDisplayMode]) ?? []
print(modes.map { "\($0.width)x\($0.height)" }.joined(separator: " "))
let fits = modes.filter { $0.width >= 1440 && $0.height >= 1000 }.min { $0.width * $0.height < $1.width * $1.height }
if let mode = fits {
    var change: CGDisplayConfigRef?
    CGBeginDisplayConfiguration(&change)
    CGConfigureDisplayWithDisplayMode(change, screen, mode, nil)
    print("now \(mode.width)x\(mode.height):", CGCompleteDisplayConfiguration(change, .forSession).rawValue)
} else {
    print("no larger one")
}
