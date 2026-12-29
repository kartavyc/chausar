import { ChevronRight } from "lucide-react";
import type { Connection, McpServer } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { usesLegacySse } from "@/features/connections/http-transport";
import { sameAddress } from "@/features/connections/plugin-folder";
import { googleGrant, grantLabel, isGoogle } from "@/features/connections/google-access";
import { t, tn } from "@/i18n";
import { Button, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { accountLabel } from "./app-account-actions";
import type { AppGuide, LocalAccount, WebAccount } from "./app-catalog";
import type { ReviewTarget } from "./app-review";
import { directService, directServiceAccounts, matchesProgram, serviceProgram } from "./app-service-routes";
import { serviceQuery, serviceWords, services, variantLabel, type Service } from "./app-services-index";
import { packageLauncher, type LocalProgramPlan } from "./app-service-programs";

export type SavedListing = { service: Service; account: Connection | LocalAccount };

const programs = services.flatMap((service) => {
  const program = serviceProgram(service);
  return program ? [{ service, program }] : [];
});
const connectors = services.filter(directService);

function matches(words: string[], ...values: string[]) {
  const text = values.join(" ").normalize("NFKC").toLowerCase();
  return words.every((word) => text.includes(word));
}

function accountStatus(s: McpServer, guide?: AppGuide, program?: LocalProgramPlan) {
  if (s.restricted) return t("This tool server is unavailable under this workspace’s policy.");
  if (s.offered && (!s.offered.current || !s.offered.assigned)) return t("Offer withdrawn");
  if (!s.enabled) return t("Switched off");
  if (s.asking || s.reconnect_epoch || s.state === "failed") return t("Needs you");
  if (s.transport.kind === "http") {
    if (guide && usesLegacySse(s.transport)) return t("Needs you");
    const headers = Object.keys(s.transport.headers ?? {}).map((k) => k.toLowerCase());
    if ((guide?.login || s.account_of) && !headers.length && !s.signed_in) return t("Sign in");
    if (guide?.web && !guide.login && guide.web.fields.some((f) => !headers.includes(f.header.toLowerCase())))
      return t("Access key");
  } else {
    if (packageLauncher(s.transport.command)) return t("Needs you");
    const keys = new Set(Object.keys(s.transport.env ?? {}));
    if (program?.fields.some((field) => !keys.has(field.env))) return t("Access key");
  }
  if (s.state !== "ready") return t("Not tried yet");
  if (!s.tools.length)
    return s.withheld?.length
      ? t("All listed tools are blocked. Choose tools to allow access.")
      : t("No tools available for agents. Check the server to refresh its list.");
}

function directStatus(account: Connection) {
  if (account.state === "signing_in") return t("Setup incomplete");
  if (account.orphaned || account.problem || account.state !== "ready" || !account.account)
    return t("Needs you");
  if (isGoogle(account.connector)) {
    const grant = googleGrant(account.connector, account.scopes);
    if (grant !== "full") return grantLabel(grant);
  }
  return t("Direct setup");
}

export function SavedApps({
  query,
  guides,
  web,
  local,
  review,
  show,
  only,
  reset,
}: {
  query: string;
  guides: AppGuide[];
  web: WebAccount[];
  local: LocalAccount[];
  review: (target: ReviewTarget) => void;
  show: (target: SavedListing) => void;
  only: boolean;
  reset: () => void;
}) {
  const ws = useWorkspace();
  const canRead = useHas("connections.list");
  const direct = useOp("connections.list", {}, { enabled: canRead, topics: ["connections"] });
  const words = serviceQuery(query).split(/\s+/).filter(Boolean);
  const rows = [...web, ...local].flatMap((account) => {
    const http = account.transport.kind === "http" ? account.transport.url : undefined;
    const guide = http ? guides.find((g) => sameAddress(g.url, http)) : undefined;
    const program =
      account.transport.kind === "stdio"
        ? programs.find((p) => matchesProgram(p.program, account as LocalAccount))
        : undefined;
    const name = guide?.name ?? (program ? program.service.name : "");
    const destination = account.transport.kind === "http" ? account.transport.url : account.transport.command;
    const variant = variantLabel(name);
    const address = variant ? variant + " · " + destination : destination;
    const label = accountLabel(account);
    const status = accountStatus(account, guide, program?.program);
    const fields = [label, name, serviceWords(name), guide?.task ?? "", guide?.keywords ?? "", destination];
    // Do not index descriptions, blocked tools, private parameters or launch arguments.
    const tool =
      !status && query
        ? account.tools.find((item) => matches(words, ...fields, cleanText(item.name)))
        : undefined;
    if (!tool && !matches(words, ...fields)) return [];
    return [
      {
        id: account.id,
        label,
        address,
        status: status ?? tn(account.tools.length, "1 tool listed", "{n} tools listed"),
        match: tool && !matches(words, ...fields) ? cleanText(tool.name) : undefined,
        click: () => {
          if (http) review({ url: http, guide, account: account.id });
          else if (program) show({ service: program.service, account: account as LocalAccount });
          else openPanel("mcp", account.id);
        },
      },
    ];
  });
  const connected = connectors.flatMap((service) =>
    directServiceAccounts(directService(service)!, ws.id, canRead && !direct.error ? (direct.data ?? []) : [])
      .filter((a) => matches(words, service.name, accountLabel(a), serviceWords(service.name)))
      .map((account) => ({
        id: account.id,
        label: accountLabel(account),
        address: service.name,
        status: directStatus(account),
        match: undefined,
        click: () => show({ service, account }),
      })),
  );
  const results = [...connected, ...rows];
  if (!only && !results.length) return null;
  return (
    <section className="mb-4 space-y-2" aria-label={t("Saved in this workspace")}>
      <h3 className="font-medium">{t("Saved in this workspace")}</h3>
      {results.length > 0 && (
        <div className="grid gap-x-6 md:grid-cols-2">
          {results.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={item.click}
              className="flex min-w-0 items-center gap-3 rounded-lg border-t border-line p-2.5 text-left hover:bg-hover"
            >
              <span className="min-w-0 flex-1 wrap-anywhere">
                <bdi className="font-medium">{item.label}</bdi>
                <bdi className="block text-sm text-fg2">{item.address}</bdi>
                {item.match && (
                  <span className="block text-sm">
                    {t("From the service")} · <bdi>{item.match}</bdi>
                  </span>
                )}
                <span className="block text-xs text-fg2">{item.status}</span>
              </span>
              <ChevronRight aria-hidden className="shrink-0 text-mute" size={16} />
            </button>
          ))}
        </div>
      )}
      {canRead && direct.error ? (
        <div role="alert" className="flex flex-wrap items-center gap-2">
          {t("Could not check your existing connections.")}
          <Button size="sm" onClick={() => void direct.refetch()}>
            {t("Try again")}
          </Button>
        </div>
      ) : canRead && direct.isPending ? (
        <Waiting />
      ) : (
        !results.length && (
          <div className="space-y-2">
            <p role="status">
              {query ? t("No matches. Try another name or filter.") : t("No apps added yet.")}
            </p>
            <Button size="sm" onClick={reset}>
              {t("Browse app directory")}
            </Button>
          </div>
        )
      )}
    </section>
  );
}
