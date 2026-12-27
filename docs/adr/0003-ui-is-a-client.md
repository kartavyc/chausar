# 3. The UI is a WebSocket client everywhere

**Decision.** The desktop app starts or attaches to the engine as a separate process and speaks the same protocol as a browser or phone. Tauri commands exist only for native things (windows, shortcuts, dialogs, notifications).

**Why.** One path to test. Switching servers is switching an address. Work continues when the window closes.

**Cost.** The shell must manage the engine process and its version.
