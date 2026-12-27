import type { PanelProps } from "@/shell/feature";
import { useOp } from "@/engine";
import { useDraftKey } from "@/features/chat/drafts";
import { useWritableHere } from "@/features/chat/draft-writer";
import { usePath } from "@/shell/router";
import { Panel } from "@/shell/panel";
import { t } from "@/i18n";
import { OwnerBrowser } from "./access";
import { tabSite } from "./words";
import { LiveTab } from "./live";

/** One tab beside a chat: the same live view, narrower. */
export default function TabPanel({ id }: PanelProps) {
  const chat = usePath("/chat/:id")?.id;
  const writer = useWritableHere(useDraftKey(chat ?? "new"));
  return (
    <OwnerBrowser>
      {chat && chat !== "new" && !writer ? (
        <Panel title={t("Browser")} openAs={"/browser?tab=" + encodeURIComponent(id)}>
          <p className="text-sm text-fg2">
            {t(
              "The page is hidden while this window cannot edit the chat. Continue writing here to show it again.",
            )}
          </p>
        </Panel>
      ) : (
        <Selected key={JSON.stringify([id, chat])} id={id} />
      )}
    </OwnerBrowser>
  );
}

function Selected({ id }: PanelProps) {
  const tab = useOp("browser.tab", { tab: id }, { topics: ["browser_tabs", "browser_profiles"] });
  const name = tab.data && !tab.error && tab.data.state !== "closed" ? tabSite(tab.data) : "";
  return (
    <Panel flush title={t("Browser")} tabTitle={name} openAs={"/browser?tab=" + encodeURIComponent(id)}>
      <LiveTab id={id} compact />
    </Panel>
  );
}
