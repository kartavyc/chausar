import AppKit
import Contacts

@main
struct MacDesk {
  @MainActor static func main() async {
    let desk = Desk()
    let messages = MessagesAutomation()
    let personal = PersonalDesk(
      review: reviewPersonal, recipient: messages.recipient, send: messages.send,
      locate: { try await OneShotLocation(window: $0).fix() })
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
      let output = await handle(input) { request in
        if request.action.personal { return try await personal.run(request) }
        return try await desk.run(request, approve: approve, perform: perform)
      }
      if let output, let data = try? JSONSerialization.data(withJSONObject: output) {
        FileHandle.standardOutput.write(data + Data([10]))
      }
    }
  }

  @MainActor static func approve(_ review: Reviewed) -> Bool {
    let instruction = review.action.description
      + (review.action.writes
        ? "\nReview the full text below."
        : "\nResults go to the requesting workspace and may reach its AI.")
    let button = review.action == .draft ? "Open draft" : review.action == .add ? "Add note" : "Share once"
    return showReview(instruction, review.details, button: button) {
      review.deadline - ProcessInfo.processInfo.systemUptime
    } != nil
  }

  @MainActor static func reviewPersonal(
    _ review: PersonalReview, _ window: ReviewWindow
  ) -> PersonalDecision {
    let paste: Bool
    if case .messages = review { paste = true } else { paste = false }
    guard let text = showReview(
      review.instruction, review.details, button: review.button, paste: paste,
      remaining: { window.remaining })
    else { return .cancel }
    return paste ? .shareExcerpt(text) : .approve
  }

  @MainActor private static func showReview(
    _ instruction: String, _ details: String, button: String, paste: Bool = false,
    remaining: () -> TimeInterval
  ) -> String? {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let alert = NSAlert()
    alert.messageText = "Chausar · Mac Desk"
    alert.informativeText = instruction
    var excerpt: NSTextView?
    if paste || !details.isEmpty {
      let scroll = NSTextView.scrollableTextView()
      scroll.frame.size = NSSize(width: 450, height: 190)
      guard let text = scroll.documentView as? NSTextView else { return nil }
      text.isEditable = paste
      text.isRichText = false
      text.importsGraphics = false
      text.isAutomaticQuoteSubstitutionEnabled = false
      text.isAutomaticDashSubstitutionEnabled = false
      text.isAutomaticTextReplacementEnabled = false
      text.isAutomaticSpellingCorrectionEnabled = false
      text.isAutomaticLinkDetectionEnabled = false
      text.isAutomaticDataDetectionEnabled = false
      text.isContinuousSpellCheckingEnabled = false
      text.isGrammarCheckingEnabled = false
      text.smartInsertDeleteEnabled = false
      text.textContainerInset = NSSize(width: 8, height: 8)
      text.font = NSFont.systemFont(ofSize: 14)
      text.string = details
      alert.accessoryView = scroll
      excerpt = text
    }
    let cancel = alert.addButton(withTitle: "Cancel")
    cancel.keyEquivalent = "\u{1b}"
    let accept = alert.addButton(withTitle: button)
    accept.keyEquivalent = ""
    alert.window.defaultButtonCell = nil
    if paste { alert.window.initialFirstResponder = excerpt }
    let remaining = remaining()
    guard remaining > 0 else { return nil }
    let timer = Timer(timeInterval: remaining, repeats: false) { _ in
      MainActor.assumeIsolated { NSApp.abortModal() }
    }
    RunLoop.main.add(timer, forMode: .modalPanel)
    defer { timer.invalidate() }
    app.activate(ignoringOtherApps: true)
    guard alert.runModal() == .alertSecondButtonReturn else { return nil }
    return excerpt?.string ?? ""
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
