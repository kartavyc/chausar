import { ChevronDown, Laptop, Server } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";
import { useCurrentServer, useEngine, useHas, useStatus } from "@/engine";
import { isOwnComputer } from "@/engine/servers";
import { ComputerPicker } from "@/features/agents/computer-picker";
import { works } from "@/features/ai/ask";
import { useProviders } from "@/features/ai/use-providers";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { usePlace } from "@/shell/router";
import { UsageChoice } from "@/features/privacy/controls";
import { SpecialistPicker } from "@/features/specialists/picker";
import { t } from "@/i18n";
import { ScreenAccess } from "@/features/settings/media-access";
import { Shortcuts } from "@/features/settings/shortcuts";
import { canPickScreen } from "@/shell/screen-picker";
import { useCommands } from "@/shell/commands";
import { Button, Dialog, ErrorNote, isMac, Spinner } from "@/kit";
import { WelcomeInvites } from "@/shell/join";
import { serverLabel } from "@/shell/server-choice";
import { useMay } from "@/shell/role";
import { Choices } from "./choices";
import { Example } from "./example";
import { LocalModelOffer, useLocalSetupAvailable } from "./local-model";
import { useLocalSetup } from "./local-review";

export function ServerInstructions() {
  return (
    <div className="mt-2 w-full border-t border-line pt-3 text-sm text-fg2">
      <p>
        {t(
          "Have your own Linux server? Open the instructions to set it up yourself. Chausar won’t rent a server for you.",
        )}
      </p>
      <ComputerPicker setupOnly />
    </div>
  );
}

type Start = (to?: string) => void;

export function DesktopWelcome({
  header,
  protections,
  accounts,
  start,
  ready,
}: {
  ready: () => void;
  header: ReactNode;
  protections: ReactNode;
  accounts: ReactNode;
  start: Start;
}) {
  const server = useCurrentServer();
  const { url, login } = server;
  const online = useStatus().state === "online";
  const local = !login && url === window.__CHAUSAR__?.url && isOwnComputer(url);
  const title = useRef<HTMLHeadingElement>(null);
  const [computers, showComputers] = useState(false);
  const Location = local ? Laptop : Server;
  const changeView = (open: boolean) => {
    showComputers(open);
    title.current?.focus();
  };
  return (
    <main
      className="h-dvh overflow-y-auto bg-bg"
      onKeyDown={(event) => {
        // An invitation or setup dialog in a portal owns its own Escape.
        if (
          computers &&
          event.key === "Escape" &&
          !event.defaultPrevented &&
          event.currentTarget.contains(event.target as Node)
        ) {
          event.preventDefault();
          changeView(false);
        }
      }}
    >
      <title>Chausar</title>
      <div className="anim-rise mx-auto flex min-h-full max-w-[38rem] flex-col justify-center px-6 py-6 narrow:px-4 narrow:py-5">
        {header}
        <div className="min-w-0 wrap-anywhere rounded-xl border border-line bg-surface p-7 narrow:p-4">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <p className="flex min-w-0 items-center gap-2 text-sm text-fg2 wrap-anywhere">
              <Location size={16} className="shrink-0" aria-hidden />
              {local
                ? isMac
                  ? t("This Mac")
                  : t("This computer")
                : login
                  ? serverLabel(server)
                  : t("Server · {host}", { host: new URL(url).host })}
            </p>
            <Button
              kind="ghost"
              size="sm"
              className="-mx-2 h-auto! min-h-8 max-w-full py-1 whitespace-normal!"
              aria-expanded={computers}
              onClick={() => changeView(!computers)}
            >
              {computers ? t("Back to AI setup") : t("Join a team or switch computers")}
            </Button>
          </div>
          <h1
            ref={title}
            tabIndex={-1}
            className="mb-2 scroll-mt-6 rounded-xs text-2xl font-semibold tracking-tight focus-visible:outline-2! focus-visible:outline-offset-4 focus-visible:outline-focus"
          >
            {computers ? t("Where should Chausar run?") : t("Connect AI")}
          </h1>
          {!computers && online && (
            <>
              <p className="mb-1 text-sm text-fg2">
                {local
                  ? t("Connect your assistant to draft customer replies and quotes. Your work is saved here.")
                  : t(
                      "Your work and AI sign-ins are saved on this server. Only connect an account you trust it with.",
                    )}
              </p>
              {protections}
            </>
          )}
          {computers ? (
            <div className="flex flex-col items-stretch gap-2 [&>button]:h-auto [&>button]:min-h-9 [&>button]:justify-start [&>button]:py-2 [&>button]:text-left [&>button]:whitespace-normal [&>button]:wrap-anywhere">
              <p className="mb-2 text-sm text-fg2">
                {t(
                  "Open a saved server or ask your team for an invitation. Your work stays on the computer where you started it.",
                )}
              </p>
              <WelcomeInvites current={url} onContinue={() => changeView(false)} />
              <ServerInstructions />
            </div>
          ) : null}
          <div hidden={computers}>
            <Connections
              start={start}
              accounts={accounts}
              remote={!local}
              ready={local ? undefined : ready}
            />
          </div>
          <div className="mt-5 flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-4">
            {online && (
              <Button kind="ghost" size="sm" className="-ml-2" onClick={() => start()}>
                {t("Look around first")}
              </Button>
            )}
            {online && local && !computers && <CustomerDraft start={start} />}
            <Example onChoose={() => changeView(false)} />
          </div>
          <p className="mt-1 text-sm text-fg2">
            {!online
              ? t("No account or AI charges")
              : local
                ? t(
                    "You can write a draft without AI. To get an answer, choose an AI on Home, then review and send your request.",
                  )
                : t("Explore without charges. You can connect AI later in AI settings.")}
          </p>
        </div>
        <div className="mt-3 flex flex-wrap items-start justify-between gap-1">
          {online && (
            <details className="group min-w-0 open:w-full">
              <summary className="inline-flex min-h-8 cursor-pointer items-center gap-1 rounded-md px-3 text-sm font-medium text-fg2 hover:bg-hover hover:text-fg [&::-webkit-details-marker]:hidden">
                {t("Setup and privacy")}
                <ChevronDown size={14} aria-hidden className="group-open:rotate-180" />
              </summary>
              <div className="mt-2 flex flex-wrap gap-1 [&>button]:h-auto [&>button]:min-h-8 [&>button]:max-w-full [&>button]:whitespace-normal">
                <Button kind="ghost" size="sm" onClick={() => start("/settings/ai?show=ai-accounts")}>
                  {t("AI settings")}
                </Button>
                {local && canPickScreen() && <ScreenGuide />}
                <SpecialistPicker onCreated={(id) => start(`/agents/${id}`)} />
                <Button kind="ghost" size="sm" onClick={() => start("/market?kind=playbook")}>
                  {t("Find a business to start")}
                </Button>
              </div>
              <UsageChoice setup />
            </details>
          )}
        </div>
      </div>
    </main>
  );
}

// Only offer to go to Home when setup isn't covering a particular document
// or request. The normal draft offer preserves existing text and attachments.
function CustomerDraft({ start }: { start: Start }) {
  const { path, query } = usePlace();
  const offer = useOfferDraft("home");
  const canSend = useHas("messages.send");
  const maySend = useMay("messages.send");
  const providers = useProviders();
  // Home can draft offline. With an answered account it enables sending, so
  // let the owner finish resolving any default or access problem here first.
  if (
    !canSend ||
    !maySend ||
    (path !== "/" && path !== "/start") ||
    query?.size ||
    !providers.query.data ||
    providers.query.error ||
    providers.query.isFetching ||
    providers.list.some(works)
  )
    return null;
  return (
    <Button
      size="sm"
      kind="ghost"
      className="h-auto! min-h-8 max-w-full py-1 whitespace-normal!"
      onClick={() => {
        offer(
          t(
            "A customer wants 50 printed bags by Friday. Draft a short reply asking for the size, design and delivery PIN code. Don’t promise a price or date. Don’t send anything.",
          ),
        );
        start();
      }}
    >
      {t("Open a sample request on Home")}
    </Button>
  );
}

function Connections({
  start,
  accounts,
  remote,
  ready,
}: {
  start: Start;
  accounts: ReactNode;
  remote: boolean;
  ready?: () => void;
}) {
  const online = useStatus().state === "online";
  const engine = useEngine();
  const mayConnect = useMay("providers.connect");
  const { query, list } = useProviders();
  const { attempt, scope } = useLocalSetup();
  const server = useCurrentServer();
  const local = useLocalSetupAvailable();
  const hasAdd = useHas("providers.add");
  const mayAdd = useMay("providers.add");
  if (!online)
    return (
      <div className="space-y-3">
        <p role="status">{t("Waiting to reconnect. You can try an example offline.")}</p>
        <Button kind="primary" onClick={engine.retryNow}>
          {t("Try again")}
        </Button>
      </div>
    );
  if (!mayConnect) return <p>{t("The owner still has to connect an AI.")}</p>;
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (query.isPending) return <Spinner label={t("Loading")} />;
  return (
    <Choices
      firstSetup
      checkOnOpen={false}
      onReady={ready}
      welcome={{
        remote,
        optionsKey: JSON.stringify(["chausar.start.options", scope, server.login?.number]),
        resume: list.some((p) => p.connected || p.default),
        review: !!(local && !remote && attempt),
        local:
          local && !remote
            ? (primary) => (
                <LocalModelOffer
                  desktop
                  primary={primary}
                  onReview={() => start("/settings/ai?show=default-ai")}
                />
              )
            : null,
        accounts: hasAdd && mayAdd && accounts,
      }}
    />
  );
}

function ScreenGuide() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button kind="ghost" size="sm" onClick={() => setOpen(true)}>
        {t("Set up screen questions")}
      </Button>
      {open && (
        <Dialog
          open
          title={t("Ask about screen")}
          onOpenChange={setOpen}
          actions={<Button onClick={() => setOpen(false)}>{t("Done")}</Button>}
        >
          <ScreenGuideBody />
        </Dialog>
      )}
    </>
  );
}

function ScreenGuideBody() {
  const shortcut = useCommands().find((c) => c.id === "chat.screen")?.shortcut;
  return (
    <div className="space-y-4">
      <p className="text-sm">
        {t(
          "Choose an area and cover private details before you send it. Checking access here does not take a picture.",
        )}
      </p>
      <ScreenAccess shortcut={shortcut} />
      <Shortcuts screenOnly />
    </div>
  );
}
