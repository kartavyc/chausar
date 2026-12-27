/** What we know about the person, each thing with where it comes from, to put right or take away. */
import { Check, Pencil, Plus, Trash2 } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { ProfileFact } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  Field,
  IconButton,
  List,
  Load,
  Row,
  Section,
  Select,
  Textarea,
  confirm,
} from "@/kit";
import { Panel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { doubts, kindOrder, kinds, valueWords } from "./words";

export default function AboutPanel() {
  const profile = useOp("profile.get", {});
  const [editing, setEditing] = useState<ProfileFact | "new" | null>(null);
  const clear = useAction("profile.clear");
  const may = useMay("profile.correct");
  return (
    <Panel title={t("What we know about you")}>
      <p className="mb-5 text-fg2">
        {t("Advice rests on this. Put right what is wrong and take away what should not be here.")}
      </p>
      <Load
        query={profile}
        isEmpty={(p) => p.facts.length === 0}
        empty={
          <Empty
            title={t("Nothing yet")}
            action={may && <Button onClick={() => setEditing("new")}>{t("Add something")}</Button>}
          />
        }
      >
        {(p) => {
          const sure = p.facts.filter((f) => f.origin.kind !== "guess");
          const guesses = p.facts.filter((f) => f.origin.kind === "guess");
          return (
            <>
              {guesses.length > 0 && (
                <Section title={t("Is this right?")}>
                  <List>
                    {guesses.map((f) => (
                      <Known key={f.id} fact={f} onEdit={() => setEditing(f)} />
                    ))}
                  </List>
                </Section>
              )}
              {kindOrder
                .map((k) => [k, sure.filter((f) => f.kind === k)] as const)
                .filter(([, all]) => all.length > 0)
                .map(([k, all]) => (
                  <Section key={k} title={t(kinds[k])} className="mb-6">
                    <List>
                      {all.map((f) => (
                        <Known key={f.id} fact={f} onEdit={() => setEditing(f)} />
                      ))}
                    </List>
                  </Section>
                ))}
              {p.unknown.length > 0 && (
                <p className="mb-6 text-sm text-mute">
                  {t("Would help the advice: {things}", {
                    things: p.unknown.map((k) => t(kinds[k]).toLowerCase()).join(", "),
                  })}
                </p>
              )}
              {may && (
                <div className="flex flex-wrap gap-2">
                  <Button icon={Plus} onClick={() => setEditing("new")}>
                    {t("Add something")}
                  </Button>
                  <Button
                    kind="ghost"
                    busy={clear.isPending}
                    onClick={() =>
                      void confirm({
                        title: t("Forget everything about you?"),
                        about: t("Conversations, documents and plans stay. This cannot be undone."),
                        action: t("Forget it"),
                        danger: true,
                      }).then((yes) => yes && clear.mutate({}))
                    }
                  >
                    {t("Forget everything")}
                  </Button>
                </div>
              )}
            </>
          );
        }}
      </Load>
      {editing && <Edit fact={editing === "new" ? null : editing} onClose={() => setEditing(null)} />}
    </Panel>
  );
}

function Known({ fact: f, onEdit }: { fact: ProfileFact; onEdit: () => void }) {
  const right = useAction("profile.correct");
  const remove = useAction("profile.remove");
  const may = useMay("profile.correct");
  return (
    <Row
      title={<span className="font-normal">{f.text}</span>}
      sub={<From fact={f} />}
      meta={valueWords(f.value)}
      stack
      showActions={f.origin.kind === "guess"}
      actions={
        may && (
          <>
            {f.origin.kind === "guess" && (
              <IconButton
                size="sm"
                icon={Check}
                label={t("This is right")}
                onClick={() => right.mutate({ id: f.id })}
              />
            )}
            <IconButton size="sm" icon={Pencil} label={t("Change it")} onClick={onEdit} />
            <IconButton
              size="sm"
              icon={Trash2}
              label={t("Take it away")}
              onClick={() => remove.mutate({ id: f.id })}
            />
          </>
        )
      }
    />
  );
}

/** Where it is from, with a way to the words themselves. */
function From({ fact }: { fact: ProfileFact }) {
  const o = fact.origin;
  switch (o.kind) {
    case "person":
      return <>{t("You wrote this")}</>;
    case "guess":
      return <>{t("A guess. {why}", { why: t(doubts[o.why] ?? "") })}</>;
    case "message":
      return (
        <Link className="text-link underline" to={`/chat/${o.conversation_id}?message=${o.message_id}`}>
          {t("You said: “{quote}”", { quote: o.quote })}
        </Link>
      );
    case "document": {
      const words = o.page
        ? t("{name}, page {page}: “{quote}”", { name: o.name, page: o.page, quote: o.quote })
        : t("{name}: “{quote}”", { name: o.name, quote: o.quote });
      if (!o.file_id) return <>{words}</>;
      return (
        <Link className="text-link underline" to={`/files?panel=file:${o.file_id}`}>
          {words}
        </Link>
      );
    }
  }
}

function Edit({ fact, onClose }: { fact: ProfileFact | null; onClose: () => void }) {
  const save = useAction("profile.correct", { onSuccess: onClose });
  const [text, setText] = useState(fact?.text ?? "");
  const [kind, setKind] = useState<ProfileFact["kind"]>(fact?.kind ?? "skill");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate({ ...(fact && { id: fact.id }), kind, text });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={fact ? t("Put it right") : t("Something about you")}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="fact" busy={save.isPending} disabled={!text.trim()}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="fact" onSubmit={submit} className="flex flex-col gap-4">
        <Field label={t("What it is about")}>
          <Select
            label={t("What it is about")}
            value={kind}
            onChange={setKind}
            options={kindOrder.map((k) => ({ value: k, label: t(kinds[k]) }))}
          />
        </Field>
        <Field label={t("In one sentence")} error={save.error?.message}>
          <Textarea autoFocus rows={2} value={text} onChange={(e) => setText(e.target.value)} />
        </Field>
      </form>
    </Dialog>
  );
}
