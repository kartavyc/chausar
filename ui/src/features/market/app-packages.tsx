import { useState } from "react";
import { useAction, useOp, type Output } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Progress, Time, confirm, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { packageRef } from "./index";
import { ours } from "./catalog-hi";
import { useRefreshCatalog } from "./updates";

type Source = Output<"market.sources">[number];
export function LastRead({ source }: { source: Source }) {
  return (
    <span className="block text-sm text-fg2 wrap-anywhere">
      {source.problem && (
        <span role="status" className="block text-fail">
          {said(source.problem)}{" "}
          {source.read_at != null && t("Showing the last saved list. You can still review these packages.")}
        </span>
      )}
      {source.read_at != null && (
        <>
          {t("Last checked successfully")} <Time at={source.read_at} />
        </>
      )}
    </span>
  );
}

// Server addresses from a source never become directory presets, sign-in links or tool calls.
export function AppPackages({ query }: { query: string }) {
  const can = useCan();
  const sources = useOp("market.sources", {}, { enabled: can("market.sources") });
  const found = useOp("market.search", { kind: "mcp" }, { topics: ["mcp_servers", "skills"] });
  const refresh = useAction("market.source_refresh", { onSuccess: () => toast(t("Read again")) });
  const [expanded, expand] = useState(false);
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const items =
    found.data?.items.filter((x) => {
      if (!x.companion_skills?.length && x.source.kind !== "address" && x.source.kind !== "folder")
        return false;
      const text = [x.title, x.summary, x.source.title, x.publisher.name, x.id, ...(x.companion_skills ?? [])]
        .join(" ")
        .toLowerCase();
      return words.every((word) => text.includes(word));
    }) ?? [];
  return (
    <section className="my-4 space-y-2 text-sm" aria-label={t("App packages")}>
      <div className="flex flex-wrap items-center gap-3">
        <h3 className="font-medium">{t("App packages")}</h3>
        {can("market.sources") && (
          <Link className="text-accent-text hover:underline" to="/market?view=sources">
            {t("Manage sources")}
          </Link>
        )}
      </div>
      {sources.error && <ErrorNote error={sources.error} onRetry={() => void sources.refetch()} />}
      {sources.data
        ?.filter((s) => s.kind === "address")
        .map((s) => (
          <div className="flex flex-wrap items-center justify-between gap-2" key={s.id}>
            <div className="min-w-0 wrap-anywhere">
              <bdi>{s.title}</bdi>
              <LastRead source={s} />
            </div>
            {can("market.source_refresh") && (
              <Button
                size="sm"
                disabled={refresh.isPending}
                busy={refresh.isPending && refresh.variables?.id === s.id}
                onClick={() => refresh.mutate({ id: s.id })}
              >
                {s.problem ? t("Try again") : t("Read again")}
              </Button>
            )}
          </div>
        ))}
      {found.error ? (
        <ErrorNote error={found.error} onRetry={() => void found.refetch()} />
      ) : (
        items.slice(0, expanded ? undefined : 4).map((x) => (
          <button
            type="button"
            className="block w-full rounded-lg border-t border-line px-2 py-2 text-left wrap-anywhere hover:bg-hover"
            key={packageRef(x)}
            onClick={() => openPanel("package", packageRef(x))}
          >
            <bdi className="font-medium">{ours(x.identity.kind === "built_in", x.title)}</bdi> ·{" "}
            <bdi>{said(x.source.title)}</bdi> · {x.version}
            {!!x.companion_skills?.length && (
              <span className="block text-fg2">{t("Review the app and included skills")}</span>
            )}
          </button>
        ))
      )}
      {items.length > 4 && !expanded && (
        <Button size="sm" onClick={() => expand(true)}>
          {t("See all {n} matching apps", { n: items.length })}
        </Button>
      )}
    </section>
  );
}

export function AppInstalls() {
  const can = useCan();
  const pending = useOp(
    "market.app_installs",
    {},
    { enabled: can("market.app_installs"), topics: ["skills", "mcp_servers"] },
  );
  const refresh = useRefreshCatalog();
  const undo = useAction("market.undo_app_install", {
    quiet: true,
    onSuccess: () => {
      refresh();
      toast(t("Installation undone. Review the app again to retry."));
    },
  });
  if (pending.error) return <ErrorNote error={pending.error} onRetry={() => void pending.refetch()} />;
  return (
    <>
      {pending.data?.map((p) => (
        <section key={p.installation} className="mb-4 space-y-2 text-sm wrap-anywhere">
          <p role="status" className="font-medium">
            {p.busy
              ? t("Installing {title}", { title: p.title })
              : t("Unfinished installation · {title}", { title: p.title })}
          </p>
          <Progress label={p.title} of={p.total} value={p.saved.length} />
          <p>
            {t("Saved {n} of {total}", { n: p.saved.length, total: p.total })} {p.saved.join(", ")}
          </p>
          {p.busy ? (
            <Button size="sm" onClick={() => void pending.refetch()}>
              {t("Check again")}
            </Button>
          ) : (
            can("market.undo_app_install") && (
              <Button
                size="sm"
                busy={undo.isPending}
                onClick={async () => {
                  const yes = await confirm({
                    title: t("Undo the unfinished installation of {title}?", { title: p.title }),
                    about: t(
                      "Remove only this attempt’s new server and pending skills. Existing accounts and skills stay.",
                    ),
                    action: t("Undo installation"),
                  });
                  if (yes)
                    undo.mutate(
                      { installation: p.installation, revision: p.revision },
                      { onSettled: () => void pending.refetch() },
                    );
                }}
              >
                {t("Undo installation")}
              </Button>
            )
          )}
          {undo.error && undo.variables?.installation === p.installation && <ErrorNote error={undo.error} />}
        </section>
      ))}
    </>
  );
}
