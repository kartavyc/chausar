import { Download, FileText, Plus, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Suppression, SuppressionImported, SuppressionPage } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Load,
  Row,
  SearchField,
  Segmented,
  Table,
  Textarea,
  Time,
  toast,
} from "@/kit";
import { Frame } from "./frame";
import { TOPICS, addressOf } from "./words";

const covers: Record<Suppression["covers"], string> = {
  address: "This address",
  domain: "Everyone at this domain",
  domain_and_subdomains: "This domain and everything under it",
};

/** Addresses nothing is ever sent to, from any account, by anyone. */
export default function DoNotContactScreen() {
  const [typed, setTyped] = useState("");
  const [search, setSearch] = useState("");
  const [removed, setRemoved] = useState(false);
  const [dialog, setDialog] = useState<"add" | "import" | Suppression | null>(null);
  useEffect(() => {
    const h = setTimeout(() => setSearch(typed.trim()), 200);
    return () => clearTimeout(h);
  }, [typed]);
  const q = useOp(
    "suppression.list",
    { search: search || undefined, removed, limit: 1000 },
    { topics: TOPICS, keep: true },
  );
  /** The list also returns what is still on it when taken-off entries are asked for. */
  const shown = (p: SuppressionPage) => (removed ? p.entries.filter((x) => x.removed_at) : p.entries);
  const exp = useAction("suppression.export", {
    onSuccess: (x) => {
      const url = URL.createObjectURL(new Blob([x.csv], { type: "text/csv" }));
      Object.assign(document.createElement("a"), { href: url, download: "do-not-contact.csv" }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  return (
    <Frame
      width="full"
      actions={
        <>
          <Button icon={Download} kind="ghost" busy={exp.isPending} onClick={() => exp.mutate({})}>
            {t("Export")}
          </Button>
          <Button icon={Upload} kind="ghost" onClick={() => setDialog("import")}>
            {t("Import")}
          </Button>
          <Button icon={Plus} kind="primary" onClick={() => setDialog("add")}>
            {t("Add")}
          </Button>
        </>
      }
      tools={
        <>
          <SearchField
            value={typed}
            onChange={setTyped}
            placeholder={t("Search addresses")}
            className="w-64 narrow:w-full"
          />
          <Segmented
            label={t("Show")}
            value={removed ? "removed" : "on"}
            onChange={(v) => setRemoved(v === "removed")}
            options={[
              { value: "on", label: t("On the list") },
              { value: "removed", label: t("Taken off") },
            ]}
          />
        </>
      }
    >
      <Load
        query={q}
        isEmpty={(p) => shown(p).length === 0 && !(p.forgotten && !removed)}
        empty={
          <Empty title={search ? t("No address matches") : t("Nobody is on this list")}>
            {search || removed
              ? undefined
              : t(
                  "Anyone who asks you to stop is added by itself. Nothing is sent to an address here, whoever asks.",
                )}
          </Empty>
        }
      >
        {(p) => (
          <>
            {shown(p).length === 0 && (
              <p className="text-sm text-mute">
                {search ? t("No address matches") : t("Nobody is on this list")}
              </p>
            )}
            {shown(p).length > 0 && (
              <Table
                label={t("Do not contact")}
                rows={shown(p)}
                id={(x) => x.id}
                className="max-h-[calc(100dvh-10rem)]"
                columns={[
                  {
                    id: "value",
                    title: t("Address"),
                    // Where the columns after this one are hidden, the reason is kept under the address.
                    cell: (x) => (
                      <>
                        {addressOf(x.value)}
                        <span className="hidden text-sm text-mute narrow:block wrap-anywhere">
                          {removed ? (x.removed_note ?? x.reason) : x.reason}
                        </span>
                      </>
                    ),
                    sort: (x) => x.value,
                  },
                  { id: "covers", title: t("Covers"), cell: (x) => t(covers[x.covers]), hide: "medium" },
                  {
                    id: "why",
                    title: t("Why"),
                    cell: (x) => (removed ? (x.removed_note ?? x.reason) : x.reason),
                    hide: "narrow",
                  },
                  {
                    id: "when",
                    title: removed ? t("Taken off") : t("Added"),
                    width: "10rem",
                    cell: (x) => <Time at={removed && x.removed_at ? x.removed_at : x.created_at} />,
                    sort: (x) => (removed && x.removed_at ? x.removed_at : x.created_at),
                    hide: "narrow",
                  },
                  ...(removed
                    ? []
                    : [
                        {
                          id: "off",
                          title: "",
                          width: "7rem",
                          cell: (x: Suppression) => (
                            <Button size="sm" kind="ghost" onClick={() => setDialog(x)}>
                              {t("Take off")}
                            </Button>
                          ),
                        },
                      ]),
                ]}
              />
            )}
            {!removed && !!p.forgotten && (
              <p className="mt-3 text-sm text-mute">
                {tn(
                  p.forgotten,
                  "1 address of someone who asked to be forgotten is never contacted either. It is no longer kept, so it cannot be shown.",
                  "{n} addresses of people who asked to be forgotten are never contacted either. They are no longer kept, so they cannot be shown.",
                )}
              </p>
            )}
          </>
        )}
      </Load>
      {dialog === "add" && <Add onClose={() => setDialog(null)} />}
      {dialog === "import" && <Import onClose={() => setDialog(null)} />}
      {dialog && typeof dialog === "object" && <TakeOff entry={dialog} onClose={() => setDialog(null)} />}
    </Frame>
  );
}

function Add({ onClose }: { onClose: () => void }) {
  const [value, setValue] = useState("");
  const [reason, setReason] = useState("");
  const add = useAction("suppression.add", {
    onSuccess: (r) => {
      toast({
        title: !r.entry
          ? t("They asked to be forgotten, so they are never contacted")
          : r.already
            ? t("{who} was already on the list", { who: addressOf(r.entry.value) })
            : t("{who} will not be contacted", { who: addressOf(r.entry.value) }),
        about: r.stopped ? tn(r.stopped, "1 sequence stopped", "{n} sequences stopped") : undefined,
        tone: "done",
      });
      onClose();
    },
  });
  const ready = value.trim() && reason.trim();
  const save = () => add.mutate({ value, reason });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Never contact")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" busy={add.isPending} why={!ready && t("Fill in both first.")} onClick={save}>
            {t("Add to the list")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field
          label={t("Address")}
          hint={t(
            "An email address, a phone number, or a domain such as example.com. Write @example.com to include everything under it.",
          )}
        >
          <Input autoFocus value={value} onChange={(e) => setValue(e.target.value)} />
        </Field>
        <Field label={t("Why")}>
          <Input value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}

function Import({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState("");
  const [done, setDone] = useState<SuppressionImported | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const add = useAction("suppression.import", { onSuccess: setDone });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Import addresses")}
      about={t(
        "Paste a list or a CSV file: one address on each line, with the reason after a comma if you have it.",
      )}
      actions={
        done ? (
          <Button kind="primary" onClick={onClose}>
            {t("Close")}
          </Button>
        ) : (
          <>
            <Button onClick={onClose}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              busy={add.isPending}
              why={!text.trim() && t("Paste the list first.")}
              onClick={() => add.mutate({ text })}
            >
              {t("Import")}
            </Button>
          </>
        )
      }
    >
      {done ? (
        <div className="flex flex-col gap-3">
          <p>
            {tn(done.added, "1 address added.", "{n} addresses added.")}{" "}
            {done.already > 0 && tn(done.already, "1 was there already.", "{n} were there already.")}
          </p>
          {done.unreadable.length > 0 && (
            <section>
              <h3 className="font-semibold">{t("These lines could not be read and were not added")}</h3>
              <List>
                {done.unreadable.map((u) => (
                  <Row key={u.line} stack title={u.value} sub={u.why} meta={t("line {n}", { n: u.line })} />
                ))}
              </List>
            </section>
          )}
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          <Textarea
            autoFocus
            rows={10}
            aria-label={t("Addresses")}
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
          <div>
            <Button icon={FileText} onClick={() => file.current?.click()}>
              {t("Choose a file")}
            </Button>
            <input
              ref={file}
              type="file"
              accept=".csv,.txt,text/csv,text/plain"
              hidden
              onChange={async (e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (f) setText(await f.text());
              }}
            />
          </div>
        </div>
      )}
    </Dialog>
  );
}

/** Taking someone off is the owner's decision, and the reason stays on record. */
function TakeOff({ entry, onClose }: { entry: Suppression; onClose: () => void }) {
  const [reason, setReason] = useState("");
  const off = useAction("suppression.remove", { onSuccess: onClose });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Take {who} off the list?", { who: addressOf(entry.value) })}
      about={t(
        "They are on it because: {why}. If they asked you to stop, messages stay blocked until they agree again themselves.",
        { why: entry.reason },
      )}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="danger"
            busy={off.isPending}
            why={!reason.trim() && t("Say why first.")}
            onClick={() => off.mutate({ id: entry.id, reason })}
          >
            {t("Take off the list")}
          </Button>
        </>
      }
    >
      <Field label={t("Why may they be contacted again?")}>
        <Input autoFocus value={reason} onChange={(e) => setReason(e.target.value)} />
      </Field>
    </Dialog>
  );
}
