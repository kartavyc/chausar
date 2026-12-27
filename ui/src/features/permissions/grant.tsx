/** A permission spelled out, for a request, a list or anything that would bring one with it. */
import type { PolicyInput } from "@/contracts";
import { useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { StateIcon, cx } from "@/kit";
import { useAgents } from "@/features/agents/use-agents";
import { type Names, grantOf } from "./lines";

/** The parts that cover everyone or everything, in a few words. Nothing for a permission with a narrow reach. */
export function useWide(p: PolicyInput): string {
  const names = useNames();
  return grantOf(p, names)
    .filter((x) => x.wide && x.reach)
    .map((x) => x.words)
    .join(" · ");
}
/** Whether a request to save this permission gives everyone, anything or no limit somewhere. */
export function useWideAsk(tool: string, input: unknown): boolean {
  const names = useNames();
  const p = tool === "permissions.save" ? (input as { policy?: PolicyInput } | null)?.policy : undefined;
  return Boolean(p?.rule) && grantOf(p as PolicyInput, names).some((x) => x.wide);
}
export function useNames(): Names {
  const { byId } = useAgents();
  const flows = useOp("workflows.list", {});
  const { data: tools } = useOperations();
  return {
    agent: (id) => byId.get(id)?.name,
    workflow: (id) => flows.data?.workflows.find((w) => w.id === id)?.title,
    tool: (name) => tools?.get(name as never),
  };
}

const what = {
  allow: "Allowed without asking you",
  ask: "Asks you every time",
  deny: "Never allowed",
};

export function Grant({ policy: p, className }: { policy: PolicyInput; className?: string }) {
  const names = useNames();
  return (
    <div className={cx("rounded-md bg-inner px-3 py-2.5", className)}>
      <p className="font-medium">{t(what[p.rule] ?? p.rule)}</p>
      <dl className="mt-1.5 grid grid-cols-[minmax(5.5rem,auto)_1fr] gap-x-4 gap-y-1">
        {grantOf(p, names).map((x) =>
          x.span ? (
            <div key={x.label} className="col-span-2 flex flex-wrap gap-x-1.5">
              <dt className="text-mute">{x.label}:</dt>
              <dd>{x.words}</dd>
            </div>
          ) : (
            <div key={x.label} className="contents">
              <dt className="text-mute">{x.label}</dt>
              <dd className={cx("flex min-w-0 gap-1.5 wrap-anywhere", x.wide && "font-medium")}>
                {x.wide && <StateIcon tone="needs" className="mt-1" />}
                <span className="min-w-0">{x.words}</span>
              </dd>
            </div>
          ),
        )}
      </dl>
      {p.enabled === false && <p className="mt-1.5 text-mute">{t("Saved, but switched off")}</p>}
    </div>
  );
}

/**
 * A request to save or take away a permission, as the approval card shows it. Its title was written
 * by whoever asks, so it is quoted as theirs, below what the permission really does.
 */
export function GrantAsked({
  tool,
  input,
  by,
}: {
  tool: string;
  input: Record<string, unknown>;
  by: string;
}) {
  const id = typeof input.id === "string" ? input.id : undefined;
  const { data: all } = useOp("permissions.list", {});
  const before = all?.find((p) => p.id === id);
  const after = tool === "permissions.save" ? (input.policy as PolicyInput | undefined) : undefined;
  return (
    <div className="flex flex-col gap-2">
      {after?.rule && <Grant policy={after} />}
      {after?.title && (
        <p className="text-fg2 wrap-anywhere">
          {t("{name} calls it “{title}”", { name: by, title: after.title })}
        </p>
      )}
      {id && (
        <p className="text-fg2">
          {after ? t("It replaces this one:") : t("It would be taken away:")} {before?.title ?? id}
        </p>
      )}
      {before && <Grant policy={before} />}
    </div>
  );
}
