import { useState } from "react";
import { t } from "@/i18n";
import { Page, Segmented, Status } from "@/kit";
import { ProjectChat } from "./chat";
import type { identifyProject } from "./projects";
import { checkRuntimeSupport } from "./runner";

export function ImportedProject({ meta }: { meta: Awaited<ReturnType<typeof identifyProject>>["meta"] }) {
  const [tab, setTab] = useState<"preview" | "tests" | "chat">("preview");
  const support = checkRuntimeSupport(meta);
  if (support.supported) return null;
  return (
    <Page
      title={meta.name}
      up={{ to: "/app-studio", label: t("App Studio") }}
      tools={
        <Segmented
          label={t("Project view")}
          value={tab}
          onChange={setTab}
          options={[
            { value: "preview", label: t("Preview") },
            { value: "tests", label: t("Tests") },
            ...(meta.conversationId ? [{ value: "chat" as const, label: t("Chat") }] : []),
          ]}
        />
      }
    >
      {tab === "chat" ? (
        <ProjectChat
          conversationId={meta.conversationId}
          slug={meta.slug}
          projectName={meta.name}
          generating={false}
          hasUnsavedChanges={false}
        />
      ) : (
        <div role="status" className="wrap-anywhere space-y-2">
          <Status tone="needs">
            {tab === "tests" ? t("Testing not supported here") : t("Preview unavailable")}
          </Status>
          <p>{support.reason}</p>
          <p className="text-sm text-fg2">{support.recovery}</p>
        </div>
      )}
    </Page>
  );
}
