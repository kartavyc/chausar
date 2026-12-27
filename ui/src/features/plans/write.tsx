/** A plan is written in the conversation it came from. These are the ways into it. */
import type { Plan, PlanOption, Run } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Spinner } from "@/kit";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { bodyOf, sections } from "./words";

/** The chosen way becomes a plan, and they ask for the rest of it in their conversation. */
export function useMakePlan(way: PlanOption) {
  const start = useAction("plans.save");
  const say = useAction("messages.send");
  return {
    busy: start.isPending,
    make: () =>
      start.mutate(
        { option_id: way.id, why: t("I chose it") },
        {
          onSuccess: ({ plan }) => {
            const text = t("Let us write the plan for “{title}” together.", { title: way.body.title });
            if (plan.conversation_id) say.mutate({ conversation_id: plan.conversation_id, text });
            go(
              plan.conversation_id
                ? `/chat/${plan.conversation_id}?panel=plan:${plan.id}`
                : `/plans/${plan.id}`,
            );
          },
        },
      ),
  };
}

const working: Run["state"][] = ["queued", "working", "checking"];

/** What is still empty, and who fills it: at work on it now, or one tap away. */
export function Missing({ plan: p }: { plan: Plan }) {
  const conversation = p.conversation_id ?? "";
  const runs = useOp(
    "runs.list",
    { conversation_id: conversation, limit: 5 },
    { topics: ["messages"], enabled: conversation !== "" },
  );
  const say = useAction("messages.send");
  const may = useMay("messages.send");
  const now = runs.data?.some((r) => working.includes(r.state));
  const ask = () => {
    const text = t("Let us write what is still empty in the plan “{title}”.", { title: bodyOf(p).title });
    say.mutate(
      { conversation_id: conversation, text },
      { onSuccess: () => go(`/chat/${conversation}?panel=plan:${p.id}`) },
    );
  };
  return (
    <div className="mb-8 rounded-md bg-inner px-3 py-2.5">
      <p>
        {tn(p.missing.length, "One part is still empty: {parts}", "{n} parts are still empty: {parts}", {
          parts: p.missing.map((s) => t(sections[s])).join(", "),
        })}
      </p>
      {now ? (
        <p className="mt-2 flex items-center gap-2 text-fg2" role="status">
          <Spinner /> {t("Chausar is working in the conversation.")}
        </p>
      ) : (
        conversation !== "" &&
        may && (
          <Button size="sm" className="mt-2.5" busy={say.isPending} onClick={ask}>
            {t("Write them with Chausar")}
          </Button>
        )
      )}
    </div>
  );
}
