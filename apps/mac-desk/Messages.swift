import AppKit
import Carbon

@MainActor final class MessagesAutomation {
  private let bundleID = "com.apple.iChat"
  private var script: NSAppleScript?
  private var checkingPermission = false

  func recipient(_ address: String, _ window: ReviewWindow, _ mayPrompt: Bool) async throws
    -> MessagesRecipient
  {
    try window.requireCurrent()
    let pid = try runningProcess()
    try await authorize(pid, window, mayPrompt)
    try requireProcess(pid)
    let script = try loadScript()
    let chatID = MessagesRecipient.directChatID(address)
    let reply = try call(
      script, "verify_direct", [chatID], window, pid,
      failure: "Messages could not verify an existing direct iMessage recipient.")
    try window.requireCurrent()
    guard reply.descriptorType == typeAEList, reply.numberOfItems == 3,
      reply.atIndex(1)?.stringValue == chatID, reply.atIndex(2)?.stringValue == address,
      let participantID = reply.atIndex(3)?.stringValue
    else { throw Problem("Messages could not verify an existing direct iMessage recipient.") }
    return MessagesRecipient(
      address: address, chatID: chatID, participantID: participantID, processID: pid)
  }

  func send(_ target: MessagesRecipient, _ text: String, _ window: ReviewWindow) throws {
    let failure = "Messages did not confirm the send. Check the conversation before trying again."
    let script = try loadScript()
    let reply = try call(
      script, "send_direct", [target.participantID, text], window, target.processID,
      failure: failure)
    guard [typeBoolean, typeTrue].contains(reply.descriptorType), reply.booleanValue
    else { throw Problem(failure) }
  }

  private func runningProcess() throws -> pid_t {
    let apps = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
    guard apps.count == 1, let app = apps.first, app.isFinishedLaunching, !app.isTerminated
    else { throw Problem("Open Messages on this Mac, then start a new review.") }
    return app.processIdentifier
  }

  private func requireProcess(_ pid: pid_t) throws {
    guard try runningProcess() == pid else {
      throw Problem("Messages restarted. Start a new review.")
    }
  }

  private func authorize(_ pid: pid_t, _ window: ReviewWindow, _ mayPrompt: Bool) async throws {
    guard !checkingPermission else {
      throw Problem("Finish the previous Messages Automation prompt and try again.")
    }
    try window.requireCurrent()
    checkingPermission = true
    // The macOS prompt can outlive this call. Its answer only changes the system
    // grant. An expired request never proceeds to look up a recipient.
    let deadline = window.deadline
    let probe = Task.detached(priority: .userInitiated) {
      guard ReviewWindow.elapsed() < deadline else { return OSStatus(userCanceledErr) }
      let target = NSAppleEventDescriptor(processIdentifier: pid)
      return AEDeterminePermissionToAutomateTarget(
        target.aeDesc, typeWildCard, typeWildCard, mayPrompt)
    }
    var outcome: OSStatus?
    Task {
      outcome = await probe.value
      checkingPermission = false
    }
    while outcome == nil {
      try window.requireCurrent()
      try await Task.sleep(for: .milliseconds(50))
    }
    try window.requireCurrent()
    guard outcome == noErr else {
      throw Problem("Messages Automation is unavailable. Check Privacy & Security on this Mac.")
    }
  }

  private func loadScript() throws -> NSAppleScript {
    if let script { return script }
    guard let compiled = NSAppleScript(source: Self.source), compiled.compileAndReturnError(nil)
    else { throw Problem("Messages Automation could not be prepared on this Mac.") }
    script = compiled
    return compiled
  }

  private func call(
    _ script: NSAppleScript, _ handler: String, _ values: [String], _ window: ReviewWindow,
    _ pid: pid_t, failure: String
  ) throws -> NSAppleEventDescriptor {
    try requireProcess(pid)
    try window.requireCurrent()
    let seconds = Int(min(5, window.remaining))
    guard seconds > 0 else { throw Problem("Review expired. Start again from Chausar.") }
    let event = scriptEvent(
      handler,
      values.map(NSAppleEventDescriptor.init(string:)) + [NSAppleEventDescriptor(int32: Int32(seconds))])
    try window.requireCurrent()
    var error: NSDictionary?
    let reply = script.executeAppleEvent(event, error: &error)
    guard error == nil else { throw Problem(failure) }
    return reply
  }

  // Only direct iMessage chat IDs are accepted. Recheck the exact roster after
  // review, then address its participant directly instead of sending to a chat.
  private static let source = """
    on verify_direct(chatId, secondsLeft)
      with timeout of secondsLeft seconds
        tell application id "com.apple.iChat"
          set candidates to (get every chat whose id is chatId)
          if (count of candidates) is not 1 then error number -1728
          set selectedChat to item 1 of candidates
          set members to (get participants of selectedChat)
          if (count of members) is not 1 then error number -1728
          set memberOfChat to item 1 of members
          return {(get id of selectedChat), (get handle of memberOfChat), (get id of memberOfChat)}
        end tell
      end timeout
    end verify_direct

    on send_direct(participantId, messageText, secondsLeft)
      with timeout of secondsLeft seconds
        tell application id "com.apple.iChat"
          send messageText to participant id participantId
        end tell
      end timeout
      return true
    end send_direct
    """
}
