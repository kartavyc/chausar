# 4. Agent runtimes first, our own loop for model APIs

**Decision.** Codex (app-server), Claude Code (stream-json) and ACP programs are driven as they are and reach Chausar's tools through a per-run MCP address. For plain model APIs Chausar runs the tool loop. Both implement `Runtime`.

**Why.** People already pay for and are signed in to these runtimes, and they are better at code and files than anything we would write. Their own approval systems are bypassed for Chausar tools because our policy decides those; the runtime's sandbox still applies to its own shell and file work.

**Compatibility.** We read the installed program's version and protocol and negotiate; we do not pin. Unknown fields and events are ignored, missing ones reported as a capability the provider lacks.
