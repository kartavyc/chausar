import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import type { Tab } from "@/contracts";
import { type Input, type Output, useCall, useHasAll, useSignal, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, toast } from "@/kit";
import { devicePosition } from "./device-location";

type Answer = Input<"browser.location_answer">;

export function LocationRequest({ tab }: { tab: Tab }) {
  const available = useHasAll(["browser.location", "browser.location_answer"]);
  if (!available) return null;
  let origin;
  try {
    origin = new URL(tab.url).origin;
  } catch {
    return null;
  }
  return <Request key={JSON.stringify([tab.id, tab.url, tab.agent_id])} tab={tab} origin={origin} />;
}

export function useLocationConsent(tab: Tab, origin: string) {
  const workspace = useWorkspace().id;
  const call = useCall();
  const [view, show] = useState<Output<"browser.location">>();
  const reading = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [remembered, remember] = useState<string | null>(null);
  const pending = useRef<AbortController | null>(null);
  const finding = useRef<Output<"browser.location"> | undefined>(undefined);
  const attempted = useRef<string | null>(null);
  const stop = useCallback(() => {
    pending.current?.abort();
    pending.current = null;
    finding.current = undefined;
    setBusy(false);
  }, []);
  // A second view can answer or revoke while this device is finding a fix.
  const refresh = useCallback(() => {
    const update = (next?: Output<"browser.location">) => {
      const fix = finding.current;
      if (fix && (fix.request !== next?.request || fix.grant !== next?.grant)) stop();
      show(next);
    };
    reading.current?.abort();
    const controller = new AbortController();
    reading.current = controller;
    const { signal } = controller;
    void call("browser.location", { tab: tab.id }, signal).then(
      (result) => {
        if (!signal.aborted) update(result.origin === origin ? result : undefined);
      },
      () => {
        if (!signal.aborted) update(undefined);
      },
    );
  }, [call, origin, stop, tab.id]);
  const request = view?.request;
  const grant = view?.grant;
  useEffect(() => {
    const hidden = () => {
      if (document.hidden) stop();
    };
    refresh();
    const timer = window.setInterval(refresh, 5000);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.clearInterval(timer);
      reading.current?.abort();
      document.removeEventListener("visibilitychange", hidden);
      stop();
    };
  }, [refresh, stop]);
  // A different live view must explicitly ask again, even on this device.
  const leave = useEffectEvent(() => {
    if (!remembered) return;
    void call("browser.location_answer", {
      tab: tab.id,
      origin,
      agent_id: tab.agent_id,
      grant: remembered,
      choice: "revoke",
    }).catch(() => {});
  });
  useEffect(() => () => leave(), []);
  useSignal(tab.id, (s) => {
    if (s.workspace_id !== workspace) return;
    if (s.kind === "navigated") {
      stop();
      remember(null);
      show(undefined);
    }
    if (s.kind === "location" || s.kind === "navigated") refresh();
  });

  async function answer(choice: Answer["choice"]) {
    if (choice === "revoke" || choice === "deny") {
      stop();
      remember(null);
    }
    if (pending.current || document.hidden) return;
    const controller = new AbortController();
    const { signal } = controller;
    pending.current = controller;
    setBusy(true);
    try {
      const share = choice !== "deny" && choice !== "revoke";
      if (share) finding.current = view;
      const position = share ? await devicePosition(navigator.geolocation, signal) : null;
      if (signal.aborted || document.hidden) return;
      finding.current = undefined;
      const result = await call(
        "browser.location_answer",
        { tab: tab.id, agent_id: tab.agent_id, origin, request, grant, choice, position },
        signal,
      );
      if (!signal.aborted && choice === "remember") remember(result.grant ?? null);
    } catch {
      if (!signal.aborted) {
        remember(null);
        toast(t("Could not confirm location sharing. Check this device’s permission and the page."));
      }
    } finally {
      if (!signal.aborted) {
        stop();
        refresh();
      }
    }
  }

  const reuse = useEffectEvent(() => void answer("reuse"));
  useEffect(() => {
    if (request && remembered && grant === remembered && attempted.current !== request && !busy) {
      attempted.current = request;
      reuse();
    }
  }, [request, grant, remembered, busy]);

  return { request, grant, busy, answer };
}

function Request({ tab, origin }: { tab: Tab; origin: string }) {
  const { request, grant, busy, answer } = useLocationConsent(tab, origin);
  if (!request && !grant) return null;
  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-line bg-inner px-3 py-2 text-sm">
      <div className="min-w-0 flex-1 basis-56">
        <bdi className="break-all font-medium" dir="ltr">
          {origin}
        </bdi>
        <p>
          {grant
            ? t("Location sharing is on for this page for up to five minutes. Leaving the page ends it.")
            : t("Share this device’s location with this page? The site may keep it.")}
        </p>
      </div>
      {request && (
        <>
          <Button size="sm" disabled={busy} onClick={() => void answer("once")}>
            {t("Share once")}
          </Button>
          {!grant && (
            <Button size="sm" disabled={busy} onClick={() => void answer("remember")}>
              {t("Share for five minutes")}
            </Button>
          )}
          <Button size="sm" onClick={() => void answer("deny")}>
            {t("Don’t share")}
          </Button>
        </>
      )}
      {grant && (
        <Button size="sm" onClick={() => void answer("revoke")}>
          {t("Stop sharing location")}
        </Button>
      )}
    </div>
  );
}
