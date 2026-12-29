import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "@/kit";
import { openPanel } from "@/shell/panel";
import { packageRef } from "./index";
import { Plain } from "./skill-resources";
import type { Detail } from "./words";

type Copy = { files?: Record<string, string>; source?: string };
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
      {groups.map(({ kind, id, title, version, files, copy }, i) => {
        const source = copy?.source;
        const paths = files.filter(
          (f) => typeof copy?.files?.[f.path] === "string" && f.path !== "package.sig",
        );
        if (!paths.length) return null;
        const priority = (path: string) =>
          ["server.yaml", "SKILL.md", "instructions.md", "agent.yaml"].includes(path) ? 0 : 1;
        return (
          <div key={kind + "/" + id} className="space-y-1">
            <details>
              <summary className="cursor-pointer font-medium wrap-anywhere">
                {t("Review files")} · <bdi>{title}</bdi> · {version}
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
            {links && i > 0 && source && (
              <Button
                size="sm"
                onClick={() => openPanel("package", packageRef({ kind, id, source: { id: source } }))}
              >
                {t("Review {name}", { name: title })}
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
