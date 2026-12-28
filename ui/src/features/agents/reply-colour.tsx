import { useState } from "react";
import { type Agent, useAction, useOperations } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit";
import { Face } from "./use-agents";
import { BubbleColourButton, BubbleColourEditor } from "./bubble-colour";

export function ReplyColour({ agent }: { agent: Agent }) {
  const schema = useOperations().data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const [editing, edit] = useState<string | null>(null);
  if (!schema?.properties?.expected_chat_color) return null;
  const chosen = agent.chat_color;
  return (
    <div>
      <BubbleColourButton chosen={chosen} label={t("Reply colour")} open={() => edit(chosen ?? "")} />
      {editing !== null && <Edit agent={agent} before={editing} close={() => edit(null)} />}
    </div>
  );
}

function Edit({ agent, before, close }: { agent: Agent; before: string; close: () => void }) {
  const update = useAction("agents.update", {
    quiet: true,
    onSuccess: () => {
      close();
      toast(t("Saved"));
    },
  });
  return (
    <BubbleColourEditor
      before={before}
      title={t("Reply colour")}
      about={t(
        "Everyone in this workspace will see this tint on the agent’s replies. Its picture stays the same.",
      )}
      avatar={<Face agent={agent} />}
      name={agent.name}
      example={t("I can turn these notes into a draft for you.")}
      stale={t("The reply colour changed. Open it again before saving.")}
      changed={(agent.chat_color ?? "") !== before}
      error={update.error}
      pending={update.isPending}
      save={(colour) => update.mutate({ id: agent.id, chat_color: colour, expected_chat_color: before })}
      close={close}
    />
  );
}
