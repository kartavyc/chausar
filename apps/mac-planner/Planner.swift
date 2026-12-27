import Foundation

typealias Object = [String: Any]

struct Problem: Error {
  let message: String
  init(_ message: String) { self.message = message }
}

enum Action: String, CaseIterable {
  case events = "list_events"
  case addEvent = "add_event"
  case reminders = "list_reminders"
  case addReminder = "add_reminder"
  case complete = "complete_reminder"

  var description: String {
    switch self {
    case .events: "List up to 50 events in one Mac calendar over at most seven days."
    case .addEvent: "Add one timed event with no guests to a Mac calendar."
    case .reminders: "List up to 50 open reminders in a Mac list."
    case .addReminder: "Add a reminder to a Mac list. A due time is optional."
    case .complete: "Complete one open, non-repeating reminder by its ID and exact title."
    }
  }

  var required: [String] {
    switch self {
    case .events: ["start", "end"]
    case .addEvent: ["title", "start", "end"]
    case .reminders: []
    case .addReminder: ["title"]
    case .complete: ["id", "title"]
    }
  }

  var keys: [String] { required + (self == .addReminder ? ["due"] : []) }

  var descriptor: Object {
    var properties = Object()
    for key in keys {
      properties[key] = ["type": "string", "minLength": 1, "maxLength": 256] as Object
      if ["start", "end", "due"].contains(key) {
        properties[key] = [
          "type": "string", "format": "date-time",
          "description": "ISO 8601 with timezone and seconds",
        ]
      }
    }
    let schema: Object = [
      "type": "object", "properties": properties, "required": required,
      "additionalProperties": false,
    ]
    return [
      "name": rawValue,
      "description": description + " The owner chooses the calendar or list on this Mac.",
      "inputSchema": schema,
    ]
  }
}

struct Request {
  let action: Action
  let title: String?
  let id: String?
  let start: Date?
  let end: Date?
  let due: Date?
  let deadline = ProcessInfo.processInfo.systemUptime + 90

  init(_ params: Object) throws {
    guard let name = params["name"] as? String, let action = Action(rawValue: name),
      let values = (params["arguments"] ?? Object()) as? [String: String],
      Set(action.required).isSubset(of: values.keys), Set(values.keys).isSubset(of: action.keys),
      values.values.allSatisfy({
        !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && $0.utf8.count <= 256
          && $0.rangeOfCharacter(from: .controlCharacters) == nil
      })
    else {
      throw Problem("Check the tool, title and required fields.")
    }
    func date(_ key: String) throws -> Date? {
      guard let text = values[key] else { return nil }
      guard
        text.wholeMatch(
          of:
            #/[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]{1,9})?(?:Z|[+-][0-9]{2}:[0-9]{2})/#
        ) != nil
      else {
        throw Problem("Use a date and time with seconds and a time zone.")
      }
      let format = ISO8601DateFormatter()
      if let date = format.date(from: text) { return date }
      format.formatOptions.insert(.withFractionalSeconds)
      guard let date = format.date(from: text) else {
        throw Problem("Use a date and time with seconds and a time zone.")
      }
      return date
    }
    self.action = action
    title = values["title"]
    id = values["id"]
    start = try date("start")
    end = try date("end")
    due = try date("due")
    if let start, let end, end <= start || end.timeIntervalSince(start) > 604800 {
      throw Problem("Choose a positive interval of no more than seven days.")
    }
  }

  func checkTime() throws {
    if ProcessInfo.processInfo.systemUptime >= deadline {
      throw Problem("Review expired. Start again from Chausar.")
    }
  }
}

@MainActor
func handle(_ request: Object, use: (Request) async throws -> Object) async -> Object? {
  guard let id = request["id"] else { return nil }
  var reply: Object = ["jsonrpc": "2.0", "id": id]
  let params = request["params"] as? Object ?? [:]
  switch request["method"] as? String {
  case "initialize":
    let version = params["protocolVersion"] as? String ?? ""
    let supported = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"]
    reply["result"] =
      [
        "protocolVersion": supported.contains(version) ? version : "2025-11-25",
        "capabilities": ["tools": Object()],
        "serverInfo": ["name": "Mac Planner", "version": "1.0"],
      ] as Object
  case "ping": reply["result"] = Object()
  case "tools/list": reply["result"] = ["tools": Action.allCases.map(\.descriptor)]
  case "tools/call":
    do {
      let result = try await use(Request(params))
      let text = String(decoding: try JSONSerialization.data(withJSONObject: result), as: UTF8.self)
      reply["result"] = ["content": [["type": "text", "text": text]], "isError": false] as Object
    } catch {
      let text =
        (error as? Problem)?.message
        ?? "Check Calendar or Reminders before trying again. The change could not be confirmed."
      reply["result"] = ["content": [["type": "text", "text": text]], "isError": true] as Object
    }
  default: reply["error"] = ["code": -32601, "message": "Unknown method"] as Object
  }
  return reply
}
