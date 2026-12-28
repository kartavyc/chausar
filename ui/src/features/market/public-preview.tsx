import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import type { MarketPreviewCreated, MarketPreviewLink, MarketPreviewTarget } from "@/contracts";
import {
  asError,
  opQuery,
  useAction,
  useCall,
  useCurrentServer,
  useEngine,
  useHas,
  useHasAll,
  useOp,
  useWorkspace,
  type EngineError,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Load, Section, Waiting, full, toast, useNow } from "@/kit";
import { useOwner } from "@/shell/role";
import { kindName, type Detail } from "./words";

export function previewTarget(d: Detail): MarketPreviewTarget | undefined {
  if (
    !d.content ||
    d.blocked.length ||
    d.needs.some((n) => n.kind === "package") ||
    d.install_via !== "market"
  )
    return;
  const builtin =
    d.source.kind === "chausar" &&
    d.source.id === "chausar" &&
    d.identity.kind === "built_in" &&
    d.publisher.id === "chausar";
  const shared = d.source.kind === "shared" && /^shared-[0-9a-f]{32}$/.test(d.source.id);
  if (d.kind === "mcp" ? !builtin : !["agent", "skill"].includes(d.kind) || !(builtin || shared)) return;
  return { kind: d.kind, id: d.id, source: d.source.id, content: d.content };
}

export function matchesPreview(target: MarketPreviewTarget, d: Detail) {
  const current = previewTarget(d);
  return (
    current &&
    current.kind === target.kind &&
    current.id === target.id &&
    current.source === target.source &&
    current.content === target.content
  );
}

// Only a non-secret review handle reaches the app. Never follow a replacement or an
// installed copy, even when the marketplace has a cached result from an earlier visit.
export function ReviewFromPreview({ id, children }: { id: string; children: (d: Detail) => ReactNode }) {
  const ws = useWorkspace().id;
  const enabled = useHas("market.preview_target") && /^[0-9a-f]{32}$/.test(id);
  const read = useQuery({
    ...opQuery(useEngine(), ws, "market.preview_target", { id }),
    enabled,
    refetchOnMount: "always",
    gcTime: 0,
    retry: false,
  });
  const unavailable = <p role="status">{t("This preview is unavailable. Ask for a new link.")}</p>;
  if (!enabled || read.error) return unavailable;
  if (!read.isFetchedAfterMount || !read.data) return <Waiting />;
  return (
    <ExactPackage target={read.data} unavailable={unavailable}>
      {children}
    </ExactPackage>
  );
}

function ExactPackage({
  target,
  unavailable,
  children,
}: {
  target: MarketPreviewTarget;
  unavailable: ReactNode;
  children: (d: Detail) => ReactNode;
}) {
  const { kind, id, source } = target;
  const page = useOp(
    "market.get",
    { kind, id, source },
    { topics: ["agents", "skills", "connections", "mcp_servers", "providers"] },
  );
  if (page.error) return unavailable;
  return <Load query={page}>{(d) => (matchesPreview(target, d) ? children(d) : unavailable)}</Load>;
}

export function PreviewButton({ d }: { d: Detail }) {
  const target = previewTarget(d);
  const owner = useOwner();
  const supported = useHasAll([
    "market.preview_link_create",
    "market.preview_link_revoke",
    "market.preview_target",
  ]);
  const own = useOp(
    "market.submissions",
    {},
    { enabled: !!target && !!owner && supported, topics: ["workspaces"] },
  );
  const ws = useWorkspace().id;
  const [open, setOpen] = useState(false);
  if (!owner || !supported || !target || own.error || !own.data?.can_review) return null;
  if (
    d.source.kind === "shared" &&
    !own.data.items.some(
      (x) =>
        x.source === d.source.id &&
        x.package_id === d.id &&
        x.kind === d.kind &&
        x.version === d.version &&
        x.state === "published",
    )
  )
    return null;
  return (
    <div>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Share a public preview")}
      </Button>
      {open && <MakePreview key={ws + target.content} d={d} target={target} close={() => setOpen(false)} />}
    </div>
  );
}

function MakePreview({ d, target, close }: { d: Detail; target: MarketPreviewTarget; close: () => void }) {
  const call = useCall();
  const server = useCurrentServer();
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [made, setMade] = useState<MarketPreviewCreated>();
  // Keep the bearer URL out of both query and mutation caches.
  const make = async () => {
    setBusy(true);
    setError(undefined);
    try {
      setMade(await call("market.preview_link_create", target));
    } catch (e) {
      setError(asError(e));
    } finally {
      setBusy(false);
    }
  };
  const url = made && server.url + made.path;
  return (
    <Dialog
      open
      onOpenChange={(v) => !v && !busy && close()}
      title={t("Share a public preview")}
      actions={
        made ? (
          <Button kind="primary" onClick={close}>
            {t("Done")}
          </Button>
        ) : (
          <Button kind="primary" busy={busy} onClick={make}>
            {t("Create one-hour link")}
          </Button>
        )
      }
    >
      <div className="space-y-3 text-sm">
        <div className="rounded-lg bg-wash p-3 wrap-anywhere">
          <strong dir="auto">{d.title}</strong> · {kindName(d.kind)} · {d.version}
          <p dir="auto">{d.summary}</p>
        </div>
        {made && url ? (
          <>
            <Field label={t("Preview link")}>
              <Input readOnly value={url} onFocus={(e) => e.currentTarget.select()} />
            </Field>
            <Button
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(url);
                  toast(t("Link copied"));
                } catch {
                  toast(t("Select the text and copy it manually."));
                }
              }}
            >
              {t("Copy link")}
            </Button>
            <p>{t("Access ends {date}", { date: full(made.link.expires_at) })}</p>
            <p>{t("Copy this link now. Revoke it in Marketplace under Shared.")}</p>
          </>
        ) : (
          <>
            <p>
              {t(
                "Anyone with the link can read the details above. Review them for private information. Installation requires a separate decision in Chausar.",
              )}
            </p>
            <p>
              {t(
                "This replaces your previous link for this package. Access ends in one hour or when the service restarts.",
              )}
            </p>
          </>
        )}
        {local && <p>{t("This link works only on this computer.")}</p>}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}

export function PreviewLinks({ links, refresh }: { links: MarketPreviewLink[]; refresh: () => void }) {
  const revoke = useAction("market.preview_link_revoke", { onSuccess: refresh });
  const now = useNow(true);
  const active = links.filter((link) => link.expires_at > now);
  if (!active.length) return null;
  return (
    <Section title={t("Public preview links")}>
      {active.map((link) => (
        <div key={link.id} className="flex flex-wrap items-center gap-3 border-t border-line py-3">
          <div className="min-w-44 flex-1 wrap-anywhere">
            <strong>{link.title}</strong> · {kindName(link.kind)} · {link.version}
            <p className="text-sm text-fg2">{t("Access ends {date}", { date: full(link.expires_at) })}</p>
          </div>
          <Button
            size="sm"
            busy={revoke.isPending && revoke.variables?.id === link.id}
            onClick={() => revoke.mutate({ id: link.id }, { onError: refresh })}
          >
            {t("Revoke link")}
          </Button>
        </div>
      ))}
    </Section>
  );
}
