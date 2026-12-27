import { Example } from "./example";
import { WelcomeInvites } from "@/shell/join";
import { useState } from "react";
import { type Provider, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Logo, Section, Segmented, Spinner, prefs, useStore } from "@/kit";
import { go } from "@/shell/router";
import { hasAnswered, useAsking } from "@/features/ai/ask";
import { nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { useRole, useMay } from "@/shell/role";

/**
 * Needed until an AI that was chosen has really replied. One that stops working later is fixed where
 * the work is, never by taking the whole window away.
 */
export function useFirstStart(): boolean | undefined {
  const { has, query, list } = useProviders();
  const asking = useAsking();
  const ws = useWorkspace().id;
  const started = useStore(prefs, (p) => p.lookedAround.includes(ws));
  // Connecting an AI is the owner's. Somebody who may not is never held at this page.
  const role = useRole();
  const may = useMay("providers.connect");
  if (role === undefined) return undefined;
  if (!may) return false;
  if (!has || started || query.error) return false;
  if (!query.data) return undefined;
  return !list.some((p) => hasAnswered(p) && !asking[p.id]);
}

export function First() {
  const { query, list, looking, look } = useProviders(true);
  const ws = useWorkspace().id;
  const language = useStore(prefs, (p) => p.language);
  const [more, setMore] = useState(false);
  const asking = useAsking();
  const pc = useComputer();
  // In the engine's order: those Chausar can hold first, then by how near each is to working.
  const here = list.filter((p) => p.kind !== "api" && p.state !== "not_installed");
  const keys = list.filter((p) => p.kind === "api");
  const absent = list.filter((p) => p.kind !== "api" && p.state === "not_installed");
  const start = (to = "/") => {
    prefs.set((p) => ({ ...p, lookedAround: [...new Set([...p.lookedAround, ws])] }));
    go(to);
  };
  const none = !here.length && !looking;
  // With nothing here, the first two are the ones most people already have a plan for.
  const offered = none && !more ? absent.slice(0, 2) : absent;
  const hidden = absent.length - (none ? offered.length : more ? absent.length : 0);
  const busy = Object.values(asking).some(Boolean);
  const rows = (some: Provider[], how: { main?: boolean; plain?: boolean } = {}) => (
    <List>
      {some.map((p, i) => (
        <ProviderRow
          key={p.id}
          p={p}
          plain={how.plain}
          // One with a warning is never the one we put forward.
          main={how.main && !busy && i === 0 && !p.note && nextFor(p) !== null}
          onReady={() => start()}
        />
      ))}
    </List>
  );
  return (
    <main className="h-dvh overflow-y-auto">
      <title>Chausar</title>
      <div className="mx-auto flex min-h-full max-w-[36rem] flex-col px-6 py-10 narrow:px-4 narrow:py-6">
        <header className="flex items-center justify-between">
          <Logo size={28} />
          <Segmented
            label={t("Language")}
            value={language}
            onChange={(v) => prefs.set((p) => ({ ...p, language: v }))}
            options={[
              { value: "en", label: "English" },
              { value: "hi", label: "हिन्दी" },
            ]}
          />
        </header>
        <h1 className="mt-[9vh] text-2xl font-semibold text-balance narrow:mt-10">
          {t("Which AI should do the work?")}
        </h1>
        <div className="mb-6 mt-2 flex flex-wrap items-center justify-between gap-2">
          <p className="text-read text-fg2" role="status">
            {none ? pc.none : t("Use one you already have, or add a key. You can change it at any time.")}
          </p>
          <Example first />
        </div>
        <WelcomeInvites />
        {query.error && <ErrorNote className="mb-8" error={query.error} onRetry={look} />}
        {here.length > 0 && <Section title={pc.on}>{rows(here, { main: true })}</Section>}
        {looking && !here.length && (
          <p className="mb-8 flex items-center gap-2 text-fg2" role="status">
            <Spinner /> {pc.looking}
          </p>
        )}
        {none && offered.length > 0 && (
          <Section title={t("To install")}>{rows(offered, { main: true })}</Section>
        )}
        {keys.length > 0 && (
          <Section title={t("With a key, paid for as it is used")}>{rows(keys, { plain: true })}</Section>
        )}
        {!none && more && absent.length > 0 && <Section title={t("To install")}>{rows(absent)}</Section>}
        {hidden > 0 && (
          <Button kind="ghost" className="-ml-3 -mt-6 self-start" onClick={() => setMore(true)}>
            {t("Show {n} more to install", { n: hidden })}
          </Button>
        )}
        <div className="mt-auto flex flex-wrap gap-2">
          <Button kind="ghost" className="-ml-3" onClick={() => start()}>
            {t("Look around first")}
          </Button>
          <Button kind="ghost" onClick={() => start("/market?kind=playbook")}>
            {t("Find a business to start")}
          </Button>
        </div>
      </div>
    </main>
  );
}
export default First;
