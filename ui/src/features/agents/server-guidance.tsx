import { useState } from "react";
import type { ServerGuidance as Saved } from "@/contracts";
import { useAction, useCurrentServer, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Section, toast, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { GuidanceEditor, Preview } from "./guidance";

const read = "agents.server_guidance";
const write = "agents.set_server_guidance";

/** What the owner tells every agent in every workspace of this server. */
export function ServerGuidance() {
  const owner = useOwner();
  const supported = useHasAll([read, write]);
  const server = useCurrentServer();
  if (!owner || !supported) return null;
  return <Guidance key={server.id} />;
}

function Guidance() {
  const query = useOp(read, {}, { topics: ["settings"] });
  const [editing, edit] = useState<Saved>();
  const saved = query.data;
  const texts = saved && [
    { title: t("Server reply style"), text: saved.shared.personality },
    { title: t("Server instructions"), text: saved.shared.instructions },
  ];
  return (
    <Section title={t("Instructions for every agent on this server")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !texts ? (
        <Waiting rows={2} />
      ) : (
        <div className="space-y-3 text-sm">
          <Reach />
          {texts
            .filter((x) => x.text.trim())
            .map((x) => (
              <div key={x.title} className="space-y-1 border-l-2 border-line pl-3">
                <p className="font-medium">{x.title}</p>
                <Preview text={x.text} />
              </div>
            ))}
          <Button size="sm" onClick={() => edit(saved)}>
            {t("Edit server instructions and style")}
          </Button>
        </div>
      )}
      {editing && <Edit before={editing} close={() => edit(undefined)} />}
    </Section>
  );
}

function Reach() {
  return (
    <>
      <p className="text-fg2">
        {t(
          "Every agent in every workspace on this server receives this text, including agents and workspaces added later. The AI providers they use receive it too, and people who chat with an agent may see it in replies.",
        )}
      </p>
      <p className="text-fg2">
        {t("Leave out anything that belongs to one workspace. Workspace text is never copied here.")}
      </p>
    </>
  );
}

function Edit({ before, close }: { before: Saved; close: () => void }) {
  const save = useAction(write, {
    quiet: true,
    onSuccess: () => {
      toast(t("Saved for this server"));
      close();
    },
  });
  return (
    <GuidanceEditor
      title={t("Server instructions and style")}
      about={
        <>
          <Reach />
          <p>{t("Changes apply from the next reply. Tools and permissions stay the same.")}</p>
        </>
      }
      style={{
        label: t("Server reply style"),
        hint: t("A workspace style or an agent’s own style replaces it. Clear this field to remove it."),
      }}
      instructions={{
        label: t("Server instructions"),
        hint: t(
          "Added to workspace and agent instructions, which take priority if they differ. Clear this field to remove them.",
        ),
      }}
      action={t("Save for every agent")}
      before={before.shared}
      saving={save.isPending}
      error={save.error}
      save={(shared) => save.mutate({ revision: before.revision, shared })}
      close={close}
    />
  );
}
