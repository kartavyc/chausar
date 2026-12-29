import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { boot, refreshDesktop } from "./engine/servers";
import {
  closeComputerWindow,
  secondaryComputerWindow,
  takeComputerWindow,
} from "./features/agents/computer-window";
import { rememberBeforeChatLink } from "./features/agents/open-computer";
import { takeAgentComputer } from "./features/chat/dock-target";
import { agentWindowId } from "./features/chat/dock-window";
import { watchPrefs } from "./kit/prefs";
import { App } from "./shell/app";
import { Broken, Catch } from "./shell/broken";
import { listenToDesktop } from "./shell/desktop";
import { openDesktopTray } from "./shell/desktop-tray";
import { loadFeatures } from "./shell/features";
import "./styles/base.css";

const root = document.getElementById("root");
// A start that breaks, or a shell that throws while drawing, shows plain words and a way on,
// never an empty window.
try {
  await refreshDesktop();
  boot({ windowOnly: window.__CHAUSAR_TRAY_WINDOW__ });
  await takeComputerWindow();
  await takeAgentComputer();
  const secondary = secondaryComputerWindow();
  if (agentWindowId() || secondary) {
    const { guardNativeClose } = await import("./features/chat/agent-window");
    await guardNativeClose(secondary ? closeComputerWindow : undefined);
  }
  watchPrefs();
  openDesktopTray();
  listenToDesktop(rememberBeforeChatLink);
  await loadFeatures();
  if (root)
    createRoot(root).render(
      <StrictMode>
        <Catch>
          <App />
        </Catch>
      </StrictMode>,
    );
} catch (error) {
  console.error("Chausar could not start:", error);
  if (root) createRoot(root).render(<Broken error={error} where="start" />);
}
