import { ChevronDown, ArrowRight, SlidersHorizontal, ShieldCheck, UserRoundPlus, Plug } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AddAccount, useAccountSetup } from "@/features/ai/accounts";
import { AddOwn } from "@/features/ai/add-own";
import { AccountGuide } from "@/features/ai/account-guide";
import { UsageChoice } from "@/features/privacy/controls";
import { SpecialistPicker } from "@/features/specialists/picker";
import { DesktopWelcome, ServerInstructions } from "./welcome";
import { Example } from "./example";
import { WelcomeInvites } from "@/shell/join";
import { Choices } from "./choices";
import { LocalModelOffer, useLocalSetupAvailable } from "./local-model";
import { useLocalSetup } from "./local-review";
import { useChoosingAcpModel } from "./opencode";
import { hasRoute, useSavedChoice } from "./route";
import { useCurrentServer, useHas, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Logo, Segmented, prefs, useStore } from "@/kit";
import { go, usePlace } from "@/shell/router";
import { works, useAsking } from "@/features/ai/ask";
import { useProviders } from "@/features/ai/use-providers";
import { useRole, useMay } from "@/shell/role";

/**
 * Needed until an AI that was chosen has really replied. One that stops working later is fixed where
 * the work is, never by taking the whole window away.
 */
export function useFirstStart(): boolean | undefined {
  const needed = useSetupDecision();
  const { state } = useStatus();
  // An interrupted welcome can offer a transport retry, never cached access.
  const [inSetup, remember] = useState(needed === true);
  if (globalThis.window?.__CHAUSAR__?.platform === "desktop") {
    if (needed !== undefined && needed !== inSetup) remember(needed);
    if (state === "connecting" && inSetup) return true;
  }
  return needed;
}

function useSetupDecision(): boolean | undefined {
  const { has, query, list } = useProviders();
  const asking = useAsking();
  // Providers are shared by workspaces on one server. Older builds saved the
  // workspace ID when someone chose to explore before connecting an AI.
  const { url, login } = useCurrentServer();
  const ws = useWorkspace().id;
  const { path } = usePlace();
  const visited = useStore(prefs, (p) => p.lookedAround);
  const started = visited.includes(url) || visited.includes(ws);
  // Connecting an AI is the owner's. Somebody who may not is never held at this page.
  const role = useRole();
  const may = useMay("providers.connect");
  const localSetup = useLocalSetupAvailable();
  const { attempt } = useLocalSetup();
  const choosingAcpModel = useChoosingAcpModel();
  const choosing = (localSetup && !!attempt) || choosingAcpModel;
  // A test can succeed while an earlier, broken connection is still the default,
  // or while this business still has no permission to use the program.
  const usual = list.find((p) => p.default && works(p) && !asking[p.id]);
  // A single connection is implicitly the default. For a program with a catalogue
  // that isn't proof the tested model was saved before the app closed.
  const hasChoices = useHas("providers.choices");
  const host = globalThis.window?.__CHAUSAR__;
  const desktop = host?.platform === "desktop" && host.url === url && !login;
  const standalone = path === "/start" && desktop;
  const verify = !!usual && hasChoices && may && (!started || standalone);
  const choice = useSavedChoice(usual, verify, desktop);
  const answered =
    !!usual &&
    !query.isFetching &&
    (!verify || (!!choice.data && !choice.error && !choice.isFetching)) &&
    hasRoute(usual, verify ? choice.data?.default : undefined);
  // A new device can join a server that already has a working program. Remember
  // that here too, so checking or disconnecting the last program keeps Settings open.
  useEffect(() => {
    // Upgrade the old workspace marker before a workspace switch can strand
    // the owner in setup. This is a navigation preference, never a grant.
    if (role === undefined || !may || !has) return;
    // A saved default can become usable on reload, after granting access or
    // while another window is open. None of those paths fires a row callback.
    if (standalone && !choosing && !query.error && answered) go("/", { replace: true });
    if (visited.includes(url)) return;
    if (!started && (choosing || query.error || !query.data || !answered)) return;
    prefs.set((p) => (p.lookedAround.includes(url) ? p : { ...p, lookedAround: [...p.lookedAround, url] }));
  }, [role, may, has, started, choosing, query.error, query.data, answered, url, visited, standalone]);
  if (role === undefined) return undefined;
  if (!may) return false;
  if (!has || (started && !standalone)) return false;
  // The provider list can already show a reply while the usual model is being confirmed.
  if (choosing) return true;
  if (query.error) return true;
  if (!query.data) return undefined;
  if (verify && choice.isPending) return desktop ? true : undefined;
  if (standalone) return true;
  // A returning owner may have working accounts but no usable default.
  // Let them open a specific screen to review costs or repair the choice.
  // Home still requires an answer from the default. Never select a substitute.
  if (path === "/settings/ai" && usual && !answered) return false;
  if (path !== "/" && !usual && list.some((p) => works(p) && !asking[p.id])) return false;
  return !answered;
}

export function First() {
  const ws = useWorkspace().id;
  const { url, login } = useCurrentServer();
  const { path, query } = usePlace();
  // Setup normally covers the requested page. Uncover it in place, including
  // its document, draft and query. Only the standalone setup route needs an exit.
  const ready = () => {
    if (path === "/start") go("/", { replace: true });
    else if (path === "/" && !query?.size) go("/");
  };
  const choices = useRef<HTMLHeadingElement>(null);
  const language = useStore(prefs, (p) => p.language);
  const start = (to?: string) => {
    prefs.set((p) => ({ ...p, lookedAround: [...new Set([...p.lookedAround, url])] }));
    // Exploring dismisses setup where the owner arrived, including a link to a pending decision.
    if (to) go(to);
    else if (path === "/start") ready();
  };
  const header = (
    <header className="mb-5 flex flex-wrap items-center justify-between gap-3 px-1">
      <div className="flex items-center gap-3 text-lg font-semibold tracking-tight">
        <Logo size={26} />
        {t("Chausar")}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm text-fg2">{t("Language")}</span>
        <Segmented
          label={t("Language")}
          value={language}
          onChange={(v) => prefs.set((p) => ({ ...p, language: v }))}
          options={[
            { value: "en", label: "English" },
            { value: "hi", label: "हिन्दी" },
          ]}
        />
      </div>
    </header>
  );
  const protections = (
    <section aria-labelledby="start-protections" className="mb-5 text-sm text-fg2">
      <p>{t("A short test may use your plan or cost money.")}</p>
      <details className="group mt-2">
        <summary className="-mx-1 inline-flex max-w-full cursor-pointer items-center gap-1.5 rounded-sm px-1 py-1 font-medium text-fg2 transition-colors hover:bg-hover hover:text-fg [&::-webkit-details-marker]:hidden">
          <ShieldCheck size={15} strokeWidth={1.75} aria-hidden className="shrink-0" />
          <h2 className="inline font-medium" id="start-protections">
            {t("What Chausar asks you to approve")}
          </h2>
          <ChevronDown
            size={14}
            aria-hidden
            className="shrink-0 transition-transform group-open:rotate-180"
          />
        </summary>
        <p className="mt-2">
          {t(
            "By default, an agent can look things up and prepare work in Chausar. It asks before sending, publishing, spending money, deleting or changing permissions.",
          )}
        </p>
        <p className="mt-2">
          {t(
            "Some AI programs use their own tools and may act without a prompt from Chausar. With full access, a program can read or change files, run commands and go online with the permissions of the account running it. You must agree to that access before connecting a program Chausar cannot restrict.",
          )}
        </p>
      </details>
    </section>
  );
  if (globalThis.window?.__CHAUSAR__?.platform === "desktop") {
    return (
      <DesktopWelcome
        key={JSON.stringify([url, ws, login?.number])}
        header={header}
        protections={protections}
        accounts={<MoreConnections />}
        start={start}
        ready={ready}
      />
    );
  }
  return (
    <main className="h-dvh overflow-y-auto bg-bg">
      <title>Chausar</title>
      <div className="anim-rise mx-auto flex min-h-full max-w-[63rem] flex-col justify-center px-8 py-8 narrow:max-w-xl narrow:px-4 narrow:py-6">
        {header}
        <div className="grid min-w-0 grid-cols-[minmax(15rem,0.85fr)_minmax(0,1.65fr)] grid-rows-[1fr_auto] items-stretch narrow:grid-rows-none overflow-hidden rounded-xl border border-line bg-surface shadow-[0_2px_4px_-2px_var(--line),0_14px_36px_-24px_var(--line-strong)] narrow:grid-cols-1">
          <div className="flex min-w-0 flex-col border-r border-line bg-inner p-7 narrow:border-r-0 narrow:border-b narrow:p-5">
            <h1 className="mb-4 text-lg font-semibold tracking-tight">{t("Where should Chausar run?")}</h1>
            <div className="flex flex-col items-stretch gap-2.5 [&>button]:h-auto [&>button]:min-h-9 [&>button]:justify-start [&>button]:py-2 [&>button]:text-left [&>button]:whitespace-normal [&>button]:wrap-anywhere narrow:flex-row narrow:flex-wrap">
              <WelcomeInvites
                key={url}
                current={url}
                onContinue={() => {
                  choices.current?.focus();
                  choices.current?.scrollIntoView({ block: "start" });
                }}
              />
              <ServerInstructions />
            </div>
            <div className="mt-7 flex flex-wrap items-center gap-2 border-t border-line pt-6 narrow:mt-4 narrow:pt-4">
              <h2 className="mb-1 w-full text-sm font-medium text-fg2">{t("No account or AI charges")}</h2>
              <Button className="gap-2" onClick={() => start()}>
                {t("Look around first")}
                <ArrowRight size={15} aria-hidden />
              </Button>
              <Example
                onChoose={() =>
                  path === "/" && !query?.size ? start("/?setup=ai") : choices.current?.focus()
                }
              />
            </div>
            <div className="-mx-2 mt-7 flex flex-col items-start gap-1 narrow:mt-3 narrow:flex-row narrow:flex-wrap">
              <Button
                kind="ghost"
                size="sm"
                icon={SlidersHorizontal}
                onClick={() => start("/settings/ai?show=ai-accounts")}
              >
                {t("AI settings")}
              </Button>
              <SpecialistPicker onCreated={(id) => start(`/agents/${id}`)} />
              <Button kind="ghost" size="sm" onClick={() => start("/market?kind=playbook")}>
                {t("Find a business to start")}
              </Button>
            </div>
          </div>
          <div className="row-span-2 min-w-0 p-8 narrow:row-span-1 narrow:p-5">
            <h2
              ref={choices}
              tabIndex={-1}
              className="mb-2 scroll-mt-8 rounded-xs text-2xl font-semibold tracking-tight narrow:text-xl focus-visible:outline-2! focus-visible:outline-offset-4 focus-visible:outline-focus"
            >
              {t("Which AI should do the work?")}
            </h2>
            <p className="mb-2 text-sm text-fg2">
              {t(
                "Use an existing AI plan, or try a model on the computer running Chausar. A key has its own bill.",
              )}
            </p>
            {protections}
            {/* A row can finish before the new default and workspace access reach the list.
                Only useFirstStart marks the server ready after both reads agree. */}
            <LocalModelOffer onReady={ready} onReview={() => start("/settings/ai?show=default-ai")} />
            <Choices key={JSON.stringify([url, ws])} firstSetup checkOnOpen={false} onReady={ready} />
            <MoreConnections key={JSON.stringify(["more", url, ws])} />
          </div>
          <div className="col-start-1 row-start-2 min-w-0 border-r border-line bg-inner px-7 pb-7 narrow:row-auto narrow:border-r-0 narrow:bg-surface narrow:px-5 narrow:pb-5">
            <UsageChoice setup />
          </div>
        </div>
      </div>
    </main>
  );
}
function MoreConnections() {
  const [adding, add] = useState<"account" | "own">();
  const may = useMay("providers.add");
  const supported = useHas("providers.add");
  const named = useAccountSetup();
  if (!may || !supported) return null;
  return (
    <div className="mt-4 first:mt-0">
      <details className="group">
        <summary className="-mx-2 inline-flex cursor-pointer items-center gap-1.5 rounded-md px-2 py-1.5 text-sm font-medium text-fg2 transition-colors hover:bg-hover hover:text-fg [&::-webkit-details-marker]:hidden">
          <ChevronDown size={15} aria-hidden className="transition-transform group-open:rotate-180" />
          {t("More ways to connect")}
        </summary>
        {named && (
          <p className="mt-2 text-sm text-fg2">
            {t("Add another sign-in or key for this workspace. Your existing accounts stay as they are.")}
          </p>
        )}
        <div className="mt-3 flex flex-wrap items-center gap-2">
          {named && (
            <Button icon={UserRoundPlus} onClick={() => add("account")}>
              {t("Add account")}
            </Button>
          )}
          <Button icon={Plug} onClick={() => add("own")}>
            {t("Add your own AI")}
          </Button>
        </div>
        <AccountGuide />
      </details>
      {adding === "account" && named && <AddAccount close={() => add(undefined)} />}
      {adding === "own" && <AddOwn onClose={() => add(undefined)} />}
    </div>
  );
}
export default First;
