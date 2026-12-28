import type { AgentBundle } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox, Field, Input, Textarea } from "@/kit";
import { BotAppRequirements } from "./bot-review";

type Entry = AgentBundle["agents"][number];

/** One agent as it will be added or written out, with the fields the owner may change. */
export function AgentDraft({
  entry: { agent, skills },
  original,
  conflict,
  error,
  busy,
  included,
  include,
  editRole,
  editDescription,
  settings,
  apps,
  patch,
}: {
  entry: Entry;
  /** The name as the file had it. Absent when writing a file. */
  original?: string;
  conflict?: string;
  error?: string;
  busy: boolean;
  included: boolean;
  /** Given when this one can be left out. */
  include?: (on: boolean) => void;
  editRole: boolean;
  editDescription: boolean;
  settings: boolean;
  apps?: string[];
  patch: (fields: Partial<Entry["agent"]>) => void;
}) {
  const disabled = busy || !included;
  return (
    <section className="flex flex-col gap-3 border-t pt-3">
      {include && (
        <Checkbox
          label={t("Include {name}", { name: agent.name?.trim() || original || t("Unnamed agent") })}
          checked={included}
          disabled={busy}
          onChange={include}
        />
      )}
      <Field
        label={t("Name")}
        error={error}
        hint={
          original && original !== agent.name?.trim()
            ? [t("Name in the export · {name}", { name: original }), conflict].filter(Boolean).join(" · ")
            : undefined
        }
      >
        <Input
          disabled={disabled}
          value={agent.name ?? ""}
          onChange={(e) => patch({ name: e.target.value })}
        />
      </Field>
      {editRole ? (
        <Field label={t("Agent role")}>
          <Input
            disabled={disabled}
            value={agent.role ?? ""}
            onChange={(e) => patch({ role: e.target.value })}
          />
        </Field>
      ) : (
        agent.role && <p className="text-sm wrap-anywhere">{agent.role}</p>
      )}
      {editDescription ? (
        <Field label={t("Description")}>
          <Textarea
            disabled={disabled}
            value={agent.description ?? ""}
            onChange={(e) => patch({ description: e.target.value })}
          />
        </Field>
      ) : (
        agent.description && <p className="text-sm wrap-anywhere">{agent.description}</p>
      )}
      <Field label={t("Instructions")}>
        <Textarea
          disabled={disabled}
          rows={6}
          value={agent.instructions ?? ""}
          onChange={(e) => patch({ instructions: e.target.value })}
        />
      </Field>
      {agent.personality && <p className="text-sm wrap-anywhere whitespace-pre-wrap">{agent.personality}</p>}
      {apps && <BotAppRequirements apps={apps} />}
      {agent.wait_for_ai && (
        <p className="text-sm text-fg2">
          {t("{name} will not switch accounts automatically.", { name: agent.name || t("Agent") })}
        </p>
      )}
      {settings && (
        <div className="rounded-md border p-3 text-sm wrap-anywhere">
          <p>
            {t("AI · {name}", {
              name: [agent.provider_id, agent.model].filter(Boolean).join(" · ") || t("Workspace default"),
            })}
          </p>
          <p>{t("Tools · {names}", { names: agent.tools?.join(", ") || t("Workspace default") })}</p>
          <p>
            {t("Skills · {names}", {
              names: skills?.[0] === "@none" ? t("None") : skills?.join(", ") || t("Workspace default"),
            })}
          </p>
        </div>
      )}
    </section>
  );
}
