/** The browser offers installation on its own schedule, often before Settings has mounted.
 * Keep only the current browser's single-use prompt. It cannot survive a page close. */
import { Download } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { store, useStore } from "@/kit/store";

type Prompt = Event & { prompt(): Promise<void>; userChoice: Promise<{ outcome: "accepted" | "dismissed" }> };
type Install =
  | { state: "browser" }
  | { state: "available"; event: Prompt }
  | { state: "installing" }
  | { state: "requested" }
  | { state: "installed" };
const install = store<Install>(null, { state: "browser" });
if (typeof window !== "undefined") {
  window.addEventListener("beforeinstallprompt", (event) => {
    if (window.__CHAUSAR__ || typeof (event as Prompt).prompt !== "function") return;
    event.preventDefault();
    install.set({ state: "available", event: event as Prompt });
  });
  window.addEventListener("appinstalled", () => install.set({ state: "installed" }));
}

async function request(event: Prompt) {
  install.set({ state: "installing" });
  let accepted = false;
  try {
    await event.prompt();
    accepted = (await event.userChoice).outcome === "accepted";
  } catch {
    // Some browsers withdraw the prompt if the site loses eligibility.
  }
  if (install.get().state === "installing") install.set({ state: accepted ? "requested" : "browser" });
}

export function InstallApp({ compact = false }: { compact?: boolean }) {
  const offer = useStore(install);
  const [help, setHelp] = useState(false);
  if (window.__CHAUSAR__ || !document.querySelector('link[rel="manifest"]')) return null;
  const standalone =
    matchMedia("(display-mode: standalone)").matches ||
    (navigator as Navigator & { standalone?: boolean }).standalone;
  if (standalone || offer.state === "installed") {
    return compact ? null : <p className="text-sm text-fg2">{t("Chausar is installed on this device.")}</p>;
  }
  if (offer.state === "requested")
    return (
      <p role="status" className="text-sm text-fg2">
        {t("Installation requested. Check your device to finish.")}
      </p>
    );
  const apple =
    /iPad|iPhone|iPod/.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const secure = window.isSecureContext;
  const manual = !secure
    ? t("Open Chausar over HTTPS to install it and get the offline recovery screen.")
    : apple
      ? t("In Safari, tap Share, then Add to Home Screen. Open the new icon and pair there if asked.")
      : t(
          "Open the browser menu and choose Install Chausar or Add to Home Screen. If neither is available, bookmark this page.",
        );
  return (
    <div className="flex flex-col items-start gap-2">
      {offer.state === "available" || offer.state === "installing" ? (
        <Button
          icon={Download}
          busy={offer.state === "installing"}
          onClick={() => offer.state === "available" && void request(offer.event)}
        >
          {t("Install Chausar")}
        </Button>
      ) : (
        <Button
          icon={Download}
          kind={compact ? "ghost" : "plain"}
          aria-expanded={help}
          onClick={() => setHelp(!help)}
        >
          {t("How to install Chausar")}
        </Button>
      )}
      {help && offer.state === "browser" && <p className="text-sm text-fg2">{manual}</p>}
    </div>
  );
}
