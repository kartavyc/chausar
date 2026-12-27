import Foundation

typealias Object = [String: Any]
typealias Rows = [[String]]

struct Problem: Error {
  let message: String
  init(_ message: String) { self.message = message }
}

enum Action: String, CaseIterable {
  case contacts = "search_contacts"
  case notes = "search_notes"
  case note = "read_note"
  case add = "add_note"
  case mail = "search_mail"
  case message = "read_mail"
  case draft = "open_mail_draft"
  case readMessages = "read_mac_messages"
  case sendMessage = "send_mac_message"
  case location = "get_current_location"

  var description: String {
    switch self {
    case .contacts:
      "Find up to 10 Mac contacts by name. Share names, the first email and first phone number."
    case .notes:
      "Search the first 100 Apple Notes titles. Share up to 10 matching titles and IDs. Excludes locked and shared notes."
    case .note:
      "Share up to 8,000 characters of one private, unlocked note using an ID from search_notes."
    case .add:
      "Add one plain text note to the default account’s default folder in Notes. It may sync to other devices."
    case .mail:
      "Search the first 100 inbox messages across accounts by subject or sender. Share up to 10 subjects, senders and IDs."
    case .message:
      "Share up to 8,000 characters of one inbox message using an ID from search_mail. No attachments."
    case .draft:
      "Open an editable message in Apple Mail for one recipient. Nothing is sent. Drafts may sync to your mail account."
    case .readMessages:
      "Ask the owner to paste and share recent text selected from one Messages conversation."
    case .sendMessage:
      "Send exact text to an existing one-to-one iMessage recipient. The owner must review the verified address and full text on the Mac. If unconfirmed, check Messages before retrying."
    case .location:
      "Share one fresh location fix from this Mac after local approval. Ask again for another fix and do not save the result."
    }
  }

  var fields: [String] {
    switch self {
    case .contacts, .notes, .mail: ["query"]
    case .note, .message: ["id"]
    case .draft: ["to", "subject", "body"]
    case .sendMessage: ["to", "text"]
    case .readMessages, .location: []
    case .add: ["title", "body"]
    }
  }

  var writes: Bool { self == .draft || self == .add || self == .sendMessage }
  var personal: Bool { self == .readMessages || self == .sendMessage || self == .location }

  var descriptor: Object {
    var properties = Object()
    for key in fields {
      properties[key] =
        [
          "type": "string", "minLength": key == "query" ? 2 : 1,
          "maxLength": limit(key),
        ] as Object
    }
    return [
      "name": rawValue,
      "description": description + " Requires approval on the Mac."
        + (personal ? "" : " Search IDs expire after ten minutes or a restart."),
      "inputSchema": [
        "type": "object", "properties": properties, "required": fields,
        "additionalProperties": false,
      ] as Object,
      "annotations": ["readOnlyHint": !writes],
    ]
  }
}

func limit(_ key: String) -> Int {
  switch key {
  case "query": 120
  case "body", "text": 4_000
  case "to": 254
  case "id": 36
  default: 200
  }
}

func safe(_ text: String, lines: Bool = false) -> Bool {
  let single = lines ? text.replacingOccurrences(of: "\n", with: "") : text
  return single.rangeOfCharacter(from: .controlCharacters.union(.newlines)) == nil
}

private func mailbox(_ value: String) -> Bool {
  guard let at = value.firstIndex(of: "@") else { return false }
  let local = value[..<at]
  return local.count <= 64 && !local.contains("..") && !local.hasPrefix(".")
    && !local.hasSuffix(".")
    && value.wholeMatch(
      of:
        #/[A-Za-z0-9._+-]+@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+/#
    ) != nil
}

struct Request {
  let action: Action
  private let input: [String: String]

  init(_ params: Object) throws {
    guard let name = params["name"] as? String, let action = Action(rawValue: name)
    else { throw Problem("Choose a Mac Desk action and supply only its required fields.") }
    let supplied = params["arguments"]
    let args = supplied == nil && action.fields.isEmpty ? [:] : supplied as? [String: String]
    guard let values = args, Set(action.fields) == Set(values.keys)
    else { throw Problem("Choose a Mac Desk action and supply only its required fields.") }
    for (key, value) in values {
      let visible = value.trimmingCharacters(in: .whitespacesAndNewlines)
      let multiline = key == "body" || key == "text"
      let length = key == "text" ? value.utf16.count : value.unicodeScalars.count
      guard !visible.isEmpty, length <= limit(key),
        safe(value, lines: multiline), multiline || visible == value,
        key != "query" || visible.count >= 2,
        key != "to" || mailbox(value) || (action == .sendMessage && internationalNumber(value)),
        key != "id" || UUID(uuidString: value) != nil
      else {
        if action == .sendMessage && key == "to" {
          throw Problem("Enter one iMessage email address or a phone number with its country code.")
        }
        if action == .sendMessage {
          throw Problem("Use a nonempty plain text message of up to 4,000 text units.")
        }
        throw Problem("Check the \(key) field. Use plain text and only one email address.")
      }
    }
    self.action = action
    input = values
  }
  subscript(_ key: String) -> String { input[key] ?? "" }

  var noteHTML: String {
    func escape(_ s: String) -> String {
      s.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
        .replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\n", with: "<br>")
    }
    return "<div><b>\(escape(self["title"]))</b></div><div>\(escape(self["body"]))</div>"
  }
}

private func internationalNumber(_ value: String) -> Bool {
  value.wholeMatch(of: #/\+[1-9][0-9]{6,14}/#) != nil
}

struct Reviewed {
  let request: Request
  let identity: [String]
  let deadline: TimeInterval
  var action: Action { request.action }
  var details: String {
    switch action {
    case .add: "Title\n\(request["title"])\n\nNote\n\(request["body"])"
    case .draft:
      "To\n\(request["to"])\n\nSubject\n\(request["subject"])\n\nMessage\n\(request["body"])"
    case .message: "From\n\(identity[2])\n\nSubject\n\(identity[1])"
    case .note: "Title\n\(identity[1])"
    default: "Search for\n\(request["query"])"
    }
  }
  var arguments: [String] {
    switch action {
    case .add: [request.noteHTML]
    case .draft: [request["to"], request["subject"], request["body"]]
    case .note, .message: identity
    default: [request["query"]]
    }
  }
}

// Native IDs stay in this process. An owner reviews the same subject and sender
// (or title) that the Mac must return for the exact item the search selected.
@MainActor final class Desk {
  private struct Match {
    let read: Action
    let identity: [String]
    let expires: TimeInterval
  }
  private var matches: [String: Match] = [:]
  private let now: () -> TimeInterval
  init(now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }) {
    self.now = now
  }

  func run(
    _ request: Request, approve: (Reviewed) -> Bool,
    perform: (Reviewed) async throws -> Rows
  ) async throws -> Object {
    let action = request.action
    guard !action.personal else { throw Problem("Choose a supported Mac Desk action.") }
    let deadline = now() + 80
    let expired = Problem("Review expired. Start again from Chausar.")
    matches = matches.filter { $0.value.expires > now() }
    let id = request["id"]
    var identity = [String]()
    if action == .note || action == .message {
      guard let match = matches[id], match.read == action else {
        throw Problem("Search again and use an ID returned for that app.")
      }
      identity = match.identity
    }
    let review = Reviewed(request: request, identity: identity, deadline: deadline)
    guard approve(review) else { throw Problem("Cancelled on the Mac.") }
    guard now() < deadline, id.isEmpty || (matches[id]?.expires ?? 0) > now() else { throw expired }
    let rows = try await perform(review)
    if action.writes {
      let expected = action == .draft ? "opened" : "added"
      guard rows == [[expected]] else {
        throw Problem("Check the Mac app before trying again. The change could not be confirmed.")
      }
      return action == .draft ? ["opened": true, "sent": false] : ["added": true]
    }
    guard now() < deadline else { throw expired }
    if !identity.isEmpty {
      guard rows.count == 1, let row = rows.first, row.count == identity.count + 1,
        Array(row.dropLast()) == identity, let body = row.last
      else { throw Problem("The item changed or is unavailable. Search again.") }
      let excerpt = String(body.unicodeScalars.prefix(8000))
      return ["text": excerpt, "truncated": excerpt.utf8.count < body.utf8.count]
    }
    var results = [Object]()
    for row in rows.prefix(10) {
      guard row.count == (action == .notes ? 2 : 3),
        row.allSatisfy({ safe($0) && $0.utf8.count <= 1024 }),
        !row[0].isEmpty
      else { continue }
      if action == .contacts {
        results.append(["name": row[0], "email": row[1], "phone": row[2]])
        continue
      }
      guard
        row.dropFirst().contains(where: { $0.localizedCaseInsensitiveContains(request["query"]) })
      else { continue }
      let handle = UUID().uuidString
      if matches.count >= 100, let oldest = matches.min(by: { $0.value.expires < $1.value.expires })
      {
        matches[oldest.key] = nil
      }
      matches[handle] = Match(
        read: action == .notes ? .note : .message, identity: row, expires: now() + 600)
      results.append(
        action == .notes
          ? ["title": row[1], "id": handle] : ["subject": row[1], "sender": row[2], "id": handle])
    }
    return ["matches": results]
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
        "serverInfo": ["name": "Mac Desk", "version": "1.0"],
      ] as Object
  case "ping": reply["result"] = Object()
  case "tools/list": reply["result"] = ["tools": Action.allCases.map(\.descriptor)]
  case "tools/call":
    do {
      var result = try await use(Request(params))
      result["untrusted"] = true
      let text = String(decoding: try JSONSerialization.data(withJSONObject: result), as: UTF8.self)
      reply["result"] = ["content": [["type": "text", "text": text]], "isError": false] as Object
    } catch {
      let text =
        (error as? Problem)?.message
        ?? "Check the Mac app before trying again. The change could not be confirmed."
      reply["result"] = ["content": [["type": "text", "text": text]], "isError": true] as Object
    }
  default: reply["error"] = ["code": -32601, "message": "Unknown method"] as Object
  }
  return reply
}
