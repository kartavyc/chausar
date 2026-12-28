import { useEffect, useState } from "react";
import {
  asError,
  useAction,
  useCall,
  useCurrentServer,
  useHas,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Field, Input, Load, Section, Select, confirm, toast } from "@/kit";
import { go } from "@/shell/router";
import { BrowserRecovery } from "./recovery";
import type {
  SupervisedSiteAssignment as SiteAssignment,
  SupervisedSiteReview as SitePreview,
  SupervisedBrowserProfile as SupervisedProfile,
} from "@/contracts";

const topics = ["browser_profiles"];

export function SupervisedProfiles() {
  const enabled = useHas("browser.supervised_profiles");
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const workspace = useWorkspace();
  const server = useCurrentServer();
  if (!enabled || status.state !== "online" || me.error || !me.data?.host_owner) return null;
  return <ManageProfiles key={JSON.stringify([server.id, workspace.id])} />;
}

function ManageProfiles() {
  const profiles = useOp("browser.supervised_profiles", {}, { topics, every: 5000 });
  const [name, setName] = useState("");
  const [profileId, setProfile] = useState("");
  const create = useAction("browser.supervised_create", {
    onSuccess: (profile) => {
      setName("");
      setProfile(profile.id);
      void profiles.refetch();
    },
  });
  const list = profiles.data ?? [];
  const profile = list.find((item) => item.id === profileId);
  return (
    <Section title={t("Supervised site sharing")}>
      <div className="grid max-w-2xl gap-4">
        <p className="text-sm text-fg2">
          {t(
            "Sign in directly in a Chausar browser window. Assign exact HTTPS sites to named agents, then review each passage before sharing.",
          )}
        </p>
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim() && !create.isPending) create.mutate({ name });
          }}
        >
          <Field label={t("Supervised profile name")} className="min-w-48 flex-1">
            <Input value={name} maxLength={100} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Button type="submit" busy={create.isPending} disabled={!name.trim()}>
            {t("Make profile")}
          </Button>
        </form>
        <Load query={profiles} empty={<p className="text-sm text-fg2">{t("No supervised profiles yet.")}</p>}>
          {(items) => (
            <Select
              label={t("Supervised browser profile")}
              value={profile?.id}
              options={items.map((item) => ({ value: item.id, label: item.name }))}
              onChange={setProfile}
            />
          )}
        </Load>
        {profile && !profiles.error && (
          <ManageSites key={profile.id} profile={profile} refresh={() => void profiles.refetch()} />
        )}
      </div>
    </Section>
  );
}

function ManageSites({ profile, refresh }: { profile: SupervisedProfile; refresh: () => void }) {
  const args = { profile: profile.id };
  const grants = useOp("browser.supervised_assignments", args, { topics });
  const people = useAgents();
  const [origin, setOrigin] = useState("");
  const [agent, setAgent] = useState("");
  const [grantId, setGrant] = useState("");
  const grant = grants.data?.find((item) => item.id === grantId);
  const assign = useAction("browser.supervised_assign", {
    onSuccess: (item) => {
      setGrant(item.id);
      setOrigin("");
      void grants.refetch();
    },
  });
  const close = useAction("browser.supervised_close", { onSuccess: refresh });
  const open = useAction("browser.supervised_open", { onSuccess: refresh });
  const forget = useAction("browser.supervised_forget", { onSuccess: refresh });
  const revoke = useAction("browser.supervised_revoke", { onSuccess: () => void grants.refetch() });
  const agentName = (item: SiteAssignment) => people.byId.get(item.agent_id)?.name || t("Unavailable agent");
  return (
    <section aria-label={profile.name} className="grid gap-3 rounded-lg border border-line p-3">
      <form
        className="grid gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (origin.trim() && agent && !assign.isPending) assign.mutate({ ...args, origin, agent });
        }}
      >
        <Field
          label={t("Exact HTTPS origin")}
          hint={t("Include the port if the site uses one. Put only the origin here.")}
        >
          <Input
            value={origin}
            maxLength={512}
            placeholder="https://site.example:8443"
            onChange={(e) => setOrigin(e.target.value)}
          />
        </Field>
        <div className="flex flex-wrap items-center gap-2">
          <Select
            label={t("Assign to agent")}
            value={agent}
            onChange={setAgent}
            options={people.team.map((a) => ({ value: a.id, label: a.name }))}
          />
          <Button
            type="submit"
            busy={assign.isPending}
            disabled={!origin.trim() || !agent || !!people.query.error}
          >
            {t("Assign site")}
          </Button>
        </div>
      </form>
      <Load query={grants} empty={<p className="text-sm text-fg2">{t("No site assignments.")}</p>}>
        {(items) => (
          <ul className="grid gap-2">
            {items.map((item) => (
              <li key={item.id} className="flex flex-wrap items-center justify-between gap-2 text-sm">
                <span className="wrap-anywhere">
                  {item.origin} · {agentName(item)}
                </span>
                <Button
                  size="sm"
                  busy={revoke.isPending}
                  aria-label={t("Revoke {site} for {agent}", { site: item.origin, agent: agentName(item) })}
                  onClick={() => revoke.mutate({ ...args, assignment: item.id })}
                >
                  {t("Revoke")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </Load>
      {!!grants.data?.length && !grants.error && (
        <Select
          label={t("Site and agent for this window")}
          value={grant?.id}
          onChange={setGrant}
          options={grants.data.map((item) => ({
            value: item.id,
            label: `${item.origin} · ${agentName(item)}`,
          }))}
        />
      )}
      <div className="flex flex-wrap items-center gap-2">
        {profile.open ? (
          <Button busy={close.isPending} onClick={() => close.mutate(args)}>
            {t("Close browser window")}
          </Button>
        ) : (
          <Button
            busy={open.isPending}
            disabled={!grant || !!grants.error}
            onClick={() => grant && open.mutate({ ...args, assignment: grant.id })}
          >
            {t("Open site in managed browser")}
          </Button>
        )}
        {grant &&
          !grants.error &&
          !people.query.error &&
          people.team.some((agent) => agent.id === grant.agent_id) && (
            <BrowserRecovery
              key={JSON.stringify([grant.id, grant.origin, grant.agent_id, profile.name])}
              profile={profile}
              grant={grant}
              agent={agentName(grant)}
              refresh={refresh}
            />
          )}
        <Button
          kind="ghost"
          busy={forget.isPending}
          onClick={async () => {
            if (
              await confirm({
                title: t("Forget {name} and its sign-ins?", { name: profile.name }),
                about: t("This closes its browser window and deletes its saved site data and assignments."),
                action: t("Forget profile"),
                danger: true,
              })
            )
              forget.mutate(args);
          }}
        >
          {t("Forget profile")}
        </Button>
      </div>
      {profile.open && grant && !grants.error && (
        <ReviewSite key={grant.id} profile={profile.id} grant={grant} />
      )}
    </section>
  );
}

function ReviewSite({ profile, grant }: { profile: string; grant: SiteAssignment }) {
  const chats = useOp(
    "conversations.list",
    { agent_id: grant.agent_id, limit: 100 },
    {
      topics: ["runs", "conversations", "messages", "queued_messages"],
    },
  );
  const available = (chats.data ?? []).filter(
    (chat) =>
      chat.kind === "direct" &&
      chat.state === "open" &&
      !chat.active.length &&
      !chat.queued &&
      chat.agent_ids.length === 1 &&
      chat.agent_ids[0] === grant.agent_id,
  );
  const [chat, setChat] = useState("");
  const [reviewing, setReviewing] = useState(false);
  const selected = available.some((item) => item.id === chat);
  return (
    <div className="grid gap-2">
      <p className="text-sm text-fg2">
        {t(
          "In the managed window, sign in yourself and bring the text into view in the original tab. Then choose an idle direct chat.",
        )}
      </p>
      <Load
        query={chats}
        empty={<p className="text-sm text-fg2">{t("Open a direct chat with this agent first.")}</p>}
      >
        {() =>
          available.length ? (
            <Select
              label={t("Direct chat for this excerpt")}
              value={selected ? chat : undefined}
              onChange={setChat}
              options={available.map((item) => ({ value: item.id, label: item.title || t("Untitled chat") }))}
            />
          ) : (
            <p className="text-sm text-fg2">{t("Open a direct chat with this agent first.")}</p>
          )
        }
      </Load>
      <div>
        <Button kind="primary" disabled={!selected || !!chats.error} onClick={() => setReviewing(true)}>
          {t("Review visible text")}
        </Button>
      </div>
      {reviewing && (
        <ReviewDialog
          key={chat}
          profile={profile}
          assignment={grant.id}
          chat={chat}
          close={() => setReviewing(false)}
        />
      )}
    </div>
  );
}

function ReviewDialog({
  profile,
  assignment,
  chat,
  close,
}: {
  profile: string;
  assignment: string;
  chat: string;
  close: () => void;
}) {
  const call = useCall();
  const workspace = useWorkspace();
  const [preview, setPreview] = useState<SitePreview>();
  const [problem, setProblem] = useState("");
  const [stamp, setStamp] = useState("");
  const [question, setQuestion] = useState("");
  const [sent, setSent] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    void call("browser.supervised_review", { profile, assignment, conversation: chat }, controller.signal)
      .then((review) => {
        if (!controller.signal.aborted) setPreview(review);
      })
      .catch((error: unknown) => {
        if (!controller.signal.aborted) setProblem(said(asError(error).message));
      });
    return () => controller.abort();
  }, [assignment, call, chat, profile]);
  const share = useAction("browser.supervised_share", {
    onSuccess: () => {
      setSent(true);
      setPreview(undefined);
      toast(t("Reply requested in the selected chat."));
    },
  });
  return (
    <Dialog
      open
      width="md"
      title={t("Review a site excerpt")}
      onOpenChange={(isOpen) => !isOpen && close()}
      actions={
        <>
          <Button onClick={close}>{sent ? t("Done") : t("Cancel")}</Button>
          {sent ? (
            <Button kind="primary" onClick={() => go(`/chat/${encodeURIComponent(chat)}`)}>
              {t("Open chat")}
            </Button>
          ) : (
            <Button
              kind="primary"
              type="submit"
              form="supervised-excerpt"
              disabled={!preview || !stamp || !question.trim() || !!share.error}
              busy={share.isPending}
            >
              {t("Share excerpt and ask agent")}
            </Button>
          )}
        </>
      }
    >
      {sent ? (
        <p role="status">{t("Reply requested in the selected chat.")}</p>
      ) : problem ? (
        <p role="alert">{problem}</p>
      ) : !preview ? (
        <p role="status">{t("Checking visible page text…")}</p>
      ) : !preview.excerpts.length ? (
        <p role="status">
          {t(
            "There is no eligible text in view. Scroll to the passage in the managed window and review again.",
          )}
        </p>
      ) : (
        <form
          id="supervised-excerpt"
          className="grid gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            if (stamp && question.trim() && !share.isPending && !share.error)
              share.mutate({ review: preview.review, stamp, question });
          }}
        >
          <div className="rounded-md bg-inner p-3 text-sm wrap-anywhere">
            <p>
              {preview.origin} · {preview.profile_name}
            </p>
            <p>
              {workspace.name} · {preview.recipient.conversation_title || t("Untitled chat")} ·{" "}
              {preview.recipient.agent_name}
            </p>
            <p className="mt-1 text-fg2">
              {t(
                "The chosen text goes to the agent’s AI for one reply. Check the passage for private information. Keep this page open until the reply starts.",
              )}
            </p>
          </div>
          <fieldset
            className="grid max-h-64 gap-2 overflow-y-auto rounded-md border border-line p-2"
            disabled={share.isPending}
          >
            <legend>{t("Choose one passage to share")}</legend>
            {preview.excerpts.map((piece) => (
              <label key={piece.stamp} className="flex min-h-8 items-start gap-2 text-sm wrap-anywhere">
                <input
                  type="radio"
                  name="excerpt"
                  className="mt-1"
                  checked={stamp === piece.stamp}
                  onChange={() => setStamp(piece.stamp)}
                />
                <span>{piece.text}</span>
              </label>
            ))}
          </fieldset>
          <Field label={t("Question for the agent")}>
            <Input
              value={question}
              maxLength={1000}
              disabled={share.isPending}
              onChange={(e) => setQuestion(e.target.value)}
            />
          </Field>
          {share.error && <p role="alert">{t("Close this review and check the page and chat again.")}</p>}
        </form>
      )}
    </Dialog>
  );
}
