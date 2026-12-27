import Foundation

@MainActor func invoke(_ script: NSAppleScript, name: String, review: Reviewed) throws -> Rows {
  // macOS can hold a first request while the owner decides on Automation access.
  // Check the deadline again before doing any work.
  guard try run(["check_access"]) == [["ok"]] else {
    throw Problem("Check Automation access on this Mac.")
  }
  return try run([review.action.rawValue] + review.arguments)
  func run(_ values: [String]) throws -> Rows {
    let padded = values + Array(repeating: "", count: 4 - values.count)
    let event = scriptEvent("performrequest", padded.map(NSAppleEventDescriptor.init(string:)))
    guard ProcessInfo.processInfo.systemUptime < review.deadline else {
      throw Problem("Review expired. Start again from Chausar.")
    }
    var error: NSDictionary?
    let reply = script.executeAppleEvent(event, error: &error)
    guard error == nil, reply.descriptorType == typeAEList, reply.numberOfItems <= 10 else {
      throw Problem(
        "Check \(name) and its Automation access in Mac Privacy & Security. Check for changes before retrying."
      )
    }
    return try (0..<reply.numberOfItems).map { i in
      guard let row = reply.atIndex(i + 1), row.descriptorType == typeAEList, row.numberOfItems <= 4
      else {
        throw Problem("Could not read the \(name) response.")
      }
      return (0..<row.numberOfItems).map { row.atIndex($0 + 1)?.stringValue ?? "" }
    }
  }

}

func scriptEvent(_ handler: String, _ values: [NSAppleEventDescriptor]) -> NSAppleEventDescriptor {
  // AppleScript subroutine ('ascr', 'psbr'), handler name ('snam') and parameters ('----').
  // All user content travels as typed data.
  let event = NSAppleEventDescriptor(
    eventClass: 0x6173_6372, eventID: 0x7073_6272,
    targetDescriptor: nil, returnID: -1, transactionID: 0)
  event.setParam(NSAppleEventDescriptor(string: handler), forKeyword: 0x736e_616d)
  let args = NSAppleEventDescriptor.list()
  for (index, value) in values.enumerated() { args.insert(value, at: index + 1) }
  event.setParam(args, forKeyword: 0x2d2d_2d2d)
  return event
}
