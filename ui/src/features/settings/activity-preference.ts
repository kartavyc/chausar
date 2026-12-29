import { useEffect, useRef, useState } from "react";
import { language } from "@/i18n";
import { isMac } from "@/kit";

export type Size = "compact" | "standard" | "large";
export type Filter = "local" | "all" | { computer: number[] };
export type Totals = {
  online: number;
  unavailable: number;
  running: number;
  waiting: number;
  approvals: number;
};
type Preference = { enabled: boolean; size?: Size; filter?: Filter; revision?: number; haptics?: boolean };
export type Change =
  | { kind: "set_haptics"; haptics: boolean; expected: boolean }
  | { kind: "set_filter"; filter: Filter; expected: Filter }
  | { kind: "set_enabled"; enabled: boolean; expected: boolean }
  | { kind: "set_size"; size: Size; expected: Size };
type Options = { server: string; hindi: boolean } & (
  | {
      request:
        | { kind: "read" }
        | Change
        | { kind: "report"; started: number; revision: number; totals: Totals | null };
    }
  | { enabled: boolean; expected: boolean }
);
type Shell = { core?: { invoke: (name: "activity_strip", args: Options) => Promise<unknown> } };

export function readPreference(value: unknown): Preference | undefined {
  // Older desktop shells return the switch value alone.
  if (typeof value === "boolean") return { enabled: value };
  if (value == null || typeof value !== "object") return;
  const { enabled, size, filter, revision, haptics } = value as Partial<Preference>;
  if (haptics !== undefined && typeof haptics !== "boolean") return;
  if (typeof enabled === "boolean" && (size === "compact" || size === "standard" || size === "large")) {
    if (filter === undefined && revision === undefined) return { enabled, size };
    if (typeof revision !== "number" || !Number.isSafeInteger(revision) || revision < 0) return;
    if (
      filter === "local" ||
      filter === "all" ||
      (Array.isArray(filter?.computer) &&
        filter.computer.length === 32 &&
        filter.computer.every((n) => Number.isInteger(n) && n >= 0 && n <= 255))
    ) {
      return { enabled, size, filter, revision, haptics };
    }
  }
}

export function useStripPreference(local: boolean) {
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [preference, setPreference] = useState<Preference>();
  const sequenceRef = useRef(0);
  const server = window.__CHAUSAR__?.url;
  const hindi = language() === "hi";
  useEffect(() => {
    if (!local || !invoke || !server || !isMac) return;
    let closed = false;
    const refresh = () => {
      const id = ++sequenceRef.current;
      void invoke("activity_strip", { server, hindi, request: { kind: "read" } })
        .then((response) => {
          if (!closed && id === sequenceRef.current) setPreference(readPreference(response));
        })
        .catch(() => {
          if (!closed && id === sequenceRef.current) setPreference(undefined);
        });
    };
    const stop = window.__TAURI__?.event?.listen?.("activity-strip-changed", refresh).catch(() => undefined);
    if (stop)
      void stop.then(() => {
        if (!closed) refresh();
      });
    else refresh();
    window.addEventListener("focus", refresh);
    return () => {
      closed = true;
      window.removeEventListener("focus", refresh);
      void stop?.then((off) => off?.()).catch(() => {});
    };
  }, [local, invoke, server, hindi]);
  return { preference, setPreference, sequenceRef, invoke, server, hindi };
}
