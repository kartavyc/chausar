import { type ReactNode, useRef, useState } from "react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, cx } from "@/kit";
import { screenFor } from "@/shell/features";
import { go, Link } from "@/shell/router";
import { chatLinkDestination } from "./link-destination";
import { isTrustedChatSite, setChatSiteTrust, useChatLinkScope } from "./trusted-sites";

const linkLook = "text-link underline decoration-link/35 underline-offset-2 hover:decoration-current";

export function renderChatWebLink(href: string, children: ReactNode) {
  const path = href.split("?", 1)[0] ?? "";
  // Keep links to app screens inside the router. Other relative addresses
  // could refer to engine endpoints and never become browser navigation.
  if (/^\/(?!\/)[\w/-]*(?:\?[^#\\\p{Cc}\p{Cf}]*)?$/u.test(href) && screenFor(path))
    return (
      <button type="button" className={linkLook} onClick={() => go(href)}>
        {children}
      </button>
    );
  return <ChatWebLink href={href}>{children}</ChatWebLink>;
}

export function ChatWebLink({ href, children }: { href: string; children: ReactNode }) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const dest = chatLinkDestination(href, [new URL(server.url).hostname, window.location.hostname]);
  if (!dest)
    return (
      <span>
        {children} <span className="text-sm text-fg2">({t("Link blocked")})</span>
      </span>
    );
  return (
    <WebLink key={JSON.stringify([server.url, workspace.id, dest.href])} dest={dest}>
      {children}
    </WebLink>
  );
}

function WebLink({
  dest,
  children,
}: {
  dest: NonNullable<ReturnType<typeof chatLinkDestination>>;
  children: ReactNode;
}) {
  const scope = useChatLinkScope();
  const [review, setReview] = useState(false);
  const [failed, setFailed] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);

  const open = () => {
    window.open(dest.href, "_blank", "noopener,noreferrer");
    setReview(false);
  };

  return (
    <>
      <button
        ref={trigger}
        type="button"
        className={cx(linkLook, "max-w-full text-left wrap-anywhere")}
        onClick={() => {
          if (!dest.review && isTrustedChatSite(scope, dest.origin)) open();
          else {
            setFailed(false);
            setReview(true);
          }
        }}
      >
        {children}{" "}
        <bdi dir="ltr" className="text-sm text-fg2">
          ({dest.origin})
        </bdi>
      </button>
      {review && (
        <Dialog
          open
          onOpenChange={setReview}
          title={t("Open link from chat?")}
          about={t("Check the destination before you open it in your browser.")}
          returnTo={trigger}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            cancel.current?.focus();
          }}
          actions={
            <>
              <Button ref={cancel} onClick={() => setReview(false)}>
                {t("Cancel")}
              </Button>
              {!dest.review && scope && (
                <Button
                  onClick={() => {
                    if (setChatSiteTrust(scope, dest.origin, true)) open();
                    else setFailed(true);
                  }}
                >
                  {t("Trust and open")}
                </Button>
              )}
              <Button kind="primary" onClick={open}>
                {t("Open once")}
              </Button>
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
                  : scope
                    ? t(
                        "Trusting this site skips this prompt for links to this exact site address in this workspace on this device.",
                      )
                    : t("Remembering sites is unavailable for this login.")}
          </p>
          {!dest.review && scope && (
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
      )}
    </>
  );
}
