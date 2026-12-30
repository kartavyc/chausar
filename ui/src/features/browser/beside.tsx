import { MoreAction, type ComposerMore } from "../chat/composer-more";
import { ChevronRight, Globe, Hand, Plus } from "lucide-react";
import { useState } from "react";
import type { Profile, Tab } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, IconButton, Load, SearchField, Spinner, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { usePlace } from "@/shell/router";
import { tabSite } from "./words";
import { NewTab } from "./new-tab";
import { ProfileLabel, useTabProfiles } from "./profile-label";
import { RecentUseHint } from "./recent-use";
import { privateEntry } from "./stream";

const needs = [
  "browser.tabs",
  "browser.tab",
  "browser.watch",
  "browser.profiles",
  "browser.take",
  "browser.hand_back",
  "browser.input",
  "browser.select_tab",
] as const;

// Only mounted for an owner. A chat in another panel or the dock does not own
// the current route. Replacing its panel could put a page crop in another chat.
export function BrowserBeside({
  chat,
  mention,
  text,
  more,
}: {
  more?: ComposerMore;
  chat: string;
  mention?: Mention;
  text?: boolean;
}) {
  const { path, query } = usePlace();
  const ready = useHasAll(needs);
  const status = useStatus();
  const [choosing, show] = useState(false);
  if (
    !ready ||
    query.get("compact") === "1" ||
    (path !== "/chat/" + chat && !(path === "/chat" && chat === "new"))
  )
    return null;
  const current = query.get("panel");
  return (
    <>
      <MoreAction
        more={more}
        slot="browser"
        label={t("Browse beside chat")}
        icon={Globe}
        hint={current?.startsWith("browser-tab:") ? t("Watching") : t("Open a tab alongside this chat")}
        disabled={status.state !== "online"}
        onSelect={() => show(true)}
      >
        {text ? (
          <Button icon={Globe} disabled={status.state !== "online"} onClick={() => show(true)}>
            {t("Browse beside chat")}
          </Button>
        ) : (
          <IconButton
            label={t("Browse beside chat")}
            icon={Globe}
            aria-haspopup="dialog"
            disabled={status.state !== "online"}
            pressed={current?.startsWith("browser-tab:") ?? false}
            onClick={() => show(true)}
          />
        )}
      </MoreAction>
      {choosing && status.state === "online" && (
        <BrowserTabPicker
          chat={chat === "new" ? undefined : chat}
          mention={mention}
          current={current}
          done={(id) => {
            show(false);
            if (id) openPanel("browser-tab", id);
          }}
        />
      )}
    </>
  );
}

type Mention = (tab: Tab, profile?: Profile) => (() => void) | undefined;
export function BrowserTabPicker({
  done,
  current,
  mention,
  chat,
  teaching,
}: {
  teaching?: boolean;
  chat?: string;
  done: (id?: string) => void;
  current: string | null;
  mention?: Mention;
}) {
  const [adding, add] = useState(false);
  const [query, search] = useState("");
  const [changed, notice] = useState(false);
  const tabs = useOp("browser.tabs", {}, { topics: ["browser_tabs", "browser_profiles"], every: 3000 });
  const profiles = useTabProfiles();
  const { byId } = useAgents();
  // Which tabs are waiting on you, or held by you, for a request made in this chat.
  const handoffs = useOp(
    "browser.chat_handoffs",
    { conversation_id: chat ?? "" },
    { enabled: !!chat, topics: ["browser_tabs"], every: 3000 },
  );
  const canOpen = useHasAll(["browser.open", "browser.status"]);
  const status = useOp("browser.status", {}, { enabled: canOpen });
  const check = useAction("browser.tabs", { quiet: true });
  const select = useAction("browser.select_tab", { quiet: true });
  const busy = check.isPending || select.isPending;
  const picking = select.isPending ? select.variables.tab : null;
  const error = check.error ?? select.error;
  function pick(tab: Tab) {
    if (busy) return;
    notice(false);
    select.reset();
    // Selection can foreground a headless tab. A stale row must not silently
    // reopen a stopped profile or follow a different site.
    check.mutate(
      {},
      {
        onSuccess: (fresh) => {
          const same = fresh.find((x) => x.id === tab.id);
          if (
            !same?.live ||
            same.state === "closed" ||
            (teaching && (privateEntry(same) || same.checkout)) ||
            same.profile_id !== tab.profile_id ||
            tabSite(same) !== tabSite(tab)
          ) {
            notice(true);
            void tabs.refetch();
            return;
          }
          select.mutate({ tab: tab.id }, { onSuccess: () => done(tab.id) });
        },
      },
    );
  }
  if (adding)
    return (
      <NewTab
        initial=""
        teaching={teaching}
        profiles={profiles}
        done={(id) => {
          if (id) done(id);
          else add(false);
        }}
      />
    );
  const rows = (tabs.data ?? [])
    .filter((x) => x.state !== "closed" && x.live && !(teaching && (privateEntry(x) || x.checkout)))
    .map((x, i) => ({
      tab: x,
      number: i + 1,
      host: tabSite(x) || t("Opening page"),
      profile: profiles.label(x.profile_id),
      agent: x.agent_id ? agentName(byId.get(x.agent_id), { always: true }) : null,
    }))
    .sort((a, b) => Number(b.tab.state === "asked") - Number(a.tab.state === "asked"));
  const term = query.trim().toLowerCase();
  const list = rows.filter((x) => [x.host, x.profile, x.agent].some((s) => s?.toLowerCase().includes(term)));
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) done();
      }}
      title={teaching ? t("Show a task in the browser") : t("Browse beside chat")}
      about={
        teaching
          ? t(
              "Choose a tab or open a new one. Take over, then choose Teach this task. Private pages are excluded.",
            )
          : t("Choose a live tab in this workspace. Watching a page doesn’t add it to the chat.")
      }
      actions={
        <>
          <Button onClick={() => done()}>{t("Cancel")}</Button>
          {canOpen && (
            <Button icon={Plus} kind="primary" disabled={busy} onClick={() => add(true)}>
              {t("New tab")}
            </Button>
          )}
        </>
      }
    >
      {changed && (
        <p role="alert" className="mb-2 text-sm text-fg2">
          {t("That tab changed. Choose a live tab again.")}
        </p>
      )}
      {error && <ErrorNote error={error} />}
      {tabs.error ? (
        <ErrorNote error={tabs.error} onRetry={() => void tabs.refetch()} />
      ) : (
        <Load query={tabs} rows={2}>
          {() => (
            <>
              {(rows.length > 5 || query) && (
                <SearchField
                  value={query}
                  onChange={search}
                  placeholder={t("Find a site, profile or agent")}
                />
              )}
              {!rows.length && !query ? (
                <Empty icon={Globe} className="py-6" title={t("No live tabs")}>
                  {status.data && !status.data.chrome
                    ? t("Chrome was not found on this computer. Install it to let agents use the web.")
                    : canOpen
                      ? t("Start a new tab here, or come back when an agent opens a page.")
                      : null}
                </Empty>
              ) : null}
              {!list.length && query ? <Empty className="py-6" title={t("No matching tabs")} /> : null}
              {list.map(({ tab, host, profile, number, agent }) => {
                const asked = tab.state === "asked";
                const active = current === "browser-tab:" + tab.id;
                const Icon = asked ? Hand : Globe;
                const fromHere =
                  !handoffs.error &&
                  tab.state !== "agent" &&
                  handoffs.data?.some((x) => x.tab === tab.id && x.live && x.state === tab.state);
                const attach =
                  !profiles.query.error &&
                  mention?.(
                    tab,
                    profiles.query.data?.find((p) => p.id === tab.profile_id),
                  );
                return (
                  <div key={tab.id} className="flex min-w-0 items-center gap-1">
                    <button
                      type="button"
                      disabled={busy}
                      aria-current={active || undefined}
                      onClick={() => pick(tab)}
                      className={cx(
                        "flex min-w-0 flex-1 items-center gap-3 rounded-md px-2 py-3 text-left hover:bg-hover disabled:opacity-60",
                        active && "bg-hover",
                      )}
                    >
                      <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-inner text-fg2">
                        <Icon size={17} aria-hidden />
                      </span>
                      <span className="min-w-0 flex-1">
                        <bdi className="block truncate font-medium" title={host}>
                          {host}
                        </bdi>
                        <span className="block truncate text-sm text-fg2">
                          {t("Tab {n}", { n: number })} ·{" "}
                          <ProfileLabel
                            id={tab.profile_id}
                            label={profile}
                            shared={tab.profile_id === profiles.shared}
                          />
                          {agent && (
                            <>
                              {" "}
                              · <bdi>{agent}</bdi>
                            </>
                          )}
                        </span>
                        <RecentUseHint tab={tab} chat={chat} />
                        {fromHere && (
                          <span className="block text-sm text-fg2">
                            {t("The request came from this chat")}
                          </span>
                        )}
                      </span>
                      <span
                        className={cx(
                          "max-w-[38%] text-right text-sm",
                          asked ? "font-medium text-accent-text" : "text-fg2",
                        )}
                      >
                        {asked
                          ? t("Needs you")
                          : tab.state === "person"
                            ? t("You have control")
                            : active
                              ? t("Watching")
                              : t("Open now")}
                      </span>
                      {picking === tab.id ? (
                        <Spinner />
                      ) : (
                        <ChevronRight size={15} aria-hidden className="shrink-0 text-mute" />
                      )}
                    </button>
                    {attach && (
                      <Button
                        kind="ghost"
                        size="sm"
                        disabled={busy}
                        aria-label={t("Mention tab {n} in this draft", { n: number })}
                        onClick={() => {
                          done();
                          attach();
                        }}
                      >
                        {t("Mention")}
                      </Button>
                    )}
                  </div>
                );
              })}
            </>
          )}
        </Load>
      )}
    </Dialog>
  );
}
