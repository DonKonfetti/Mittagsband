// Beendet sich erfolgreich, wenn der Prozess ein sichtbares Programmfenster hat (macOS).
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
let found = list.contains { window in
    guard window[kCGWindowOwnerPID as String] as? Int == pid,
        let bounds = window[kCGWindowBounds as String] as? [String: Any],
        let width = bounds["Width"] as? Double, let height = bounds["Height"] as? Double
    else { return false }
    return width >= 800 && height >= 600
}
exit(found ? 0 : 1)
