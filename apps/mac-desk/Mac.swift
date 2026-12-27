import AppKit
import Contacts

@main
struct MacDesk {
  @MainActor static func main() async {
    let desk = Desk()
    while let line = readLine() {
      guard line.utf8.count <= 65536,
        let input = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? Object
      else {
        print(
          #"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Expected a small JSON request."}}"#
        )
        fflush(stdout)
        continue
      }
      let output = await handle(input) {
        try await desk.run($0, approve: approve, perform: perform)
      }
      if let output, let data = try? JSONSerialization.data(withJSONObject: output) {
        FileHandle.standardOutput.write(data + Data([10]))
      }
    }
  }

  @MainActor static func approve(_ review: Reviewed) -> Bool {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let alert = NSAlert()
    alert.messageText = "Chausar · Mac Desk"
    alert.informativeText =
      review.action.description
      + (review.action.writes
        ? "\nReview the full text below."
        : "\nResults go to the requesting workspace and may reach its AI.")
    let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 450, height: 190))
    scroll.hasVerticalScroller = true
    let text = NSTextView(frame: NSRect(origin: .zero, size: scroll.contentSize))
    text.isEditable = false
    text.isRichText = false
    text.isVerticallyResizable = true
    text.isHorizontallyResizable = false
    text.autoresizingMask = [.width]
    text.textContainer?.widthTracksTextView = true
    text.textContainerInset = NSSize(width: 8, height: 8)
    text.font = NSFont.systemFont(ofSize: 14)
    text.string = review.details
    scroll.documentView = text
    alert.accessoryView = scroll
    alert.addButton(withTitle: "Cancel")
    alert.addButton(
      withTitle: review.action == .draft
        ? "Open draft" : review.action == .add ? "Add note" : "Share once")
    let remaining = review.deadline - ProcessInfo.processInfo.systemUptime
    guard remaining > 0 else { return false }
    let timer = Timer(timeInterval: remaining, repeats: false) { _ in
      MainActor.assumeIsolated { NSApp.abortModal() }
    }
    RunLoop.main.add(timer, forMode: .modalPanel)
    defer { timer.invalidate() }
    app.activate(ignoringOtherApps: true)
    return alert.runModal() == .alertSecondButtonReturn
  }

  @MainActor static func perform(_ review: Reviewed) async throws -> Rows {
    if review.action == .contacts {
      let store = CNContactStore()
      do {
        guard try await store.requestAccess(for: .contacts),
          ProcessInfo.processInfo.systemUptime < review.deadline
        else {
          throw Problem("Contacts access declined or review expired.")
        }
        let keys =
          [
            CNContactGivenNameKey, CNContactFamilyNameKey, CNContactOrganizationNameKey,
            CNContactEmailAddressesKey, CNContactPhoneNumbersKey,
          ] as [CNKeyDescriptor]
        let req = CNContactFetchRequest(keysToFetch: keys)
        req.predicate = CNContact.predicateForContacts(matchingName: review.request["query"])
        var rows = Rows()
        try store.enumerateContacts(with: req) { c, stop in
          let name = [c.givenName, c.familyName].filter { !$0.isEmpty }.joined(separator: " ")
          rows.append([
            name.isEmpty ? c.organizationName : name,
            c.emailAddresses.first?.value as String? ?? "",
            c.phoneNumbers.first?.value.stringValue ?? "",
          ])
          if rows.count == 10 { stop.pointee = true }
        }
        return rows
      } catch {
        throw Problem("Check Contacts access in Privacy & Security on this Mac, then try again.")
      }
    }
    let name =
      review.action == .add || review.action == .note || review.action == .notes ? "Notes" : "Mail"
    guard let url = Bundle.main.url(forResource: name, withExtension: "scpt"),
      let script = NSAppleScript(contentsOf: url, error: nil)
    else {
      throw Problem("Rebuild Mac Desk. Its \(name) helper could not be loaded.")
    }
    return try invoke(script, name: name, review: review)
  }
}
