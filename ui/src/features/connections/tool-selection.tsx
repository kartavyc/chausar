import { useState } from "react";
import type { McpChosenTool, McpServer } from "@/contracts";
import { type EngineError, useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, confirm, ErrorNote, List, Row, Section, Status } from "@/kit";
import { selectionRows, selectionToSave } from "./selection-rows";

type Props = { s: McpServer; disabled: boolean; refresh: () => Promise<unknown> };

/** The owner's list of which of a server's tools may be used at all, by every account of it. */
export function ToolSelection({ s, disabled, refresh }: Props) {
  const may = useHas("mcp.select_tools");
  const [editing, setEditing] = useState(false);
  const done = () => setEditing(false);
  // Kept here, not in the editor: a conflict brings a newer list, and its reason must stay visible.
  const save = useAction("mcp.select_tools", { quiet: true, onSuccess: done });
  const offerAll = useAction("mcp.offer_all_tools", { quiet: true, onSuccess: done });
  if (!may) return null;
  const rows = selectionRows(s);
  if (!s.selection && !rows.length) return null;
  const blocked = rows.filter((row) => !row.chosen).length;
  const missing = rows.filter((row) => !row.tool).length;
  return (
    <Section title={t("Tools this workspace may use")}>
      {editing ? (
        <EditSelection
          // Ticks made against an older list must not be saved over a newer one.
          key={JSON.stringify([s.selection?.version, rows.map((row) => [row.name, row.tool?.definition])])}
          s={s}
          disabled={disabled}
          saving={save.isPending}
          offering={offerAll.isPending}
          error={save.error ?? offerAll.error}
          onSave={(tools, seen) => {
            offerAll.reset();
            save.mutate({ id: s.id, tools, seen }, { onError: () => void refresh() });
          }}
          onOfferAll={(seen) => {
            save.reset();
            offerAll.mutate({ id: s.id, seen }, { onError: () => void refresh() });
          }}
          onCancel={done}
        />
      ) : (
        <div className="space-y-2">
          <p className="text-fg2">
            {s.selection
              ? t("Only the tools you chose can be used. New tools stay blocked until you choose them.")
              : s.offered
                ? t("This workspace can use the tools included in the offer.")
                : t("Every tool this server lists can be used, including tools it adds later.")}
          </p>
          {s.selection && <p>{t("{n} chosen, {blocked} blocked", { n: rows.length - blocked, blocked })}</p>}
          {missing > 0 && (
            <p className="text-fg2">
              {t("{n} chosen but not listed at the last check. They stay chosen.", { n: missing })}
            </p>
          )}
          <Button
            size="sm"
            disabled={disabled}
            onClick={() => {
              save.reset();
              offerAll.reset();
              setEditing(true);
            }}
          >
            {t("Choose tools")}
          </Button>
        </div>
      )}
    </Section>
  );
}

function EditSelection({
  s,
  disabled,
  saving,
  offering,
  error,
  onSave,
  onOfferAll,
  onCancel,
}: {
  s: McpServer;
  disabled: boolean;
  saving: boolean;
  offering: boolean;
  error: EngineError | null;
  onSave: (tools: McpChosenTool[], seen?: string) => void;
  onOfferAll: (seen: string) => void;
  onCancel: () => void;
}) {
  const rows = selectionRows(s);
  const [on, setOn] = useState<ReadonlySet<string>>(
    () => new Set(rows.filter((row) => row.chosen).map((row) => row.name)),
  );
  const busy = saving || offering;
  const seen = s.selection?.version;
  const toggle = (name: string, value: boolean) => {
    const next = new Set(on);
    if (value) next.add(name);
    else next.delete(name);
    setOn(next);
  };
  return (
    <div className="space-y-3">
      <p className="text-fg2">
        {t(
          "Anything you leave out is blocked for agents, workflows and you. This covers every account of this server.",
        )}
      </p>
      <List>
        {rows.map((row) => (
          <Row
            key={row.name}
            stack
            title={
              <Checkbox
                label={row.name}
                checked={on.has(row.name)}
                disabled={busy || disabled}
                onChange={(value) => toggle(row.name, value)}
              />
            }
            sub={
              <>
                {row.tool?.description}
                {!row.tool && <span className="block">{t("Not listed at the last check")}</span>}
                {row.changed && (
                  <span className="block">
                    <Status tone="needs">{t("Changed since you chose it")}</Status>
                  </span>
                )}
              </>
            }
          />
        ))}
      </List>
      {on.size === 0 && <p>{t("No tools are chosen. This blocks all of them.")}</p>}
      {error && <ErrorNote error={error} />}
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          kind="primary"
          busy={saving}
          disabled={busy || disabled}
          onClick={() => onSave(selectionToSave(s, on), seen)}
        >
          {t("Save chosen tools")}
        </Button>
        {seen !== undefined && (
          <Button
            size="sm"
            busy={offering}
            disabled={busy || disabled}
            onClick={async () => {
              const yes = await confirm({
                title: s.offered
                  ? t("Allow every tool in the offer from {name}?", { name: s.title })
                  : t("Allow every tool from {name}?", { name: s.title }),
                about: s.offered
                  ? t("This allows every tool in the offer.")
                  : t("This removes your list. Tools the server adds later can be used too."),
                action: s.offered ? t("Allow offered tools") : t("Allow every tool"),
                danger: true,
              });
              if (yes) onOfferAll(seen);
            }}
          >
            {s.offered ? t("Allow offered tools") : t("Allow every tool")}
          </Button>
        )}
        <Button size="sm" kind="ghost" disabled={busy} onClick={onCancel}>
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}
