import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { AccessChange, AccessScope } from "@/contracts";
import { type EngineError, opQuery, useEngine, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Input, Load, Select, Time } from "@/kit";
import { SettingTarget } from "./target";

export function AccessHistory() {
  const available = useHas("devices.history");
  const [open, show] = useState(false);
  if (!available) return null;
  return (
    <>
      <SettingTarget name="access-history">
        <Button onClick={() => show(true)}>{t("Access history")}</Button>
      </SettingTarget>
      {open && <History close={() => show(false)} />}
    </>
  );
}

function describe(scope: AccessScope) {
  const role = scope.role === "owner" ? t("Owner") : scope.role === "member" ? t("Member") : t("Viewer");
  const rooms = scope.rooms ? scope.rooms.join(", ") : t("Every workspace");
  return [role, rooms].filter(Boolean).join(" · ");
}

function History({ close }: { close: () => void }) {
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const history = useQuery<AccessChange[], EngineError>({
    ...opQuery(useEngine(), useWorkspace().id, "devices.history", {}),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const kinds = new Map([
    ["joined", t("Device joined")],
    ["role", t("Role changed")],
    ["workspaces", t("Workspace access changed")],
    ["agents", t("Agent access changed")],
    ["confirmed", t("Team member confirmed")],
    ["left", t("Signed out")],
    ["removed", t("Access removed")],
    ["chrome", t("Chrome access ended")],
    ["directory_added", t("Directory connected")],
    ["directory_removed", t("Directory disconnected")],
    ["directory_rotated", t("Directory token replaced")],
    ["directory_invited", t("Directory pairing code issued")],
    ["directory_active", t("Directory member enabled")],
    ["directory_inactive", t("Directory member disabled")],
    ["directory_deleted", t("Directory member deleted")],
    ["directory_revoked", t("Directory device signed out")],
  ]);
  const term = search.trim().toLocaleLowerCase();
  return (
    <Dialog open onOpenChange={(open) => !open && close()} title={t("Access history")} width="lg">
      <p className="text-fg2">{t("The latest 500 changes on this server, newest first.")}</p>
      <div className="my-3 flex flex-wrap gap-2">
        <Input
          className="min-w-44 flex-1"
          type="search"
          aria-label={t("Search access history")}
          placeholder={t("Search devices and workspaces")}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Select
          value={filter}
          label={t("Type of change")}
          onChange={setFilter}
          options={[
            { value: "all", label: t("All changes") },
            ...Array.from(kinds, ([value, label]) => ({ value, label })),
          ]}
        />
      </div>
      <Load query={history}>
        {(changes) => {
          const rows = changes.flatMap((item) => {
            const label = kinds.get(item.kind);
            if (!label || (filter !== "all" && item.kind !== filter)) return [];
            const scopes = [item.prior, item.granted]
              .map((scope) => scope && describe(scope))
              .filter(Boolean)
              .join(" → ");
            const by =
              item.changed_by ??
              ([
                "joined",
                "chrome",
                "directory_active",
                "directory_inactive",
                "directory_deleted",
                "directory_revoked",
              ].includes(item.kind)
                ? null
                : t("Server owner"));
            if (![label, item.device, by, scopes].some((v) => v?.toLocaleLowerCase().includes(term)))
              return [];
            return [
              <li key={item.seq} className="space-y-1 py-3 wrap-anywhere">
                <div className="flex flex-wrap items-baseline justify-between gap-1">
                  <strong>
                    {item.device} · {label}
                  </strong>
                  <Time at={item.at} clock className="text-sm text-mute" />
                </div>
                <p className="text-sm text-fg2">{scopes}</p>
                {by && <p className="text-sm text-mute">{t("Changed by {name}", { name: by })}</p>}
              </li>,
            ];
          });
          return rows.length ? (
            <ol className="divide-y divide-line">{rows}</ol>
          ) : (
            <p role="status">
              {changes.length ? t("No changes match this search.") : t("No changes to access yet.")}
            </p>
          );
        }}
      </Load>
    </Dialog>
  );
}
