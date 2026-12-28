import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { ChannelMembers, ChannelMemberSelection, Conversation } from "@/contracts";
import { type EngineError, opQuery, useEngine, useHasAll, useWorkspace } from "@/engine";
import { cleanName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Waiting } from "@/kit";

export function currentSelection(selection?: ChannelMemberSelection, review?: ChannelMembers) {
  return (
    !selection ||
    (!!review &&
      selection.revision === review.revision &&
      selection.keys.every((key) => review.people.some((person) => person.key === key)))
  );
}

export function useChannelMembers(
  chat: Conversation | undefined,
  agents: string[],
  allowed: boolean,
  conflict: boolean,
  resetError: () => void,
) {
  const ws = useWorkspace();
  const supported = useHasAll(["conversations.channel_members", "people.audiences"]);
  const [selection, select] = useState<ChannelMemberSelection>();
  const enabled =
    allowed &&
    supported &&
    ws.kind === "business" &&
    ws.state === "active" &&
    (chat
      ? chat.kind === "group" &&
        chat.workspace_id === ws.id &&
        !chat.parent_id &&
        chat.origin !== "history_import"
      : agents.length > 0);
  const query = useQuery<ChannelMembers, EngineError>({
    ...opQuery(
      useEngine(),
      ws.id,
      "conversations.channel_members",
      chat ? { id: chat.channel_id ?? chat.id } : { agent_ids: agents },
      ["devices", "agents", "workspaces"],
    ),
    enabled,
    staleTime: 0,
    refetchOnMount: "always",
    refetchInterval: 60_000,
    gcTime: 0,
  });
  // Never fall back to names from a failed, disabled or previously cached lookup.
  const review = enabled && !query.error && query.isFetchedAfterMount ? query.data : undefined;
  const stale = !!selection && (conflict || !currentSelection(selection, review));
  const ready = !selection || (!stale && !query.isFetching);
  const reset = () => {
    select(undefined);
    resetError();
    if (enabled) void query.refetch();
  };
  return {
    selection,
    ready,
    controls: (disabled: boolean) => {
      if (stale && (!enabled || !query.isFetching || conflict))
        return (
          <div className="space-y-2">
            <p role="alert">{t("The team changed. Clear your selection and check the members again.")}</p>
            <Button size="sm" disabled={disabled} onClick={reset}>
              {t("Clear member selection")}
            </Button>
          </div>
        );
      if (!enabled) return null;
      if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
      if (!review) return <Waiting />;
      return (
        <MemberRoster
          review={review}
          selection={selection}
          disabled={disabled || query.isFetching}
          change={chat ? undefined : select}
        />
      );
    },
  };
}

export function MemberRoster({
  review,
  selection,
  disabled,
  change,
}: {
  review: ChannelMembers;
  selection?: ChannelMemberSelection;
  disabled: boolean;
  change?: (selection?: ChannelMemberSelection) => void;
}) {
  const [search, setSearch] = useState("");
  const counts = new Map<string, number>();
  const rows = review.people.map(({ key, name }) => {
    const clean = cleanName(name);
    counts.set(clean, (counts.get(clean) ?? 0) + 1);
    return { key, name: clean };
  });
  const label = ({ key, name }: (typeof rows)[number]) => {
    if (!name) return t("Teammate {id}", { id: key.slice(0, 6) });
    return counts.get(name) !== 1 || name === t("You") || name === t("Workspace owner")
      ? name + " · " + key.slice(0, 6)
      : name;
  };
  if (!change) {
    if (!rows.length) return null;
    return (
      <section aria-label={t("Selected members")}>
        <h3 className="font-medium">{t("Selected members")}</h3>
        <ul className="space-y-1 wrap-anywhere">
          {rows.map((row) => (
            <li key={row.key} dir="auto">
              {label(row)}
            </li>
          ))}
        </ul>
      </section>
    );
  }
  const match = search.trim().normalize("NFKC").toLocaleLowerCase();
  const visible = rows.filter((row) => label(row).normalize("NFKC").toLocaleLowerCase().includes(match));
  const keys = selection?.keys ?? [];
  return (
    <fieldset className="min-w-0 space-y-2">
      <legend className="font-medium">{t("Workspace members (optional)")}</legend>
      <p className="text-sm text-fg2">
        {t(
          "Selected members can see that you chose them. Everyone who already has access can still read this chat.",
        )}
      </p>
      {review.pending_invite && (
        <p className="text-sm text-fg2">{t("An unused invitation can give another device access.")}</p>
      )}
      {rows.length ? (
        <>
          <Field label={t("Search workspace members")}>
            <Input type="search" value={search} onChange={(e) => setSearch(e.target.value)} />
          </Field>
          <ul aria-label={t("Workspace members")} className="max-h-48 overflow-y-auto px-2">
            {visible.map((row) => (
              <li key={row.key} className="flex min-h-10 items-center py-1 wrap-anywhere">
                <Checkbox
                  label={label(row)}
                  checked={keys.includes(row.key)}
                  disabled={disabled}
                  onChange={(on) => {
                    const next = on ? [...keys, row.key] : keys.filter((key) => key !== row.key);
                    change(next.length ? { revision: review.revision, keys: next } : undefined);
                  }}
                />
              </li>
            ))}
          </ul>
          {!visible.length && <p role="status">{t("No matching members")}</p>}
          <p role="status" className="text-sm text-fg2">
            {t("Members selected: {n}", { n: keys.length })}
          </p>
        </>
      ) : (
        <p role="status" className="text-sm text-mute">
          {t("No workspace members can post with these agents.")}
        </p>
      )}
    </fieldset>
  );
}
