import Foundation

struct ReviewWindow {
  let deadline: TimeInterval
  let now: () -> TimeInterval

  var remaining: TimeInterval { deadline - now() }

  func requireCurrent() throws {
    guard remaining > 0, !Task.isCancelled else {
      throw Problem("Review expired. Start again from Chausar.")
    }
  }

  static func elapsed() -> TimeInterval {
    let elapsed = origin.duration(to: .now).components
    return Double(elapsed.seconds) + Double(elapsed.attoseconds) / 1e18
  }

  private static let origin = ContinuousClock.now
}

enum PersonalReview {
  case messages
  case recipient(String)
  case send(String, String)
  case location

  var instruction: String {
    switch self {
    case .messages:
      "In Messages, copy the recent text you want to share from one conversation. Paste it here and review it before sharing. The text goes to the requesting workspace and may reach its AI."
    case .recipient:
      "Allow one check for an existing direct iMessage conversation at this address. macOS may ask for Automation access."
    case .send:
      "Review the verified iMessage address and full text. Send once passes this exact text to Messages."
    case .location:
      "Share coordinates, accuracy and the time of one fresh fix from this Mac with the requesting workspace and its AI. macOS may ask for Location Services access."
    }
  }

  var details: String {
    switch self {
    case .recipient(let address): address
    case .send(let address, let text): "To\n\(address)\n\nMessage\n\(text)"
    case .messages, .location: ""
    }
  }

  var button: String {
    switch self {
    case .messages, .location: "Share once"
    case .recipient: "Verify address"
    case .send: "Send once"
    }
  }
}

enum PersonalDecision {
  case cancel
  case approve
  case shareExcerpt(String)
}

struct MessagesRecipient: Equatable {
  let address: String
  let chatID: String
  let participantID: String
  let processID: Int32

  static func directChatID(_ address: String) -> String { "iMessage;-;\(address)" }
}

struct LocationFix {
  let latitude: Double
  let longitude: Double
  let accuracy: Double
  let capturedAt: Date

  func fresh(since start: Date, at now: Date) -> Bool {
    latitude.isFinite && (-90...90).contains(latitude)
      && longitude.isFinite && (-180...180).contains(longitude)
      && accuracy.isFinite && accuracy > 0
      && capturedAt >= start && (0...20).contains(now.timeIntervalSince(capturedAt))
  }

  var result: Object {
    [
      "latitude": latitude, "longitude": longitude, "accuracyMeters": accuracy,
      "capturedAt": ISO8601DateFormatter().string(from: capturedAt),
    ]
  }
}

@MainActor struct PersonalDesk {
  let review: (PersonalReview, ReviewWindow) -> PersonalDecision
  let recipient: (String, ReviewWindow, Bool) async throws -> MessagesRecipient
  let send: (MessagesRecipient, String, ReviewWindow) throws -> Void
  let locate: (ReviewWindow) async throws -> LocationFix
  var now: () -> TimeInterval = ReviewWindow.elapsed
  var date: () -> Date = Date.init

  func run(_ request: Request) async throws -> Object {
    let window = ReviewWindow(deadline: now() + 80, now: now)
    switch request.action {
    case .readMessages:
      guard case .shareExcerpt(let excerpt) = try decide(.messages, window) else {
        throw Problem("Paste and approve the recent Messages text you want to share.")
      }
      guard !excerpt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        excerpt.utf16.count <= limit("text"), !excerpt.contains("\0")
      else { throw Problem("Paste a nonempty excerpt under the 4,000-character limit.") }
      return ["text": excerpt, "source": "user-provided Messages excerpt"]
    case .sendMessage:
      let address = request["to"]
      let text = request["text"]
      try approve(.recipient(address), window)
      let verified = try await recipient(address, window, true)
      try window.requireCurrent()
      guard verified.address == address, verified.chatID == MessagesRecipient.directChatID(address),
        !verified.participantID.isEmpty, verified.participantID.utf8.count <= 1024,
        safe(verified.participantID), verified.processID > 0
      else { throw Problem("Messages could not verify an existing direct iMessage recipient.") }
      try approve(.send(verified.address, text), window)
      let current = try await recipient(address, window, false)
      try window.requireCurrent()
      guard current == verified else {
        throw Problem("The Messages recipient changed. Start a new review.")
      }
      try send(verified, text, window)
      return ["acceptedByMessages": true, "deliveryConfirmed": false]
    case .location:
      try approve(.location, window)
      let start = date()
      let fix = try await locate(window)
      try window.requireCurrent()
      guard fix.fresh(since: start, at: date()) else {
        throw Problem("Location Services did not provide a fresh fix.")
      }
      return fix.result
    default:
      throw Problem("Choose a supported Mac Desk action.")
    }
  }

  private func decide(_ prompt: PersonalReview, _ window: ReviewWindow) throws -> PersonalDecision {
    try window.requireCurrent()
    let decision = review(prompt, window)
    try window.requireCurrent()
    if case .cancel = decision { throw Problem("Cancelled on the Mac.") }
    return decision
  }

  private func approve(_ prompt: PersonalReview, _ window: ReviewWindow) throws {
    guard case .approve = try decide(prompt, window) else {
      throw Problem("Confirm this action on the Mac.")
    }
  }
}
