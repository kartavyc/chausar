import { useDeferredValue, useState } from "react";
import { Sparkles } from "lucide-react";
import { asError, useOp } from "@/engine";
import { useStartChat } from "@/features/chat/send";
import { Gallery } from "@/features/market/gallery";
import { Bring } from "@/features/market/sources";
import { around } from "@/features/market/screen";
import { ours } from "@/features/market/catalog-hi";
import { healthTone, healthWord } from "@/features/market/words";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Empty, Load, Page, SearchField, Section, Status, Textarea, ErrorNote, Dialog } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { ExportBook } from "./share";

export default function Playbooks() {
  const [search, find] = useState("");
  const [dialog, show] = useState<"ask" | "import">();
  const can = useCan();
  const query = useDeferredValue(search.trim());
  const running = useOp("market.installed", { kind: "playbook" }, { topics: around });
  const books = useOp("market.search", { kind: "playbook", query: query || null }, { topics: around });
  return (
    <Page
      title={t("Playbooks")}
      width="wide"
      actions={
        <>
          {can("market.import") && <Button onClick={() => show("import")}>{t("Import")}</Button>}
          {can("conversations.create") && can("messages.send") && (
            <Button kind="primary" icon={Sparkles} onClick={() => show("ask")}>
              {t("Design with Chausar")}
            </Button>
          )}
        </>
      }
    >
      {dialog === "import" && (
        <Dialog open onOpenChange={() => show(undefined)} title={t("Import a playbook")}>
          <Bring afterImport={() => show(undefined)} />
        </Dialog>
      )}
      {dialog === "ask" && <Ask close={() => show(undefined)} />}
      {running.error && <ErrorNote error={running.error} onRetry={() => void running.refetch()} />}
      {Boolean(running.data?.items.length) && (
        <Section title={t("Your services")}>
          <div className="space-y-2">
            {running.data?.items.map((x) => {
              const i = x.installed;
              if (!i) return null;
              return (
                <div
                  className="flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-4"
                  key={i.installation}
                >
                  <div className="min-w-44 flex-1">
                    <p className="font-medium">{ours(x.identity.kind === "built_in", x.title)}</p>
                    <Status tone={healthTone(i.health)}>{said(healthWord(i.health))}</Status>
                  </div>
                  <ExportBook installation={i.installation} />
                  <Button onClick={() => go("/market/business/" + i.installation)}>
                    {t("Open your business")}
                  </Button>
                </div>
              );
            })}
          </div>
        </Section>
      )}
      <div className="mb-5 flex flex-wrap items-end justify-between gap-4">
        <div className="max-w-lg">
          <h2 className="text-xl font-semibold">{t("Choose a service to sell")}</h2>
          <p className="mt-1 text-sm text-fg2">
            {t(
              "See what you’ll deliver, who does each step and which accounts you’ll need. Adjust the setup before you start.",
            )}
          </p>
        </div>
        <SearchField
          aria-label={t("Search playbooks")}
          placeholder={t("Search playbooks")}
          value={search}
          onChange={find}
          className="w-64 max-w-full narrow:w-full"
        />
      </div>
      <Load query={books}>
        {(result) => (
          <>
            {result.problems.map((p, i) => (
              <p key={i} className="mb-2 text-sm">
                {said(p)}
              </p>
            ))}
            {result.items.length ? (
              <Gallery items={result.items} compact={false} />
            ) : (
              <Empty title={t("Nothing matches that.")} />
            )}
          </>
        )}
      </Load>
    </Page>
  );
}

function Ask({ close }: { close: () => void }) {
  const [text, set] = useState("");
  const start = useStartChat();
  const [busy, wait] = useState(false);
  const [error, fail] = useState<unknown>();
  const ask = async () => {
    if (!text.trim() || busy) return;
    wait(true);
    fail(undefined);
    try {
      await start({
        text: t(
          "Help me build a service around this goal. Look at the available playbooks and compare the closest match to a custom approach. Start with one question about the buyer or the outcome if needed. Then outline one paid delivery, what to automate, how to check the work and the cost assumptions. Keep commercial terms open until I choose them. Do not install, contact anyone or spend money. My goal is {goal}",
          { goal: text.trim() },
        ),
        to: [],
        files: [],
      });
    } catch (e) {
      fail(e);
    } finally {
      wait(false);
    }
  };
  return (
    <Dialog
      open
      title={t("Design with Chausar")}
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
      actions={
        <Button
          kind="primary"
          busy={busy}
          onClick={() => void ask()}
          why={!text.trim() && t("Write your idea first")}
        >
          {t("Start a chat")}
        </Button>
      }
    >
      <label className="space-y-3">
        <span>{t("What do you want to sell, and who would pay for it?")}</span>
        <Textarea value={text} rows={5} onChange={(e) => set(e.target.value)} />
      </label>
      {Boolean(error) && <ErrorNote error={asError(error)} />}
    </Dialog>
  );
}
