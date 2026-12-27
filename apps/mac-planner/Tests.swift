import Foundation

// Compile without Mac.swift or EventKit. No permission prompt or personal data is involved.
@main struct Checks {
  @MainActor static func main() async {
    let valid: [String: [String: String]] = [
      "list_events": ["start": "2026-08-05T09:00:00+05:30", "end": "2026-08-05T11:00:00+05:30"],
      "add_event": [
        "title": "Review", "start": "2026-08-05T09:00:00Z", "end": "2026-08-05T11:00:00Z",
      ],
      "add_reminder": ["title": "Pack", "due": "2026-08-05T09:00:00.000Z"],
      "list_reminders": [:],
      "complete_reminder": ["title": "Pack", "id": "r1"],
    ]
    let invalid: [(String, [String: String])] = [
      ("add_reminder", ["title": "Pack", "due": "2026-08-05T09:00:00Ztomorrow"]),
      ("unknown", [:]),
      ("list_events", ["start": "2026-08-05T09:00:00Z", "end": "2026-08-05T08:00:00Z"]),
      ("list_events", ["start": "2026-08-05T09:00:00Z", "end": "2026-09-05T09:00:00Z"]),
      ("add_event", ["title": "Review"]),
      ("add_reminder", ["title": "\nHidden"]),
      ("add_reminder", ["title": "Call", "due": "yesterday"]),
      ("complete_reminder", ["id": "r1"]),
      ("list_reminders", ["account": "all"]),
    ]
    var calls = 0
    func call(_ name: String, _ input: [String: String]) async -> Bool {
      let body: Object = [
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": ["name": name, "arguments": input] as Object,
      ]
      let result = await handle(body) { request in
        calls += 1
        precondition(request.action.rawValue == name)
        try request.checkTime()
        return ["ok": true]
      }
      return (result?["result"] as? Object)?["isError"] as? Bool == false
    }
    for (name, input) in valid {
      let ok = await call(name, input)
      precondition(ok)
    }
    for (name, input) in invalid {
      let ok = await call(name, input)
      precondition(!ok)
    }
    precondition(calls == valid.count)
    print("Verified \(valid.count) tool requests and \(invalid.count) rejections.")
  }
}
