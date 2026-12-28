import type { Me } from "@/contracts";
import type { Server } from "@/engine/servers";
import { t } from "@/i18n";
import { may } from "./role";

export type AccountMenuExportKind = "workspace" | "diagnostics";

export type AccountMenuExportAction = {
  kind: AccountMenuExportKind;
  path: "/settings/data" | "/settings/privacy";
  label: string;
  hint: string;
};

export type AccountMenuExportScope = {
  owner: boolean;
  remote: boolean;
  local: boolean;
  actions: AccountMenuExportAction[];
};

function isLoopbackUrl(url: string): boolean {
  try {
    return /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname);
  } catch {
    return false;
  }
}

/**
 * Determine which account-menu export destinations the current connection may open.
 * Actions only open their existing trusted review screens and never start an export.
 */
export function accountMenuExportScope({
  online,
  me,
  server,
  host,
  pageOrigin,
  ops,
}: {
  online: boolean;
  me: Me | undefined;
  server: Pick<Server, "url" | "token">;
  host: Pick<NonNullable<Window["__CHAUSAR__"]>, "url" | "token"> | undefined;
  pageOrigin?: string;
  ops: { has(name: string): boolean } | undefined;
}): AccountMenuExportScope {
  const remote = Boolean(host && (server.url !== host.url || server.token !== host.token));
  const owner = online && me?.role === "owner";
  const ownHost = host
    ? !remote && isLoopbackUrl(server.url)
    : isLoopbackUrl(server.url) &&
      (me?.host_owner === true || (Boolean(pageOrigin) && server.url === pageOrigin));
  const local = ownHost && me?.host_owner !== false;

  if (!owner || !ops) {
    return { owner, remote, local, actions: [] };
  }

  const actions: AccountMenuExportAction[] = [];

  if (
    ops.has("system.backup") &&
    ops.has("transfer.export") &&
    may(me, "system.backup") &&
    may(me, "transfer.export")
  ) {
    actions.push({
      kind: "workspace",
      path: "/settings/data",
      label: local ? t("Export local workspace data") : t("Export workspace data"),
      hint: local
        ? t(
            "Includes chats, records, files and pictures. Keys and passwords stay on this computer. Review before downloading.",
          )
        : t(
            "Includes chats, records, files and pictures from this server. Keys and passwords stay there. Review before downloading.",
          ),
    });
  }

  if (ops.has("system.health") && may(me, "system.health")) {
    actions.push({
      kind: "diagnostics",
      path: "/settings/privacy",
      label: t("Export privacy-safe diagnostics"),
      hint: local
        ? t(
            "Version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
          )
        : t(
            "Server version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
          ),
    });
  }

  return { owner, remote, local, actions };
}
