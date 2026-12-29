import { useMemo, useState } from "react";
import { Plug, Wrench, X } from "lucide-react";
import type { Agent, RequestedTool } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { useOwner } from "@/shell/role";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, SearchField, useStore } from "@/kit";
import { agentName, cleanText } from "@/features/agents/names";
import { kinds } from "@/features/permissions/lines";
import { ConnectionPicker } from "./connect";
import type { ConnectionRecipient } from "./connection-review";
import { availableTools, matchingTools, sameTool, type ToolOption } from "./tool-choice";
import type { DraftStore } from "./drafts";
import type { Shortcut } from "./suggest-actions";

type Pick = { store: DraftStore; agent: string; term: string; setup?: boolean };
type Item = Shortcut & { request?: RequestedTool };

/** Fetch only on an explicit request, or to validate a saved selection.
 * Typing a message never starts or refreshes an external tool. */
export function useToolChoice(
  draft: DraftStore,
  target: Agent | undefined,
  enabled: boolean,
  mark: string | undefined,
  typed: string,
  start: number,
  area: React.RefObject<HTMLTextAreaElement | null>,
  recipient?: ConnectionRecipient,
) {
  const workspace = useWorkspace().id;
  const owner = useOwner();
  const supported = useHasAll(["messages.tool_choices", "mcp.list"]);
  const [open, setOpen] = useState<Pick>();
  const chosen = useStore(draft, (d) => d.tool);
  const canChoose =
    !!target &&
    supported &&
    !!owner &&
    enabled &&
    target.workspace_id === workspace &&
    target.state === "active" &&
    !target.hidden;
  const mode = canChoose && !chosen && !!mark && typed.startsWith("tool:");
  const term = mode ? typed.slice(5) : "";
  const picker = canChoose && !chosen && open?.store === draft && open.agent === target.id ? open : null;
  const active = canChoose && !!(chosen || mode || picker);
  const { options, failed, pending, retry } = useToolOptions(target?.id ?? "", active);
  const picked = chosen && options.find((x) => sameTool(x.request, chosen));
  const blocked = !!chosen && !picked;
  function close() {
    setOpen(undefined);
  }
  const icon = <Wrench size={17} className="shrink-0 text-accent-text" aria-hidden />;
  const items: Item[] = [];
  function browse() {
    if (canChoose && !chosen) setOpen({ store: draft, agent: target.id, term });
  }
  function select(request: RequestedTool, edit?: { from: string; to: string }) {
    if (!canChoose || !options.some((x) => sameTool(x.request, request))) return false;
    const saved = draft.get();
    if (
      saved.tool ||
      saved.tab ||
      (saved.skill && saved.skill.agent !== request.agent_id) ||
      saved.mentions?.some((mention) => mention.id !== request.agent_id) ||
      (edit && saved.text !== edit.from)
    )
      return false;
    draft.set({ ...saved, tool: request, text: edit?.to ?? saved.text });
    return true;
  }
  if (canChoose && !chosen) {
    if (mode && !pending) {
      const hits = matchingTools(options, term);
      for (const x of hits.slice(0, 6))
        items.push({
          key: x.request.access_id,
          title: x.server + " · " + x.name,
          sub: t(kinds[x.request.effect]),
          lead: icon,
          insert: "",
          request: x.request,
        });
      items.push({
        key: "all-tools",
        insert: "",
        title: t("Browse connected tools"),
        sub: failed
          ? t("Check the list again")
          : hits.length
            ? t("Search all tools or connect an app")
            : t("No available matches. Try another account or app."),
        lead: <Plug size={17} aria-hidden />,
        pick: browse,
        dialog: true,
      });
    } else if (!mode && (mark === "@" || (mark === "/" && start === 0)) && "tool".startsWith(typed)) {
      items.push({
        key: "choose-tool",
        title: mark === "@" ? t("Choose a connected tool") : "/tool",
        insert: mark === "@" ? "@tool:" : "",
        lead: icon,
        sub: t("Pick the tool and account for this request"),
        dialog: mark === "/",
        pick: mark === "/" ? browse : undefined,
      });
    }
  }
  return {
    chosen,
    blocked,
    items,
    mode,
    pending: mode && pending,
    canChoose,
    browse: canChoose && !chosen ? browse : undefined,
    select,
    dialog:
      picker &&
      target &&
      (picker.setup ? (
        <ConnectionPicker initial="" recipient={recipient} onClose={close} returnTo={area} />
      ) : (
        <ToolPicker
          agent={target}
          options={options}
          term={picker.term}
          pending={pending}
          failed={failed}
          retry={retry}
          close={close}
          returnTo={area}
          setup={() => setOpen({ ...picker, setup: true })}
          choose={(request) => {
            if (select(request)) close();
          }}
        />
      )),
    chip: chosen && (
      <div className="flex items-center gap-2 border-b border-line px-3 py-1.5 text-sm">
        {icon}
        <div role="status" className="min-w-0 flex-1 wrap-anywhere">
          {t("Requested tool")} ·{" "}
          <strong>
            {picked ? (
              <bdi title={cleanText(chosen.tool)}>{picked.server + " · " + picked.name}</bdi>
            ) : (
              <SavedTool request={chosen} />
            )}
          </strong>
          {pending ? (
            <span className="block text-xs text-mute">{t("Checking this tool…")}</span>
          ) : blocked ? (
            <span className="block text-xs text-wait-strong">
              {failed && canChoose ? (
                <>
                  {t("Couldn’t check this tool.")}{" "}
                  <button type="button" className="underline" onClick={retry}>
                    {t("Try again")}
                  </button>
                </>
              ) : (
                t("This tool, account or agent is unavailable here. Remove it to continue.")
              )}
            </span>
          ) : (
            target && (
              <span className="block text-xs text-mute">
                {agentName(target)} · {t(kinds[chosen.effect])}
              </span>
            )
          )}
        </div>
        <IconButton
          icon={X}
          label={t("Remove requested tool")}
          onClick={() => {
            draft.set((d) => ({ ...d, tool: undefined }));
            area.current?.focus();
          }}
        />
      </div>
    ),
  };
}

export function useToolOptions(agent: string, active: boolean) {
  const workspace = useWorkspace().id;
  const accounts = useOp("mcp.list", {}, { enabled: active, topics: ["mcp_servers"] });
  const choices = useOp(
    "messages.tool_choices",
    { agent_id: agent },
    { enabled: active, topics: ["mcp_servers", "agents"] },
  );
  const failed = !!(accounts.error || choices.error);
  const pending =
    active &&
    !failed &&
    (accounts.isFetching || choices.isFetching || accounts.isPending || choices.isPending);
  const options = useMemo(
    () =>
      active && !failed && !pending && choices.data && accounts.data
        ? availableTools(workspace, agent, choices.data, accounts.data)
        : [],
    [accounts.data, active, choices.data, failed, pending, agent, workspace],
  );
  function retry() {
    void accounts.refetch();
    void choices.refetch();
  }
  return { options, failed, pending, retry };
}

function shortName(request: RequestedTool) {
  return cleanText(request.tool.split(".").at(-1)).replaceAll("_", " ");
}

/** Never relabel an unavailable account as another one with the same tool name. */
export function SavedTool({ request }: { request: RequestedTool }) {
  const owner = useOwner();
  const workspace = useWorkspace().id;
  const list = useOp("mcp.list", {}, { enabled: !!owner, topics: ["mcp_servers"] });
  const server = owner && list.data?.find((x) => x.id === request.server_id && x.workspace_id === workspace);
  const tool =
    server && server.tools.find((x) => x.access_id === request.access_id && x.tool === request.tool);
  return (
    <bdi title={cleanText(request.tool)}>
      {server ? cleanText(server.title || server.name) + " · " : ""}
      {tool ? cleanText(tool.name) : shortName(request)}
    </bdi>
  );
}

export function ToolPicker({
  agent,
  term,
  options,
  pending,
  failed,
  retry,
  close,
  returnTo,
  setup,
  choose,
  children,
  busy,
}: {
  agent: Agent;
  term: string;
  options: ToolOption[];
  pending: boolean;
  failed: boolean;
  retry: () => void;
  close: () => void;
  returnTo?: React.RefObject<HTMLElement | null>;
  setup: () => void;
  children?: React.ReactNode;
  busy?: boolean;
  choose: (request: RequestedTool) => void;
}) {
  const [query, setQuery] = useState(term);
  const [limit, show] = useState(36);
  const results = matchingTools(options, query);
  return (
    <Dialog
      open
      title={t("Choose a connected tool")}
      returnTo={returnTo}
      onOpenChange={(o) => {
        if (!o) close();
      }}
    >
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {t(
            "{name} can call this connected tool for this message. Browser and other app permissions still apply.",
            {
              name: agentName(agent),
            },
          )}
        </p>
        {children}
        <SearchField
          aria-label={t("Find a tool or account")}
          placeholder={t("Find a tool or account")}
          value={query}
          onChange={(q) => {
            setQuery(q);
            show(36);
          }}
        />
        <div className="max-h-[40dvh] overflow-y-auto">
          {pending ? (
            <p role="status" className="py-4 text-sm text-mute">
              {t("Checking tools…")}
            </p>
          ) : failed ? (
            <div role="alert">
              {t("Couldn’t check the tool list.")}{" "}
              <Button size="sm" onClick={retry}>
                {t("Try again")}
              </Button>
            </div>
          ) : !results.length ? (
            <p role="status" className="py-4 text-sm text-mute">
              {query
                ? t("No available matches. Try another account or app.")
                : t("This agent has no available tools from connected apps.")}
            </p>
          ) : (
            results.slice(0, limit).map((x) => (
              <button
                key={x.request.access_id}
                type="button"
                title={x.request.tool}
                disabled={busy}
                className="flex w-full items-start gap-3 rounded-md px-2 py-2.5 text-left hover:bg-hover"
                onClick={() => choose(x.request)}
              >
                <Wrench aria-hidden size={17} className="mt-0.5 shrink-0 text-accent-text" />
                <span className="min-w-0 flex-1 wrap-anywhere">
                  <span className="block text-sm font-medium">
                    <bdi>{x.server}</bdi> · <bdi>{x.name}</bdi>
                  </span>
                  <span className="block text-xs text-mute">{t(kinds[x.request.effect])}</span>
                </span>
              </button>
            ))
          )}
          {results.length > limit && (
            <Button size="sm" onClick={() => show((n) => n + 36)}>
              {t("Show more")}
            </Button>
          )}
        </div>
        <div className="flex justify-between border-t border-line pt-3">
          <Button size="sm" kind="ghost" disabled={busy} icon={Plug} onClick={setup}>
            {t("Connect an app")}
          </Button>
          <Button size="sm" onClick={close}>
            {t("Cancel")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
