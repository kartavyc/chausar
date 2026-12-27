# Mac Planner

An optional local connector for Apple Calendar and Reminders on macOS 14 or later. It runs on the Mac hosting the Chausar engine. Keep that Mac unlocked to review requests.

## Connect

1. If you already have `dist/mac-planner/planner.json`, skip this step. Otherwise run `apps/mac-planner/build.sh` from the repository with Xcode Command Line Tools and Node installed. It builds and signs a helper locally. It does not read any appointments or reminders.
2. In **Connections → MCP tools → Import MCP settings**, select the file option, enter the full path to `dist/mac-planner/planner.json`, preview and import **Mac Planner**. Check the executable path points to your own copy. Test the connection. Five tools should appear. If you move the helper, rebuild and import the new path.
3. Enable just the actions you need in the intended private workspace. Keep review on for changes. Ask for events in the next 24 hours or a list of open reminders. macOS will ask for access when that type of record is first needed. The connector then asks you to choose one calendar or list and confirm each request. Press Cancel to decline. If access is denied, review **System Settings → Privacy & Security → Calendars** or **Reminders**.
4. Remove the server in Chausar to disconnect. Revoke Mac access separately in Privacy & Security.

## Scope

- Read up to 50 events from a single calendar over at most seven days. Create a timed event without guests. Dates use an explicit time zone. Review shows local time.
- Read up to 50 incomplete reminders in a list. Create one with an optional due time. Mark one complete by matching list, ID and exact title. Repeating and completed items cannot be marked complete.
- Results can reach the workspace and its AI. Event results omit notes, locations and attendees. Shared calendars or lists can sync changes to others. The connector cannot determine who is at your Mac. Only connect it to a private workspace you trust.
- Review expires after 90 seconds. If the connection drops during a save, check the Mac app before repeating a request.

## Verification

Run `swiftc apps/mac-planner/{Planner,Tests}.swift -o "$TMPDIR/planner-tests" && "$TMPDIR/planner-tests"` in zsh. These checks exercise request handling without loading EventKit. The browser test in `ui/tests/e2e/mac-planner.spec.ts` uses the local build to test import, discovery and removal. Neither check grants access to personal data. The Mac permission flow and real reads and saves need an isolated account before relying on them.
