// No AppKit, Contacts, Mail or Notes. This AppleScript only echoes typed, invented data.
import Foundation

@main struct Checks {
  @MainActor static func main() async throws {
    var now = 100.0
    let desk = Desk(now: { now })
    let invalid: [(String, Object)] = [
      ("send_mail", [:]), ("search_contacts", ["query": " "]), ("search_mail", ["query": "x"]),
      ("search_mail", ["query": 123]), ("search_contacts", ["query": "Ada", "limit": 1000]),
      ("search_notes", ["query": "Ada\u{202e}hidden"]), ("read_mail", ["id": "1"]),
      ("read_note", ["id": "native-id"]), ("add_note", ["title": "new\nline", "body": "text"]),
      ("add_note", ["title": "Title", "body": String(repeating: "a", count: 4001)]),
      (
        "open_mail_draft",
        ["to": "demo@example.org", "subject": "Hi\nBcc: x@example.org", "body": "hello"]
      ),
      (
        "open_mail_draft",
        ["to": "demo@example.org", "subject": "Hi", "body": "hello", "send": true]
      ),
      ("open_mail_draft", ["to": "a@example.org,b@example.org", "subject": "Hi", "body": "hello"]),
      ("open_mail_draft", ["to": "mailto:a@example.org?bcc=b", "subject": "Hi", "body": "hello"]),
      ("open_mail_draft", ["to": "a..b@example.org", "subject": "Hi", "body": "hello"]),
      ("read_mac_messages", ["all": true]), ("get_current_location", ["cache": true]),
      ("send_mac_message", ["to": "+1 (202) 555-0100", "text": "Hi"]),
      ("send_mac_message", ["to": "a@example.org,b@example.org", "text": "Hi"]),
      ("send_mac_message", ["to": "+12025550100", "text": " \n "]),
      ("send_mac_message", ["to": "a@example.org", "text": "Hi\u{202e}there"]),
      ("send_mac_message", ["to": "a@example.org", "text": String(repeating: "😀", count: 2001)]),
      ("send_mac_message", ["to": "a@example.org", "text": "Hi", "approved": true]),
    ]
    for (name, args) in invalid {
      let response = await handle([
        "id": 1, "method": "tools/call", "params": ["name": name, "arguments": args] as Object,
      ]) { _ in
        fatalError("Rejected input reached a tool")
      }
      precondition((response?["result"] as? Object)?["isError"] as? Bool == true)
    }
    func request(_ action: Action, _ args: [String: String]) throws -> Request {
      try Request(["name": action.rawValue, "arguments": args])
    }
    let contacts = try request(.contacts, ["query": "Ada"])
    let contactRows = try await desk.run(contacts, approve: { $0.details.contains("Ada") }) { _ in
      Array(repeating: ["Ada", "ada@example.org", "+12025550123"], count: 12)
    }
    precondition((contactRows["matches"] as? [Object])?.count == 10)
    let draft = try request(
      .draft,
      ["to": "demo+test@example.org", "subject": "Hi", "body": "line 1\n\"quoted\" & <script>"])
    let add = try request(.add, ["title": "Title & tea", "body": "<img src='fake'>\nSecond"])
    for req in [draft, add, contacts] {
      let no = try? await desk.run(req, approve: { _ in false }) { _ in fatalError("Cancelled") }
      precondition(no == nil)
      let late = try? await desk.run(
        req,
        approve: { _ in
          now += 81
          return true
        }
      ) { _ in fatalError("Expired") }
      precondition(late == nil)
    }
    let drafted = try await desk.run(
      draft,
      approve: {
        $0.details.contains(draft["to"]) && $0.details.contains(draft["subject"])
          && $0.details.contains(draft["body"])
      }
    ) { r in
      precondition(r.arguments == ["demo+test@example.org", "Hi", draft["body"]])
      return [["opened"]]
    }
    precondition(drafted["opened"] as? Bool == true && drafted["sent"] as? Bool == false)
    _ = try await desk.run(add, approve: { $0.details.contains("<img") }) { r in
      precondition(
        r.arguments[0].contains("&lt;img") && !r.arguments[0].contains("<img")
          && r.arguments[0].contains("&amp;"))
      return [["added"]]
    }
    for search in [Action.notes, .mail] {
      let fields =
        search == .notes
        ? ["native-id", "Summer plan"] : ["203", "Summer plan", "Test <test@example.org>"]
      let found = try await desk.run(request(search, ["query": "Summer"]), approve: { _ in true }) {
        _ in [fields, ["bad", "Unrelated"]]
      }
      let matches = found["matches"] as! [[String: String]]
      precondition(matches.count == 1 && !matches[0].values.contains(fields[0]))
      let key = ["id": matches[0]["id"]!]
      let read = try request(search == .notes ? .note : .message, key)
      let other = try request(search == .notes ? .message : .note, key)
      let wrong = try? await desk.run(other, approve: { _ in fatalError("Wrong app") }) { _ in
        fatalError()
      }
      precondition(wrong == nil)
      let body = try await desk.run(read, approve: { $0.details.contains("Summer plan") }) { r in
        precondition(r.arguments == fields)
        return [fields + [String(repeating: "a", count: 8001)]]
      }
      precondition((body["text"] as? String)?.count == 8000 && body["truncated"] as? Bool == true)
      let changed = try? await desk.run(read, approve: { _ in true }) { _ in
        [["other", "Different", "no"]]
      }
      precondition(changed == nil)
      now += 601
      let old = try? await desk.run(read, approve: { _ in fatalError("Stale") }) { _ in fatalError()
      }
      precondition(old == nil)
    }
    let echo = NSAppleScript(
      source: """
        on performrequest(taskName, a, b, c)
          if taskName is "check_access" then return {{"ok"}}
          return {{taskName, a, b, c}}
        end performrequest
        """)!
    let review = Reviewed(
      request: draft, identity: [], deadline: ProcessInfo.processInfo.systemUptime + 60)
    let response = try invoke(echo, name: "Test", review: review)
    precondition(response == [[draft.action.rawValue] + review.arguments])
    try await checkPersonalActions()
    print(
      "Verified ten actions with synthetic fixtures, including \(invalid.count) invalid inputs, approval expiry, changed recipients, fresh fixes and typed Apple event arguments."
    )
  }
}
