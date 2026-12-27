import AppKit
import EventKit

@main
struct MacPlanner {
  @MainActor static func main() async {
    while let line = readLine() {
      let input = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? Object
      guard let input else {
        print(#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Expected JSON."}}"#)
        fflush(stdout)
        continue
      }
      if let output = await handle(input, use: perform),
        let data = try? JSONSerialization.data(withJSONObject: output)
      {
        FileHandle.standardOutput.write(data + Data([10]))
      }
    }
  }

  @MainActor static func review(_ request: Request, in store: EKEventStore, type: EKEntityType)
    throws -> EKCalendar
  {
    let read = request.action == .events || request.action == .reminders
    let calendars = store.calendars(for: type).filter { read || $0.allowsContentModifications }
    guard !calendars.isEmpty else {
      throw Problem("No available calendar or list. Check permissions on the Mac.")
    }
    let picker = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 360, height: 30), pullsDown: false)
    for (index, calendar) in calendars.enumerated() {
      picker.addItem(withTitle: "\(index + 1). \(calendar.source.title) — \(calendar.title)")
    }
    picker.insertItem(withTitle: type == .event ? "Choose a calendar…" : "Choose a list…", at: 0)
    picker.selectItem(at: 0)
    let alert = NSAlert()
    alert.messageText = "Chausar · Mac Planner"
    let details = [request.start, request.end, request.due].compactMap {
      $0?.formatted(date: .complete, time: .standard)
    }
    alert.informativeText =
      ([request.action.description] + [request.title, request.id].compactMap { $0 } + details + [
        "Times are local. Results go to Chausar and may be shared with your AI. Changes can sync to other people on shared lists."
      ]).joined(separator: "\n\n")
    alert.accessoryView = picker
    alert.addButton(withTitle: "Cancel")
    alert.addButton(withTitle: read ? "Share once" : "Save change")
    try request.checkTime()
    NSApp.activate(ignoringOtherApps: true)
    guard alert.runModal() == .alertSecondButtonReturn,
      calendars.indices.contains(picker.indexOfSelectedItem - 1)
    else {
      throw Problem("Cancelled on the Mac.")
    }
    try request.checkTime()
    return calendars[picker.indexOfSelectedItem - 1]
  }

  @MainActor static func perform(_ request: Request) async throws -> Object {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let store = EKEventStore()
    let type: EKEntityType =
      request.action == .events || request.action == .addEvent ? .event : .reminder
    let allowed: Bool
    do {
      if type == .event {
        allowed = try await store.requestFullAccessToEvents()
      } else {
        allowed = try await store.requestFullAccessToReminders()
      }
    } catch {
      throw Problem("Review access to Calendars or Reminders in Mac Privacy & Security settings.")
    }
    guard allowed else {
      throw Problem("Mac access was declined. Check Privacy & Security settings.")
    }
    let calendar = try review(request, in: store, type: type)
    let iso = ISO8601DateFormatter()
    switch request.action {
    case .events, .addEvent:
      guard let start = request.start, let end = request.end else {
        throw Problem("Choose a start and end time.")
      }
      if request.action == .events {
        let match = store.predicateForEvents(withStart: start, end: end, calendars: [calendar])
        let rows = store.events(matching: match).sorted { $0.startDate < $1.startDate }
        let events: [Object] = rows.prefix(50).map { event in
          [
            "title": event.title ?? "", "start": iso.string(from: event.startDate),
            "end": iso.string(from: event.endDate), "allDay": event.isAllDay,
          ]
        }
        return ["events": events, "more": rows.count > 50]
      }
      let event = EKEvent(eventStore: store)
      event.calendar = calendar
      event.title = request.title
      event.startDate = start
      event.endDate = end
      try request.checkTime()
      try store.save(event, span: .thisEvent)
      return ["added": event.calendarItemIdentifier]
    case .addReminder:
      let item = EKReminder(eventStore: store)
      item.calendar = calendar
      item.title = request.title
      if let due = request.due {
        item.dueDateComponents = Calendar.current.dateComponents(
          [.calendar, .timeZone, .year, .month, .day, .hour, .minute, .second], from: due)
      }
      try request.checkTime()
      try store.save(item, commit: true)
      return ["added": item.calendarItemIdentifier]
    case .reminders:
      let query = store.predicateForIncompleteReminders(
        withDueDateStarting: nil, ending: nil, calendars: [calendar])
      let items: [EKReminder]? = await withCheckedContinuation { continuation in
        store.fetchReminders(matching: query) { continuation.resume(returning: $0) }
      }
      guard let items else { throw Problem("Reminders did not answer. Check access on this Mac.") }
      try request.checkTime()
      let rows: [Object] = items.prefix(50).map { item in
        var row: Object = [
          "id": item.calendarItemIdentifier, "title": item.title ?? "",
          "repeating": item.hasRecurrenceRules,
        ]
        if let due = item.dueDateComponents?.date { row["due"] = iso.string(from: due) }
        return row
      }
      return ["reminders": rows, "more": items.count > 50]
    case .complete:
      guard let id = request.id, let item = store.calendarItem(withIdentifier: id) as? EKReminder,
        item.calendar.calendarIdentifier == calendar.calendarIdentifier,
        item.title == request.title,
        !item.isCompleted, !item.hasRecurrenceRules
      else {
        throw Problem(
          "Check the list, title and ID. Only an open, non-repeating reminder can be completed.")
      }
      item.isCompleted = true
      try request.checkTime()
      try store.save(item, commit: true)
      return ["completed": id]
    }
  }
}
