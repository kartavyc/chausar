import { useQueries } from "@tanstack/react-query";
import { Sunrise } from "lucide-react";
import { opQuery, useEngine, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import type { Feature } from "./feature";
import { features } from "./features";
import { useCan, useOwner } from "./role";
import { usePlace } from "./router";

export type Area = Feature & {
  /** Visible without expanding a web group or desktop Tools. */
  shown: boolean;
  pinned: boolean;
  active: boolean;
};

export const coreAreas = new Set(["plans", "inbox", "work", "workflows", "dashboards", "files", "content"]);

// Desktop has a fixed order, independent of web groups and of the current record counts.
const daily = ["home", "chat", "inbox", "customers", "money", "work"];
const firstTools = ["calendar", "files", "content", "workflows", "routines", "agents", "connections"];
// Standalone pages which normally open from another screen on the web.
// Setup and settings routes already have their own entry points.
const standalone = new Set(["activity", "approvals", "app-studio", "social", "permissions"]);

export function desktopDestinations(areas: Area[]) {
  const byId = new Map(areas.map((a) => [a.id, a]));
  const ordered = (ids: string[]) => ids.flatMap((id) => byId.get(id) ?? []);
  const rest = areas.filter(
    (a) => !daily.includes(a.id) && !firstTools.includes(a.id) && (a.group || standalone.has(a.id)),
  );
  const setup = (a: Area) => a.group === "setup" || a.id === "permissions";
  return {
    primary: ordered(daily),
    tools: ordered(firstTools),
    more: rest.filter((a) => !setup(a)),
    setup: rest.filter(setup),
  };
}

export const isAt = (f: Feature, path: string) =>
  f.path === "/" ? path === "/" : path === f.path || path.startsWith(`${f.path}/`);

/** Areas this engine supports, and whether each has earned a place in the sidebar yet. */
export function useAreas({ sidebar = false } = {}): Area[] {
  const { data: ops } = useOperations();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const pinned = useStore(prefs, (p) => p.pinned);
  const { path } = usePlace();
  const owner = useOwner();
  const desktop = typeof window !== "undefined" && !!window.__CHAUSAR__;
  const can = useCan();
  const checkRead = desktop || sidebar;
  // Keep desktop search consistent with navigation. A read-only login can
  // still open pages whose editing operations are unavailable.
  const able = features.filter(
    (f) =>
      (!f.ownerOnly || owner) &&
      f.needs.every((n) => ops?.has(n) && (!checkRead || ops.get(n)?.effect !== "read" || can(n))),
  );
  // Only web groups depend on usage. Don't read customer records, invoices,
  // calendar entries, etc. just to decide where desktop links go.
  const asking = desktop ? [] : able.filter((f) => !coreAreas.has(f.id) && f.inUse && ops?.has(f.inUse.op));
  const answers = useQueries({
    queries: asking.map((f) => ({
      ...opQuery(engine, workspace, f.inUse!.op, f.inUse!.input as never),
      staleTime: Infinity,
    })),
  });
  return able.map((f) => {
    const i = asking.indexOf(f);
    const out = i >= 0 ? answers[i]?.data : undefined;
    const used = desktop
      ? daily.includes(f.id)
      : coreAreas.has(f.id) || !f.inUse || (out !== undefined && f.inUse.when(out));
    const isPinned = pinned.includes(f.id);
    const active = isAt(f, path);
    const area = { ...f, pinned: isPinned, active, shown: used || isPinned || active };
    // Keep the old name searchable in both languages.
    if (desktop && f.id === "home")
      return {
        ...area,
        title: "Today",
        icon: Sunrise,
        keywords: [f.title, t(f.title), ...(f.keywords ?? [])],
      };
    return area;
  });
}

export function togglePin(id: string) {
  prefs.set((p) => ({
    ...p,
    pinned: p.pinned.includes(id) ? p.pinned.filter((x) => x !== id) : [...p.pinned, id],
  }));
}
