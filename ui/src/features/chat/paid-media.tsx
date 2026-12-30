/**
 * A paid order that outlived the work that placed it: what it is, where it stands and what it costs.
 * A stop notice stays in the chat, so it follows the order instead of saying "pending" for ever.
 */
import type { Generation, PaidMedia, PaidMediaStage } from "@/contracts";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, StateLabel, type StateWords, money } from "@/kit";
import { useMay } from "@/shell/role";
import { SavedOutputs, useOpenOrders } from "./generated-media";

const kinds: Record<string, string> = {
  image: "Picture",
  video: "Video",
  voice: "Voiceover",
  "3d": "3D model",
};
const stages: Record<PaidMediaStage, StateWords[string]> = {
  pending: ["working", "Still pending"],
  unchecked: ["needs", "Checks paused"],
  delivered: ["done", "Delivered"],
  failed: ["trouble", "Did not work"],
  uncertain: ["trouble", "Not sure it was made"],
  withdrawn: ["quiet", "Cancelled"],
};
const stageOf: Record<Generation["state"], PaidMediaStage> = {
  queued: "pending",
  dispatching: "pending",
  stopping: "pending",
  submitted: "pending",
  paused: "unchecked",
  done: "delivered",
  failed: "failed",
  uncertain: "uncertain",
  cancelled: "withdrawn",
};

// Older chat entries do not say who supplied the amount.
type Order = PaidMedia & { source?: "owner" | "provider" };

/** The order as it is now, when it can be read. A bill can also be recorded long after the end. */
export function current(m: PaidMedia, g?: Generation): Order {
  if (!g || g.id !== m.generation_id) return m;
  return {
    ...m,
    stage: stageOf[g.state] ?? m.stage,
    charge: g.charge?.amount ?? m.charge,
    source: g.charge?.source,
  };
}

export function cost(m: Order): string {
  const exact = (v: NonNullable<PaidMedia["charge"]>) => money(v, { exact: true }) + " " + v.currency;
  if (m.charge)
    return m.source === "provider"
      ? t("Charged {amount}", { amount: exact(m.charge) })
      : t("Recorded {amount}", { amount: exact(m.charge) });
  if (m.stage === "withdrawn") return t("No charge recorded.");
  if (m.estimate) return t("Estimated {amount}. Actual charge not known.", { amount: exact(m.estimate) });
  return t("Cost not known");
}

/** The engine's two sentences for what a provider reported are not in its sentence list, so `said`
 * cannot put them into Hindi. */
function reason(why: string): string {
  switch (why) {
    case "The provider stopped this generation. Check the original account for details.":
      return t("The provider stopped this generation. Check the original account for details.");
    case "The provider finished but sent nothing back.":
      return t("The provider finished but sent nothing back.");
    default:
      return said(why);
  }
}

/** One line for a downloaded chat. */
export const paidWords = (m: PaidMedia) =>
  [
    t(kinds[m.kind] ?? "Order"),
    m.name,
    m.provider,
    t(stages[m.stage]?.[1] ?? m.stage),
    cost(m),
    m.why && reason(m.why),
  ]
    .filter(Boolean)
    .join(" · ");

export function PaidMediaRow({ media, open }: { media: PaidMedia; open?: () => void }) {
  return (
    <section
      aria-label={t("Paid order: {name}", { name: media.name })}
      className="my-2 flex max-w-xl flex-wrap items-center gap-x-3 gap-y-1.5 rounded-lg border border-line bg-surface p-3"
    >
      <div className="min-w-40 flex-1">
        <p className="text-xs text-mute">
          {t(kinds[media.kind] ?? "Order")} · {said(media.provider)}
        </p>
        <p dir="auto" className="font-medium wrap-anywhere">
          {media.name}
        </p>
        <p className="nums text-sm text-fg2">{cost(media)}</p>
      </div>
      <StateLabel state={media.stage} words={stages} />
      {open && (
        <Button size="sm" kind="ghost" onClick={open}>
          {t("Open in Content")}
        </Button>
      )}
      {media.why && <p className="w-full text-sm text-fg2 wrap-anywhere">{reason(media.why)}</p>}
    </section>
  );
}

export function PaidOrder({ media, shown }: { media: PaidMedia; shown: Set<string> }) {
  const read = useMay("content.generation_get");
  const assets = useMay("content.asset_get");
  const supported = useHasAll(["content.generation_get", "content.asset_get"]);
  const now = useOp(
    "content.generation_get",
    { id: media.generation_id },
    { enabled: read, topics: ["content", "content_generations"] },
  );
  const open = useOpenOrders();
  const g =
    read && !now.error && now.data?.id === media.generation_id && now.data.kind === media.kind
      ? now.data
      : undefined;
  return (
    <>
      <PaidMediaRow media={current(media, g)} open={open} />
      {supported && assets && g?.state === "done" && (g.kind === "image" || g.kind === "video") && (
        <SavedOutputs key={g.id} generation={g} shown={shown} compact />
      )}
    </>
  );
}
