import { type ReactNode, type RefObject, useRef, useState } from "react";
import type { Agent } from "@/contracts";
import type { EngineError } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input } from "@/kit";

export const rosterLimit = 12;

export function ChannelRoster({
  ids,
  original,
  choices,
  byId,
  editable,
  disabled,
  working,
  onChange,
}: {
  ids: string[];
  original: string[];
  choices: Agent[];
  byId: ReadonlyMap<string, Agent>;
  editable: boolean;
  disabled: boolean;
  working: string[];
  onChange: (ids: string[]) => void;
}) {
  const [search, setSearch] = useState("");
  const match = search.trim().normalize("NFKC").toLocaleLowerCase();
  // Keep each row in place while it is checked or promoted so the keyboard stays on that row.
  const rows = [...new Set([...original, ...choices.map((agent) => agent.id), ...ids])]
    .map((id) => {
      const agent = byId.get(id);
      return { id, agent, name: agentName(agent), role: cleanText(agent?.role) };
    })
    .filter(({ name, role }) => `${name} ${role}`.normalize("NFKC").toLocaleLowerCase().includes(match));

  return (
    <div className="space-y-2">
      <Field label={t("Search agents")}>
        <Input type="search" value={search} onChange={(event) => setSearch(event.target.value)} />
      </Field>
      <ul aria-label={t("Agents")} className="max-h-56 overflow-y-auto px-2">
        {rows.map(({ id, agent, name, role }) => {
          const checked = ids.includes(id);
          return (
            <li key={id} className="flex min-h-10 flex-wrap items-center gap-x-2 gap-y-1 py-1 wrap-anywhere">
              <div className="min-w-0 flex-1">
                <Checkbox
                  label={name}
                  checked={checked}
                  disabled={disabled || working.includes(id) || (!checked && ids.length >= rosterLimit)}
                  onChange={(on) => onChange(on ? [...ids, id] : ids.filter((item) => item !== id))}
                />
                {role && (
                  <p className="pl-6 text-xs text-fg2" dir="auto">
                    {role}
                  </p>
                )}
              </div>
              {agent?.state === "paused" && <span className="text-sm text-mute">{t("Paused")}</span>}
              {agent?.state === "archived" && <span className="text-sm text-mute">{t("Archived")}</span>}
              {checked &&
                (ids[0] === id ? (
                  <span className="text-sm text-mute">{t("Answers first")}</span>
                ) : (
                  editable && (
                    <Button
                      size="sm"
                      kind="ghost"
                      disabled={disabled || agent?.state !== "active" || agent.hidden}
                      aria-label={t("Let {name} answer first", { name })}
                      onClick={(event) => {
                        event.currentTarget
                          .closest("li")
                          ?.querySelector<HTMLElement>('[role="checkbox"]')
                          ?.focus();
                        onChange([id, ...ids.filter((item) => item !== id)]);
                      }}
                    >
                      {t("Make first")}
                    </Button>
                  )
                ))}
            </li>
          );
        })}
      </ul>
      {!rows.length && (
        <p role="status" className="text-sm text-mute">
          {t("No matching agents")}
        </p>
      )}
      {editable && !ids.length && <p className="text-sm text-mute">{t("Choose at least one agent.")}</p>}
      {editable && ids.length === rosterLimit && (
        <p className="text-sm text-mute">{t("A group can have up to 12 agents.")}</p>
      )}
    </div>
  );
}

export function ReviewRosterRemoval({
  agents,
  discussions,
  pending,
  disabled,
  notice,
  error,
  returnTo,
  onCancel,
  onSave,
}: {
  agents: { id: string; name: string }[];
  discussions: boolean;
  pending: boolean;
  disabled: boolean;
  notice: ReactNode;
  error: EngineError | null;
  returnTo: RefObject<HTMLButtonElement | null>;
  onCancel: () => void;
  onSave: () => void;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  return (
    <Dialog
      open
      title={t("Remove agents from this chat?")}
      about={
        discussions
          ? t(
              "This changes the team in the main chat and its discussions. It stops current replies and assigned work for the agents you remove.",
            )
          : t("This stops current replies and assigned work for the agents you remove.")
      }
      onOpenChange={(open) => !open && !pending && onCancel()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus();
      }}
      returnTo={returnTo}
      actions={
        <>
          <Button ref={cancel} disabled={pending} onClick={onCancel}>
            {t("Keep editing")}
          </Button>
          <Button kind="danger" busy={pending} disabled={disabled} onClick={onSave}>
            {t("Remove and save")}
          </Button>
        </>
      }
    >
      <ul className="list-disc space-y-1 pl-5 wrap-anywhere">
        {agents.map(({ id, name }) => (
          <li key={id}>{name}</li>
        ))}
      </ul>
      {notice}
      {error && <ErrorNote error={error} />}
    </Dialog>
  );
}
