import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "@/kit";
import { openPanel } from "@/shell/panel";
import { ours } from "./catalog-hi";
import { packageRef } from "./index";
import { Plain } from "./skill-resources";
import type { Detail } from "./words";

type Copy = { files?: Record<string, string>; source?: string; content?: string };
type Snapshot = Copy & { parts?: Record<string, Copy> };

// Render only inert source text, even for Markdown, images, HTML and program arguments.
// Only the engine can supply these files and the source IDs for the reviewed plan.
export function PackageReview({ d, links = false }: { d: Detail; links?: boolean }) {
  const snapshot = d.about as Snapshot | undefined;
  if (!snapshot?.files && !snapshot?.parts) return null;
  const groups = [
    { ...d, copy: snapshot },
    ...(d.parts ?? []).map((p) => ({
      ...p,
      copy: snapshot.parts?.[p.kind + "/" + p.id],
    })),
  ];
  return (
    <div className="space-y-2 text-sm">
      {groups.map(({ kind, id, title, version, files, identity, copy }, i) => {
        const source = copy?.source;
        const companion =
          i > 0 && kind === "skill" && d.kind === "mcp"
            ? d.app_review?.skills.find((s) => s.id === id)
            : undefined;
        const local = identity?.kind === "built_in";
        const label = ours(local, title);
        const paths = files.filter(
          (f) => typeof copy?.files?.[f.path] === "string" && f.path !== "package.sig",
        );
        if (!paths.length) return null;
        const priority = (path: string) =>
          ["server.yaml", "SKILL.md", "instructions.md", "agent.yaml"].includes(path) ? 0 : 1;
        return (
          <div key={kind + "/" + id} className="space-y-1">
            {companion && (
              <div className="wrap-anywhere">
                <bdi className="font-medium">{ours(local, companion.title)}</bdi> · {companion.version}
                <bdi className="block text-fg2">{ours(local, companion.summary)}</bdi>
                {companion.description && companion.description !== companion.summary && (
                  <bdi className="block">{ours(local, companion.description)}</bdi>
                )}
                {companion.status === "saved" && (
                  <p>{d.installed ? t("Saved in this workspace") : t("Your saved copy stays unchanged.")}</p>
                )}
                {companion.status === "new" && !d.installed && <p>{t("New draft for you to review.")}</p>}
                {companion.status === "update" && <p>{t("Skill update available")}</p>}
                {companion.status === "conflict" && <p className="text-fail">{t("Skill conflict")}</p>}
              </div>
            )}
            <details>
              <summary className="cursor-pointer font-medium wrap-anywhere">
                {t("Review files")} · <bdi>{label}</bdi> · {version}
              </summary>
              {paths
                .sort((a, b) => priority(a.path) - priority(b.path))
                .map(({ path }) => (
                  <details key={path} open={priority(path) === 0} className="my-2">
                    <summary className="cursor-pointer font-mono wrap-anywhere">{path}</summary>
                    <Plain text={copy!.files![path]!} />
                  </details>
                ))}
            </details>
            {links &&
              i > 0 &&
              source &&
              (d.kind !== "mcp" ||
                (companion &&
                  (companion.status === "saved" || companion.status === "update") &&
                  source === d.source.id &&
                  /^[a-f0-9]{64}$/.test(copy.content ?? ""))) && (
                <Button
                  size="sm"
                  className="h-auto! min-h-7 max-w-full py-1 whitespace-normal! wrap-anywhere touch:min-h-9"
                  onClick={() => {
                    const ref = packageRef({ kind, id, source: { id: source } });
                    openPanel(
                      "package",
                      companion && copy.content ? "review/" + copy.content + "/" + ref : ref,
                    );
                  }}
                >
                  {t("Review {name}", { name: label })}
                </Button>
              )}
          </div>
        );
      })}
    </div>
  );
}

export function PowerDetails({ power }: { power: Detail["powers"][number] }) {
  return (
    <>
      {!!power.tools?.length && (
        <details className="mt-1 text-sm text-fg2">
          <summary className="cursor-pointer">{t("Included tools · {n}", { n: power.tools.length })}</summary>
          <p className="mt-1 font-mono wrap-anywhere" dir="ltr">
            {power.tools.join(", ")}
          </p>
        </details>
      )}
      {power.caution && <p className="text-sm text-fg2">{said(power.caution)}</p>}
    </>
  );
}
