import { Globe, PanelRight, Plus, X } from "lucide-react";
import { useState } from "react";
import type { Tab } from "@/contracts";
import { useAction, useOp, useCurrentServer, useWorkspace, useHas } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  IconButton,
  List,
  Load,
  Page,
  Row,
  Section,
  Segmented,
  StateLabel,
  type StateWords,
  Time,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { useQueryValue } from "@/shell/router";
import { OwnerBrowser, SharedFilesNote } from "./access";
import { ChromePanel } from "./chrome-panel";
import { LiveTab } from "./live";
import { Downloads, History } from "./keeping";
import { NewTab } from "./new-tab";
import { ProfileLabel, useTabProfiles } from "./profile-label";
import { Profiles } from "./profiles";
import { RecentUseHint } from "./recent-use";
import { Recordings } from "./recordings";
import { host } from "./words";

const words: StateWords = {
  agent: ["quiet", "Open now"],
  asked: ["needs", "Needs you"],
  person: ["quiet", "You"],
  closed: ["done", "Closed"],
};

export default function BrowserScreen() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  return (
    <OwnerBrowser>
      <BrowserWorkspace key={JSON.stringify([server.id, ws.id])} />
    </OwnerBrowser>
  );
}

function BrowserWorkspace() {
  // A click that leaves the address alone is not announced, and the recent use hint needs to see it.
  const tabs = useOp("browser.tabs", {}, { topics: ["browser_tabs"], every: 10_000 });
  const [open, setOpen] = useQueryValue("tab");
  const [adding, setAdding] = useState<string | null>(null);
  const profiles = useTabProfiles();
  const select = useAction("browser.select_tab");
  const canSelect = useHas("browser.select_tab");
  const [view, setView] = useQueryValue("view");
  const [recording, setRecording] = useQueryValue("recording");
  const other = view === "history" || view === "downloads" || view === "recordings" || view === "profiles";
  const status = useOp("browser.status", {});
  const list = (tabs.data ?? []).filter((x) => x.state !== "closed");
  const shown = open ?? list.find((x) => x.state === "asked")?.id ?? list[0]?.id ?? null;
  return (
    <Page
      title={t("Browser")}
      width="full"
      flush
      tools={
        <Segmented
          label={t("Show")}
          value={other ? view : "tabs"}
          onChange={(v) => setView(v === "tabs" ? null : v)}
          options={[
            { value: "tabs", label: t("Tabs") },
            { value: "history", label: t("History") },
            { value: "downloads", label: t("Downloads") },
            { value: "recordings", label: t("Recordings") },
            { value: "profiles", label: t("Profiles") },
          ]}
        />
      }
      actions={
        <>
          <ChromePanel />
          {shown && !other && (
            <IconButton
              icon={PanelRight}
              label={t("Open beside the work")}
              onClick={() => openPanel("browser-tab", shown)}
            />
          )}
          {!other && (
            <Button icon={Plus} onClick={() => setAdding(list.find((x) => x.id === shown)?.profile_id ?? "")}>
              {t("New tab")}
            </Button>
          )}
        </>
      }
    >
      {other ? (
        <div className="h-full min-h-0 overflow-y-auto">
          {view === "history" ? (
            <div className="px-6 pb-10 pt-3 narrow:px-4">
              <History />
            </div>
          ) : view === "downloads" ? (
            <div className="px-6 pb-10 pt-3 narrow:px-4">
              <SharedFilesNote />
              <Downloads />
            </div>
          ) : view === "recordings" ? (
            <Recordings open={setRecording} selected={recording} />
          ) : (
            <Profiles />
          )}
        </div>
      ) : (
        <div className="flex h-full min-h-0 narrow:flex-col">
          <aside className="flex w-72 shrink-0 flex-col border-r border-line px-4 py-3 narrow:max-h-[min(15rem,32dvh)] narrow:w-full narrow:border-b narrow:border-r-0 narrow:py-1">
            {adding !== null && (
              <NewTab
                initial={adding}
                profiles={profiles}
                done={(id) => {
                  setAdding(null);
                  if (id) {
                    // The creation event can arrive while the page still has no title.
                    void tabs.refetch();
                    setOpen(id);
                  }
                }}
              />
            )}
            <div className="min-h-0 overflow-y-auto">
              <Load
                query={tabs}
                isEmpty={() => list.length === 0}
                empty={
                  <Empty icon={Globe} title={t("No tabs open")}>
                    {status.data?.chrome
                      ? null
                      : t("Chrome was not found on this computer. Install it to let agents use the web.")}
                  </Empty>
                }
              >
                {() => (
                  <Section>
                    <List>
                      {list.map((x) => (
                        <TabRow
                          key={x.id}
                          x={x}
                          profile={profiles.label(x.profile_id)}
                          shared={x.profile_id === profiles.shared}
                          selected={x.id === shown}
                          open={() => {
                            if (canSelect) select.mutate({ tab: x.id });
                            setOpen(x.id);
                          }}
                        />
                      ))}
                    </List>
                  </Section>
                )}
              </Load>
            </div>
            <SharedFilesNote compact />
          </aside>
          <main className="min-h-0 min-w-0 flex-1">
            {shown ? <LiveTab key={shown} id={shown} /> : <Empty title={t("Open a tab to see it here")} />}
          </main>
        </div>
      )}
    </Page>
  );
}

function TabRow({
  x,
  profile,
  shared,
  selected,
  open,
}: {
  x: Tab;
  profile: string;
  shared: boolean;
  selected: boolean;
  open: () => void;
}) {
  const close = useAction("browser.close");
  return (
    <Row
      title={
        <>
          {x.title || x.url}
          <span className="sr-only"> · {profile}</span>
        </>
      }
      sub={
        <>
          <span className="flex min-w-0 items-center gap-1">
            <ProfileLabel id={x.profile_id} label={profile} shared={shared} />
            <span className="min-w-0 truncate">· {host(x.url)}</span>
          </span>
          <RecentUseHint tab={x} />
        </>
      }
      selected={selected}
      onOpen={open}
      meta={
        <>
          <StateLabel state={x.state} words={words} />
          <Time at={x.updated_at} className="sr-only" />
        </>
      }
      actions={
        <IconButton
          icon={X}
          label={t("Close tab")}
          size="sm"
          kind="ghost"
          onClick={() => close.mutate({ tab: x.id })}
        />
      }
    />
  );
}
