# How Chausar uses apps on this computer

`crates/computer`. An agent reads an allowed app, acts in it, and the owner can always see who has
the computer and take it back. This page says how acting works, what is never done, what was
borrowed from whom, and what is still open.

## How acting works

1. **Read.** `computer.tree` lists the app's controls with refs (`a.0.3`, a path of child
   positions): what lies in an open menu, sheet, dialog or popover first, then enabled controls,
   then disabled ones, then text, each in reading order, capped (150 by default) with a count of
   what was left out. `part` asks for one control and what is inside it, `find` for controls whose
   name holds a word. `computer.menus` reads the menu bar as commands ("File > Export as PDF…",
   enabled, keys) without opening a menu. Electron and Chromium apps that show nothing are asked
   to build their tree (`AXManualAccessibility`) while Chausar uses them, and it is put back when
   control is released or stopped. An app that still shows nothing is said to show nothing.
2. **The right control.** Every list is remembered (role, name, frame, which app; eight lists per
   app). A ref acts only if it is in a recent list, and the control is read again before the
   check and once more right before the press: a different kind, name or place is refused with
   "the control is not what was read". A process id that now belongs to another app is refused.
3. **Judged before acting** (`verdict.rs`, `keys.rs`). Presses and clicks by what the control says
   (`judge.rs`); keys by what they do and by what the app's own menu calls them; a menu command by
   its name. Words only raise. What sends asks the owner, what deletes goes through
   `computer.delete`, paying and publishing are the owner's.
4. **Without the pointer where possible.** Accessibility first (press, set value, menu commands,
   a control's own menu for a right click); keys and typing go to the app's process only. Clicks
   and scrolls by position move the real pointer, and only inside the allowed app's window.
5. **Did it work.** After every action the app is read again and the answer carries `seen`:
   `done` with what changed (the field holds the text, the keyboard moved, a window or sheet
   opened or closed, the window changed) or `nothing_changed`. Refusals before acting say "the
   control is not what was read" or why it is not possible. Nothing is repeated by Chausar
   itself; the same text is not typed twice once the field holds it; the same action in the same
   place a fourth time in a row is refused.
6. **The owner's hands.** A listen-only tap ignores our own events (they carry a mark). Escape
   twice within a second, or Control+Option+Command+Period, stops control everywhere. A touch
   while Chausar moves the real pointer stops that move at once, lets go of the mouse button, and
   hands the computer to the owner; the Computer screen then says "Handed to you" with one Hand
   back button. Background work (accessibility, typing into one app) is not disturbed by the
   owner's own typing or pointer.
7. **Pictures.** A picture is always of one allowed app's window or a region inside it. Every
   password, code or card field of that app is painted over by its frame before the picture
   leaves the function, read before and after the picture; values are never read. If the field
   with the keyboard cannot be checked, there is no picture and the agent is told why. Lists never
   carry a secret field's value. The temporary file of `screencapture` is removed on success and
   on failure.

8. **Show me.** `computer.show` points at a listed control without pressing it: it answers the
   control's kind, name, frame and whether it can be used, and sends a `show` signal on the
   `computer:{workspace}` channel with that and the agent's note (marked as the agent's words).
   The Computer screen does not draw it yet: what the owner would see is a box around the
   control's frame with the note beside it, which is still to be built in the screen.

## Never, for anybody, at any level

- Lock, log out, restart and Force Quit chords; the system's own shortcuts (app search, app
  switcher, screenshots, Dock, VoiceOver, focus keys, other desktops); the Apple menu.
- Text typed while the owner holds Command or Control (checked again in every chunk).
- Typing a password, a code or a card number, or filling a secret field: only the owner types
  those (`computer.hand_over` says what to type).
- Opening anything but an app with `computer.launch` (no documents, no addresses), and not while
  the owner has the computer.
- A click by position outside the allowed app.

## Borrowed (our own Rust; notices in THIRD_PARTY.md)

- freefall (MIT): the never-sent chords and refusing to type with Command or Control held
  (`Executor.swift`); remembering listed controls and when they count as changed
  (`ElementTable.swift`); comparing a field's text across editors.
- DeskDive (MIT or Apache-2.0): marking our events and ignoring them in a listen-only tap, Escape
  twice (`monitor.rs`); four in a row (`gate.rs`).
- localdive and opendive were read; nothing of theirs is followed closely.

## What was tested, and how

Each protection has a test against a fake computer (`tests/fake/mod.rs`) in `tests/keys.rs`,
`refs.rs`, `hands.rs`, `pictures.rs`, `checked.rs`, `lists.rs`, plus unit tests in the modules.
Each protection was taken out once and its test failed, with one overlap: the check of a listed
control and the last look before the press both catch a changed control, so taking out only one
leaves the other catching it (taking out the check alone fails the never-read test).

## Open

- **Not run on a real Mac**: the tap (needs Accessibility and real hands), `AXManualAccessibility`
  on a real Electron app, menu reading (`AXMenuItemCmdChar` and friends) on real apps, covering a
  password field in a real picture, and the read-back timing (250 ms) on slow apps.
- **Step 4, pointer only when allowed per app**: clicks by position still move the real pointer
  in any allowed app; a per-app "may use the pointer" setting (a migration and a screen switch)
  and checking that a point is not covered by another app's window are not built.
- **Step 8, only what changed**: no picture after an action and no FrameGate-style comparison.
  ScreenCaptureKit in memory is not possible without the objc2 and block2 crates, which are not
  on this machine.
- The Computer screen does not yet mention Escape twice next to the stop shortcut.
