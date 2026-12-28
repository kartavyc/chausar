import { Sparkles } from "lucide-react";
import { lazy, Suspense, useState } from "react";
import type { Agent } from "@/contracts";
import { useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Waiting } from "@/kit";
import { useAgentAccess, useOwner } from "@/shell/role";

const Form = lazy(() => import("@/features/content/generate").then(({ Form }) => ({ default: Form })));
export const portraitGenerationOperations = [
  "content.providers",
  "content.generate_quote",
  "content.generate",
] as const;

export function PortraitGeneration({ agent, onMade }: { agent: Agent; onMade?: (id: string) => void }) {
  const workspace = useWorkspace();
  const owner = useOwner();
  const supported = useHasAll(portraitGenerationOperations);
  const access = useAgentAccess();
  if (
    !owner ||
    !supported ||
    workspace.state !== "active" ||
    agent.workspace_id !== workspace.id ||
    agent.state === "archived" ||
    !access([agent.id], "manage")
  )
    return null;
  return <GeneratePicture key={workspace.id + "/" + agent.id} onMade={onMade} />;
}

function GeneratePicture({ onMade }: { onMade?: (id: string) => void }) {
  const [open, show] = useState(false);
  return (
    <>
      <Button icon={Sparkles} size="sm" aria-haspopup="dialog" onClick={() => show(true)}>
        {t("Generate a portrait")}
      </Button>
      {open && (
        <Suspense fallback={<Waiting rows={1} />}>
          <Form
            initialKind="image"
            fixedKind={onMade ? "image" : undefined}
            initialAspect="1:1"
            initialPrompt={t("A square illustrated portrait for an agent, with a simple background.")}
            onMade={onMade && ((generation) => onMade(generation.id))}
            onClose={() => show(false)}
          />
        </Suspense>
      )}
    </>
  );
}
