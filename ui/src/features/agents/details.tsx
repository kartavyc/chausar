/**
 * What is set once and rarely again: its colour and manner, where it sits in the list, the folders it
 * may use, which AI to turn to when its own is away, and when it may disturb the owner. The first
 * day's settings are on About; these are a level deeper.
 */
import { X } from "lucide-react";
import { useState } from "react";
import type { Choice, Notify } from "@/contracts";
import { type Agent, type AgentUpdate, useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Choices,
  ErrorNote,
  Field,
  IconButton,
  Input,
  List,
  Row,
  Section,
  Switch,
  confirm,
  toast,
} from "@/kit";
import { works } from "@/features/ai/ask";
import { backupRoute, useSwitchSettings } from "@/features/ai/backups";
import { ModelPick } from "@/features/ai/model-pick";
import { useProviders } from "@/features/ai/use-providers";
import { useAgentAccess, useMay, useOwner } from "@/shell/role";
import { agentName } from "./names";
import { Appearance } from "./portrait";
import { ProfileField } from "./profile-field";
import { ReplyStyle } from "./guidance";
import { ReplyColour } from "./reply-colour";

export const notifyWords: Record<Notify, { title: string; about: string }> = {
  needs_you: {
    title: "Only when it needs me",
    about: "A question, a yes to give or work that is stuck.",
  },
  everything: {
    title: "Whenever it finishes or needs me",
    about: "Also when a piece of work is done.",
  },
  nothing: {
    title: "Never",
    about: "No notice from this agent. Home still shows what needs you.",
  },
};

export function Details({ a: given }: { a: Agent }) {
  const update = useAction("agents.update", { quiet: true });
  // What was just saved, until the page's own copy catches up.
  const a =
    update.data?.id === given.id &&
    update.data.portrait === given.portrait &&
    update.data.chat_color === given.chat_color &&
    update.data.updated_at >= given.updated_at
      ? update.data
      : given;
  const access = useAgentAccess();
  const mayUpdate = useMay("agents.update");
  const looks = mayUpdate && access([a.id], "manage");
  // Everything past how it looks (hiding, folders, another AI, notices) is the owner's to change.
  const owner = useOwner() === true;
  const save = (change: AgentUpdate) =>
    update.mutate({ id: a.id, ...change }, { onSuccess: () => toast(t("Saved")) });
  if (!looks) return <p className="text-mute">{t("Only people who work here can change this.")}</p>;
  return (
    <div>
      {update.error && <ErrorNote className="mb-6" error={update.error} />}
      <Look a={a} save={save} owner={owner} />
      <Place a={a} save={save} owner={owner} />
      {owner && <Folders a={a} save={save} error={update.error?.message} />}
      {owner && <Away a={a} save={save} />}
      {owner && <Notices a={a} save={save} />}
    </div>
  );
}
type Save = (change: AgentUpdate) => void;

function Look({ a, save, owner }: { a: Agent; save: Save; owner: boolean }) {
  return (
    <Section title={t("How it looks and talks")}>
      <div className="flex flex-col gap-5 pt-1">
        <Appearance a={a} change={(color) => save({ avatar: { ...a.avatar, color } })} />
        {owner && <ReplyColour key={a.id} agent={a} />}
        {owner && <ReplyStyle agent={a} />}
      </div>
    </Section>
  );
}

function Place({ a, save, owner }: { a: Agent; save: Save; owner: boolean }) {
  return (
    <Section title={t("Where it sits in the list")}>
      <div className="flex flex-col gap-4 pt-1">
        <ProfileField
          a={a}
          field="folder"
          label={t("Group")}
          hint={t("Agents with the same group name are listed together.")}
        />
        <Switch
          label={t("Keep it at the top")}
          checked={a.pinned}
          onChange={(pinned) => save({ pinned })}
          disabled={a.lead}
          hint={a.lead ? t("Chausar always is.") : undefined}
        />
        {owner && !a.lead && (
          <Switch
            label={t("Keep it out of the list")}
            hint={t("It still works and keeps its history. Find it under hidden agents.")}
            checked={a.hidden}
            onChange={(hidden) => save({ hidden })}
          />
        )}
      </div>
    </Section>
  );
}

/** More folders on this computer it may read and write. The engine refuses the wide or private ones. */
function Folders({ a, save, error }: { a: Agent; save: Save; error?: string }) {
  const dirs = a.extra_dirs ?? [];
  const [path, setPath] = useState("");
  const add = async () => {
    const p = path.trim();
    if (!p) return;
    const yes = await confirm({
      title: t("Let {name} use this folder?", { name: agentName(a) }),
      about: t("It may read and change everything in {path}.", { path: p }),
      action: t("Allow it"),
    });
    if (yes) {
      save({ extra_dirs: [...dirs, p] });
      setPath("");
    }
  };
  return (
    <Section title={t("Folders it may use")}>
      {dirs.length > 0 && (
        <List className="mb-3">
          {dirs.map((d) => (
            <Row
              key={d}
              title={<span className="font-normal break-all">{d}</span>}
              showActions
              actions={
                <IconButton
                  icon={X}
                  label={t("Take away {folder}", { folder: d })}
                  onClick={() => save({ extra_dirs: dirs.filter((x) => x !== d) })}
                />
              }
            />
          ))}
        </List>
      )}
      <form
        className="flex items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <Field
          label={t("Add a folder on this computer")}
          className="flex-1"
          hint={a.dir ? t("The agent’s working folder in Files is {folder}.", { folder: a.dir }) : undefined}
          error={error && path ? error : undefined}
        >
          <Input
            value={path}
            placeholder="/Users/asha/Projects/shop"
            onChange={(e) => setPath(e.target.value)}
          />
        </Field>
        <Button type="submit" disabled={!path.trim()}>
          {t("Add")}
        </Button>
      </form>
    </Section>
  );
}

/** Tried in order when its own AI is out of quota, signed out or down. */
function Away({ a, save }: { a: Agent; save: Save }) {
  const { list } = useProviders();
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const pin = useSwitchSettings();
  const usual = a.fallbacks ?? [];
  const primary = a.provider_id ?? choices.data?.default?.provider_id ?? list.find((p) => p.default)?.id;
  const able = list.filter((p) => works(p) && p.id !== primary && !usual.some((c) => c.provider_id === p.id));
  const order = backupRoute(list, primary, [...usual, ...(choices.data?.fallback ?? [])]);
  const [pick, setPick] = useState<Choice>({});
  const name = (c: Choice) => {
    const p = list.find((x) => x.id === c.provider_id);
    const m = p?.models.find((x) => x.id === c.model);
    return [p?.name ?? c.provider_id, c.model && (m?.name || c.model)].filter(Boolean).join(", ");
  };
  if (!list.length && !usual.length) return null;
  return (
    <Section title={t("If its AI is not available")}>
      {pin && (
        <div className="py-3">
          <Switch
            checked={!!a.wait_for_ai}
            label={t("Never switch accounts automatically")}
            onChange={(wait_for_ai) => save({ wait_for_ai })}
            hint={t(
              "Keep the AI chosen for this job, even when it has reached a limit. A chat choice still sets the first AI.",
            )}
          />
        </div>
      )}
      {!a.wait_for_ai && (
        <>
          <p className="mb-2 text-sm text-mute wrap-anywhere">
            {order
              ? t("Available backups in order, including shared accounts · {order}", { order })
              : t("No backup is available here.")}
          </p>
          {usual.length > 0 && (
            <List className="mb-3">
              {usual.map((c, i) => (
                <Row
                  key={`${c.provider_id}${c.model}${i}`}
                  title={<span className="font-normal">{name(c)}</span>}
                  showActions
                  actions={
                    <IconButton
                      icon={X}
                      label={t("Take away {name}", { name: name(c) })}
                      onClick={() => save({ fallbacks: usual.filter((_, j) => j !== i) })}
                    />
                  }
                />
              ))}
            </List>
          )}
          {able.length > 0 && (
            <div className="flex flex-col gap-3">
              <ModelPick value={pick} list={able} onChange={setPick} />
              <div>
                <Button
                  disabled={!pick.provider_id}
                  onClick={() => {
                    save({ fallbacks: [...usual, pick] });
                    setPick({});
                  }}
                >
                  {t("Add to the list")}
                </Button>
              </div>
            </div>
          )}
        </>
      )}
    </Section>
  );
}

/** When it may disturb the owner: read by the notices in `features/home/desktop-notices.tsx`. */
function Notices({ a, save }: { a: Agent; save: Save }) {
  return (
    <Section title={t("When it may tell you")}>
      <div className="-mx-2">
        <Choices<Notify>
          label={t("When it may tell you")}
          value={a.notify ?? "needs_you"}
          onChange={(notify) => save({ notify })}
          options={(Object.keys(notifyWords) as Notify[]).map((v) => ({
            value: v,
            label: t(notifyWords[v].title),
            hint: t(notifyWords[v].about),
          }))}
        />
      </div>
      <p className="mt-1 text-sm text-mute">
        {t("This is for notices on your computer. Turn those on in Settings.")}
      </p>
      <Switch
        label={t("Check replies for unfinished work")}
        checked={!!a.finish_check}
        onChange={(finish_check) => save({ finish_check })}
        hint={t(
          "In direct chats, flag open steps, failed changes, missing files or repeated replies after using tools. This check runs on your computer and never retries a task.",
        )}
      />
    </Section>
  );
}
