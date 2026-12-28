import { useEffect, useRef } from "react";
import { UsageChoice } from "@/features/privacy/controls";
import { SpecialistPicker } from "@/features/specialists/picker";
import { Example } from "./example";
import { ComputerPicker } from "@/features/agents/computer-picker";
import { WelcomeInvites } from "@/shell/join";
import { Choices } from "./choices";
import { LocalModelOffer, useLocalSetupAvailable } from "./local-model";
import { useLocalSetup } from "./local-review";
import { useChoosingOpenCode } from "./opencode";
import { useCurrentServer, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Logo, Segmented, prefs, useStore } from "@/kit";
import { go } from "@/shell/router";
import { hasAnswered, useAsking } from "@/features/ai/ask";
import { useProviders } from "@/features/ai/use-providers";
import { useRole, useMay } from "@/shell/role";

/**
 * Needed until an AI that was chosen has really replied. One that stops working later is fixed where
 * the work is, never by taking the whole window away.
 */
export function useFirstStart(): boolean | undefined {
  const { has, query, list } = useProviders();
  const asking = useAsking();
  // Providers are shared by workspaces on one server. Older builds saved the
  // workspace ID when someone chose to explore before connecting an AI.
  const { url } = useCurrentServer();
  const ws = useWorkspace().id;
  const started = useStore(prefs, (p) => p.lookedAround.includes(url) || p.lookedAround.includes(ws));
  // Connecting an AI is the owner's. Somebody who may not is never held at this page.
  const role = useRole();
  const may = useMay("providers.connect");
  const localSetup = useLocalSetupAvailable();
  const { attempt } = useLocalSetup();
  const choosingOpenCode = useChoosingOpenCode();
  const choosing = (localSetup && !!attempt) || choosingOpenCode;
  const answered = list.some((p) => hasAnswered(p) && !asking[p.id]);
  // A new device can join a server that already has a working program. Remember
  // that here too, so checking or disconnecting the last program keeps Settings open.
  useEffect(() => {
    if (role === undefined || !may || !has || started || choosing || query.error || !query.data || !answered)
      return;
    prefs.set((p) => (p.lookedAround.includes(url) ? p : { ...p, lookedAround: [...p.lookedAround, url] }));
  }, [role, may, has, started, choosing, query.error, query.data, answered, url]);
  if (role === undefined) return undefined;
  if (!may) return false;
  if (!has || started) return false;
  // The provider list can already show a reply while the usual model is being confirmed.
  if (choosing) return true;
  if (query.error) return false;
  if (!query.data) return undefined;
  return !answered;
}

export function First() {
  const ws = useWorkspace().id;
  const { url } = useCurrentServer();
  const choices = useRef<HTMLHeadingElement>(null);
  const language = useStore(prefs, (p) => p.language);
  const start = (to = "/") => {
    prefs.set((p) => ({ ...p, lookedAround: [...new Set([...p.lookedAround, url])] }));
    go(to);
  };
  return (
    <main className="h-dvh overflow-y-auto">
      <title>Chausar</title>
      <div className="mx-auto flex min-h-full max-w-[38rem] flex-col px-6 py-9 narrow:px-4 narrow:py-5">
        <header className="flex items-center justify-between">
          <div className="flex items-center gap-3 text-lg font-semibold tracking-tight">
            <Logo size={26} />
            {t("Chausar")}
          </div>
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
        <h1 className="mt-9 mb-3 text-xl font-semibold tracking-tight narrow:mt-6">
          {t("Where should Chausar run?")}
        </h1>
        <div className="flex flex-wrap gap-2">
          <WelcomeInvites
            key={url}
            current={url}
            onContinue={() => {
              choices.current?.focus();
              choices.current?.scrollIntoView({ block: "start" });
            }}
          />
          <ComputerPicker setupOnly />
        </div>
        <h2
          ref={choices}
          tabIndex={-1}
          className="mt-8 mb-2 scroll-mt-6 text-xl font-semibold tracking-tight"
        >
          {t("Which AI should do the work?")}
        </h2>
        <section
          aria-labelledby="start-protections"
          className="mt-3 mb-5 space-y-2 rounded-lg border border-line p-4 text-sm text-fg2"
        >
          <h2 id="start-protections" className="font-medium text-fg">
            {t("What Chausar asks you to approve")}
          </h2>
          <p>
            {t(
              "By default, an agent can look things up and prepare work in Chausar. It asks before sending, publishing, spending money, deleting or changing permissions.",
            )}
          </p>
          <p>
            {t(
              "Some AI programs use their own tools and may act without a prompt from Chausar. With full access, a program can read or change files, run commands and go online with the permissions of the account running it. You must agree to that access before connecting a program Chausar cannot restrict.",
            )}
          </p>
        </section>
        <LocalModelOffer onReady={() => start()} onReview={() => start("/settings/ai?show=default-ai")} />
        <Choices key={JSON.stringify([url, ws])} firstSetup checkOnOpen={false} onReady={() => start()} />
        <div className="mt-6 flex flex-wrap items-start justify-between gap-x-4 gap-y-3 border-t border-line pt-5">
          <div className="flex flex-wrap items-center gap-2">
            <Button onClick={() => start()}>{t("Look around first")}</Button>
            <Example onChoose={() => start("/?setup=ai")} />
            <SpecialistPicker onCreated={(id) => start(`/agents/${id}`)} />
          </div>
        </div>
        <Button
          kind="ghost"
          size="sm"
          className="mt-2 -ml-2.5 self-start"
          onClick={() => start("/market?kind=playbook")}
        >
          {t("Find a business to start")}
        </Button>
        <UsageChoice setup />
      </div>
    </main>
  );
}
export default First;
