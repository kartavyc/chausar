// A tiny window for the computer-control tests: a text field, a button and a label.
// It never takes focus on its own, so it does not interrupt whoever is using the Mac.
import AppKit

final class Delegate: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    let label = NSTextField(labelWithString: "Waiting")
    let field = NSTextField(string: "")
    func applicationDidFinishLaunching(_ n: Notification) {
        window = NSWindow(contentRect: NSRect(x: 40, y: 40, width: 320, height: 140), styleMask: [.titled], backing: .buffered, defer: false)
        window.title = "Fixture notes"
        field.frame = NSRect(x: 20, y: 90, width: 280, height: 24)
        field.placeholderString = "Note"
        let button = NSButton(title: "Say hello", target: self, action: #selector(hello))
        button.frame = NSRect(x: 20, y: 50, width: 120, height: 30)
        label.frame = NSRect(x: 20, y: 16, width: 280, height: 20)
        for v in [field, button, label] as [NSView] { window.contentView?.addSubview(v) }
        window.orderFrontRegardless()
    }
    @objc func hello() { label.stringValue = "Hello " + field.stringValue }
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let d = Delegate()
app.delegate = d
app.run()
