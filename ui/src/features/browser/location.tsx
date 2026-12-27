import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import type { Tab } from "@/contracts";
import {
  type Input,
  type Output,
  useCall,
  useCurrentServer,
  useHasAll,
  useSignal,
  useWorkspace,
} from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { devicePosition } from "./device-location";

type Answer = Input<"browser.location_answer"> & { across_tabs?: boolean };
type LocationView = Output<"browser.location"> & { origin_scope?: { grant?: string | null } | null };

export function LocationRequest({ tab, documentId }: { tab: Tab; documentId: string }) {
  const owner = useOwner();
  const available = useHasAll(["browser.location", "browser.location_answer"]);
  const server = useCurrentServer().id;
  const workspace = useWorkspace().id;
  if (!owner || !available) return null;
  let origin;
  try {
    origin = new URL(tab.url).origin;
  } catch {
    return null;
  }
  const scope = [server, workspace, tab.profile_id, tab.id, tab.agent_id, documentId, origin];
  return <Request key={JSON.stringify(scope)} tab={tab} origin={origin} />;
}

export function useLocationConsent(tab: Tab, origin: string) {
  const workspace = useWorkspace().id;
  const call = useCall();
  const [view, show] = useState<LocationView>();
  const reading = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [visible, setVisible] = useState(() => !document.hidden);
  const remembered = useRef<string | null>(null);
  const pending = useRef<AbortController | null>(null);
  const finding = useRef<{ view: LocationView; acrossTabs: boolean } | undefined>(undefined);
  const [verifiedOriginGrant, setVerifiedOriginGrant] = useState<string | null>(null);
  const attempted = useRef<string | null>(null);
  const stop = useCallback(() => {
    pending.current?.abort();
    pending.current = null;
    finding.current = undefined;
    setBusy(false);
  }, []);
  // A second view can answer or revoke while this device is finding a fix.
  const refresh = useCallback(() => {
    const update = (next?: LocationView) => {
      const fix = finding.current;
      if (fix) {
        const changed = fix.acrossTabs
          ? fix.view.origin_scope?.grant !== next?.origin_scope?.grant
          : fix.view.grant !== next?.grant;
        if (fix.view.request !== next?.request || changed) stop();
      }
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
  const originScope = view?.origin_scope;
  const originGrant = originScope?.grant;
  useEffect(() => {
    const visibilityChanged = () => {
      setVisible(!document.hidden);
      if (document.hidden) stop();
      else refresh();
    };
    refresh();
    const timer = window.setInterval(refresh, 5000);
    document.addEventListener("visibilitychange", visibilityChanged);
    return () => {
      window.clearInterval(timer);
      reading.current?.abort();
      document.removeEventListener("visibilitychange", visibilityChanged);
      stop();
    };
  }, [refresh, stop]);
  // A different live view must explicitly ask again, even on this device.
  const leave = useCallback(() => {
    const grant = remembered.current;
    remembered.current = null;
    if (!grant) return;
    void call("browser.location_answer", {
      tab: tab.id,
      origin,
      agent_id: tab.agent_id,
      grant,
      choice: "revoke",
    }).catch(() => {});
  }, [call, origin, tab.agent_id, tab.id]);
  useEffect(() => leave, [leave]);
  useSignal(tab.id, (s) => {
    if (s.workspace_id !== workspace) return;
    if (s.kind === "navigated") {
      stop();
      remembered.current = null;
      show(undefined);
    }
    if (s.kind === "location" || s.kind === "navigated") refresh();
  });

  useSignal(originScope ? "browser.location" : null, (s) => {
    if (s.workspace_id === workspace && s.kind === "location") refresh();
  });

  async function answer(choice: Answer["choice"], acrossTabs = false) {
    if (choice === "revoke" || choice === "deny") {
      stop();
      if (!acrossTabs) remembered.current = null;
    }
    if (pending.current || (document.hidden && choice !== "revoke")) return;
    const activeGrant = acrossTabs ? originGrant : grant;
    if (choice === "revoke" ? !activeGrant : !request) return;
    const controller = new AbortController();
    const { signal } = controller;
    pending.current = controller;
    setBusy(true);
    try {
      const share = choice !== "deny" && choice !== "revoke";
      if (share && view) finding.current = { view, acrossTabs };
      const position = share ? await devicePosition(navigator.geolocation, signal) : null;
      if (signal.aborted || (document.hidden && share)) return;
      finding.current = undefined;
      const input: Answer = {
        tab: tab.id,
        agent_id: tab.agent_id,
        origin,
        request,
        grant: activeGrant,
        choice,
        position,
        ...(acrossTabs && { across_tabs: true }),
      };
      const result = await call("browser.location_answer", input, signal);
      if (!signal.aborted && choice === "remember" && !acrossTabs) remembered.current = result.grant ?? null;
    } catch {
      if (!signal.aborted) {
        if (!acrossTabs) leave();
        toast(t("Could not confirm location sharing. Check this device’s permission and the page."));
      }
    } finally {
      if (!signal.aborted) {
        stop();
        refresh();
      }
    }
  }

  const reuse = useEffectEvent((acrossTabs: boolean) => void answer("reuse", acrossTabs));
  useEffect(() => {
    const inThisView = grant && grant === remembered.current;
    const acrossTabs = originGrant && originGrant === verifiedOriginGrant;
    if (request && visible && !busy && (inThisView || acrossTabs) && attempted.current !== request) {
      attempted.current = request;
      reuse(!inThisView);
    }
  }, [request, grant, originGrant, verifiedOriginGrant, busy, visible]);

  const permissionChanged = useEffectEvent((permission: PermissionState, checked?: string | null) => {
    if (permission !== "granted" && grant && grant === remembered.current) {
      stop();
      leave();
      refresh();
    }
    if (originGrant && originGrant === checked) {
      setVerifiedOriginGrant(permission === "granted" ? originGrant : null);
      if (permission !== "granted") void answer("revoke", true);
    }
  });
  useEffect(() => {
    if (!originGrant && (!grant || grant !== remembered.current)) return;
    const controller = new AbortController();
    const { signal } = controller;
    void navigator.permissions
      ?.query({ name: "geolocation" })
      .then((permission) => {
        if (signal.aborted) return;
        const changed = () => permissionChanged(permission.state, originGrant);
        permission.addEventListener("change", changed, { signal });
        changed();
      })
      .catch(() => {});
    return () => controller.abort();
  }, [grant, originGrant]);

  return { request, grant, originScope, busy, answer };
}

function OriginSharing({ agentId, active }: { agentId: string; active: boolean }) {
  const { byId } = useAgents();
  const agent = agentName(byId.get(agentId), { always: true });
  return (
    <p>
      {active
        ? t(
            "Location sharing is on for this site in tabs owned by {agent} for up to five minutes on this device.",
            { agent },
          )
        : t(
            "Other tabs owned by {agent} can receive new readings for this exact site when you view them on this device.",
            { agent },
          )}
    </p>
  );
}

function Request({ tab, origin }: { tab: Tab; origin: string }) {
  const { request, grant, originScope, busy, answer } = useLocationConsent(tab, origin);
  if (!request && !grant && !originScope?.grant) return null;
  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-line bg-inner px-3 py-2 text-sm">
      <div className="min-w-0 flex-1 basis-56">
        <bdi className="break-all font-medium" dir="ltr">
          {origin}
        </bdi>
        {grant && (
          <p>{t("Location sharing is on for this page for up to five minutes. Leaving the page ends it.")}</p>
        )}
        {request && !grant && !originScope?.grant && (
          <p>{t("Share this device’s location with this page?")}</p>
        )}
        {request && !grant && (
          <p>{t("The reading goes through the connected server to this page. The site may keep it.")}</p>
        )}
        {originScope && tab.agent_id && (request || originScope.grant) && (
          <OriginSharing agentId={tab.agent_id} active={!!originScope.grant} />
        )}
      </div>
      {request && (
        <>
          <Button size="sm" disabled={busy} onClick={() => void answer("once")}>
            {t("Share once")}
          </Button>
          {!grant && (
            <Button size="sm" disabled={busy} onClick={() => void answer("remember")}>
              {t("Share in this tab for five minutes")}
            </Button>
          )}
          {originScope && !originScope.grant && (
            <Button size="sm" disabled={busy} onClick={() => void answer("remember", true)}>
              {t("Share across this agent’s tabs for five minutes")}
            </Button>
          )}
          <Button size="sm" onClick={() => void answer("deny")}>
            {t("Don’t share")}
          </Button>
        </>
      )}
      {grant && (
        <Button size="sm" onClick={() => void answer("revoke")}>
          {t("Stop sharing location in this tab")}
        </Button>
      )}
      {originScope?.grant && (
        <Button size="sm" onClick={() => void answer("revoke", true)}>
          {t("Stop sharing location across this agent’s tabs")}
        </Button>
      )}
    </div>
  );
}
