import { type MouseEvent, type ReactNode, type RefObject, useId, useRef, useState } from "react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { linkedAsset } from "@/features/content/asset-link";
import { AssetCard } from "./attached";
import { PrivateViewer, usePrivateTab } from "@/features/browser/private-tab";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, cx } from "@/kit";
import { screenFor } from "@/shell/features";
import { go, Link } from "@/shell/router";
import { chatLinkDestination } from "./link-destination";
import { isTrustedChatSite, setChatSiteTrust, useChatLinkScope } from "./trusted-sites";
import { useChatPreference } from "./chat-preferences";
import { usePrivateChatLinkSupport } from "./private-link-support";

const linkLook = "text-link underline decoration-link/35 underline-offset-2 hover:decoration-current";
type Destination = NonNullable<ReturnType<typeof chatLinkDestination>>;

export function renderChatWebLink(href: string, children: ReactNode, standalone = false) {
  const path = href.split("?", 1)[0] ?? "";
  // Keep links to app screens inside the router. Other relative addresses
  // could refer to engine endpoints and never become browser navigation.
  if (path.startsWith("/files/ast_")) return <ChatWebLink href={href}>{children}</ChatWebLink>;
  if (/^\/(?!\/)[\w/-]*(?:\?[^#\\\p{Cc}\p{Cf}]*)?$/u.test(href) && screenFor(path))
    return (
      <button type="button" className={linkLook} onClick={() => go(href)}>
        {children}
      </button>
    );
  return (
    <ChatWebLink href={href} standalone={standalone}>
      {children}
    </ChatWebLink>
  );
}

export function ChatWebLink({
  href,
  children,
  standalone,
}: {
  href: string;
  children: ReactNode;
  standalone?: boolean;
}) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const path = href.startsWith(server.url + "/") ? href.slice(server.url.length) : href;
  if (path.startsWith("/files/ast_")) {
    // Never route or display a signed URL, even in auto-linked text.
    const id = linkedAsset(path, workspace.id);
    return id ? (
      <SavedLink key={JSON.stringify([workspace.id, id])} id={id} />
    ) : (
      <span className="text-fg2">{t("This link belongs to another workspace or is incomplete.")}</span>
    );
  }
  const dest = chatLinkDestination(href, [new URL(server.url).hostname, window.location.hostname]);
  if (!dest)
    return (
      <span>
        {children} <span className="text-sm text-fg2">({t("Link blocked")})</span>
      </span>
    );
  // Show the address supplied in the reply, without contacting the site or
  // repeating query parameters and fragments in the conversation.
  const pathPreview = standalone && children !== href ? new URL(dest.href).pathname : undefined;
  return (
    <WebLink
      path={pathPreview && pathPreview !== "/" && pathPreview.length <= 160 ? pathPreview : undefined}
      key={JSON.stringify([server.url, workspace.id, dest.href])}
      dest={dest}
    >
      {children}
    </WebLink>
  );
}

export function SavedLink({ id }: { id: string }) {
  const [open, show] = useState(false);
  return (
    <>
      <button type="button" className={linkLook} onClick={() => show(true)}>
        {t("Open saved result")}
      </button>
      {open && (
        <Dialog open title={t("Open saved result")} onOpenChange={show}>
          <AssetCard id={id} />
        </Dialog>
      )}
    </>
  );
}

function WebLink({ dest, children, path }: { dest: Destination; children: ReactNode; path?: string }) {
  const pathId = useId();
  const scope = useChatLinkScope();
  const target = useChatPreference("linkTarget");
  const [review, setReview] = useState<"default" | "private" | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const close = () => setReview(null);
  const openDefault = () => {
    window.open(dest.href, "_blank", "noopener,noreferrer");
    close();
  };

  return (
    <>
      <button
        ref={trigger}
        type="button"
        disabled={!target.ready}
        aria-describedby={path ? pathId : undefined}
        className={cx(linkLook, "max-w-full text-left wrap-anywhere")}
        onClick={(event) => {
          if (!event.nativeEvent.isTrusted) return;
          const chosen = target.read();
          if (chosen === "default" && !dest.review && isTrustedChatSite(scope, dest.origin)) openDefault();
          else setReview(chosen);
        }}
      >
        {children}{" "}
        <bdi dir="ltr" className={cx("text-sm text-fg2", path && "block")}>
          ({dest.origin})
          {path && (
            <span id={pathId} aria-hidden className="text-mute">
              {" "}
              {path}
            </span>
          )}
        </bdi>
      </button>
      {review === "default" && (
        <LinkReview dest={dest} trigger={trigger} close={close} openDefault={openDefault} scope={scope} />
      )}
      {review === "private" && (
        <PrivateLinkReview dest={dest} trigger={trigger} close={close} openDefault={openDefault} />
      )}
    </>
  );
}

type ReviewProps = {
  dest: Destination;
  trigger: RefObject<HTMLButtonElement | null>;
  close: () => void;
  openDefault: () => void;
};

function PrivateLinkReview(props: ReviewProps) {
  const supported = usePrivateChatLinkSupport();
  const tab = usePrivateTab(props.close, supported === true);
  if (supported && tab.session)
    return <PrivateViewer {...tab.session} close={props.close} returnTo={props.trigger} />;
  const available = supported && tab.available === true;
  return (
    <LinkReview
      {...props}
      privateChoice={{
        available,
        busy: tab.busy,
        start: () => {
          if (available) void tab.start({ url: props.dest.href }, false);
        },
        error: tab.error && <ErrorNote error={tab.error} />,
      }}
    />
  );
}

function LinkReview({
  dest,
  trigger,
  close,
  openDefault,
  scope,
  privateChoice,
}: ReviewProps & {
  scope?: string | null;
  privateChoice?: { available: boolean | undefined; busy: boolean; start: () => void; error?: ReactNode };
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const [failed, setFailed] = useState(false);
  const trust = !dest.review && scope;
  const activate = (run: () => void) => (event: MouseEvent) => {
    if (event.nativeEvent.isTrusted) run();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title={t("Open link from chat?")}
      about={t("Check the destination before you open it in your browser.")}
      returnTo={trigger}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus();
      }}
      actions={
        <>
          <Button ref={cancel} onClick={close}>
            {t("Cancel")}
          </Button>
          {trust && (
            <Button
              onClick={activate(() => {
                if (setChatSiteTrust(trust, dest.origin, true)) openDefault();
                else setFailed(true);
              })}
            >
              {t("Trust and open")}
            </Button>
          )}
          <Button
            kind={privateChoice && privateChoice.available !== false ? "plain" : "primary"}
            disabled={privateChoice?.busy}
            onClick={activate(openDefault)}
          >
            {privateChoice ? t("Open in default browser") : t("Open once")}
          </Button>
          {privateChoice?.available && (
            <Button
              kind="primary"
              busy={privateChoice.busy}
              disabled={privateChoice.busy}
              onClick={activate(privateChoice.start)}
            >
              {t("Open in Chausar private tab")}
            </Button>
          )}
        </>
      }
    >
      <dl className="space-y-3">
        <div>
          <dt className="text-sm font-medium">{t("Site address")}</dt>
          <dd className="font-mono font-semibold wrap-anywhere">
            <bdi dir="ltr">{dest.origin}</bdi>
          </dd>
        </div>
        <div>
          <dt className="text-sm font-medium">{t("Full link")}</dt>
          <dd className="text-sm wrap-anywhere">
            <bdi dir="ltr">{dest.href}</bdi>
          </dd>
        </div>
      </dl>
      <p className="mt-3 text-sm text-fg2">
        {dest.review === "http"
          ? t("This link uses an unencrypted connection. You’ll be asked each time.")
          : dest.review === "port"
            ? t("This link uses a nonstandard port. You’ll be asked each time.")
            : dest.review === "idn"
              ? t(
                  "This link uses an internationalized site name. Check the address shown. You’ll be asked each time.",
                )
              : privateChoice
                ? t(
                    "A Chausar private tab starts without saved sign-ins. Review each link before opening it there.",
                  )
                : scope
                  ? t(
                      "Trusting this site skips this prompt for links to this exact site address in this workspace on this device.",
                    )
                  : t("Remembering sites is unavailable for this login.")}
      </p>
      {privateChoice && !privateChoice.available && (
        <p className="mt-2 text-sm text-fg2" role="status">
          {privateChoice.available === undefined
            ? t("Checking whether Chausar private tabs are available.")
            : t("Chausar private tabs are unavailable here. You can open this link in the default browser.")}
        </p>
      )}
      {privateChoice?.error}
      {trust && (
        <Link to="/settings/privacy" className={cx(linkLook, "mt-2 inline-block text-sm")}>
          {t("Manage trusted chat sites")}
        </Link>
      )}
      {failed && (
        <p role="alert" className="mt-2 text-sm text-fail">
          {t("Could not save trust for this site.")}
        </p>
      )}
    </Dialog>
  );
}
