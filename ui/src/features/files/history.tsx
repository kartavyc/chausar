import { History } from "lucide-react";
import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  Facts,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Row,
  Section,
  Time,
  bytes,
  confirm,
  date,
  toast,
} from "@/kit";
import { X } from "lucide-react";

const where = (path: string) => (path ? path : t("All files"));

/** Earlier states of folders, kept on request: look, compare with now, bring back. */
export function EarlierStates({
  folder,
  openId,
  open,
}: {
  folder: string;
  openId: string | null;
  open: (id: string) => void;
}) {
  const list = useOp("files.snapshots", {}, { topics: ["files", "file_snapshots"] });
  const [keeping, setKeeping] = useState(false);
  return (
    <Section
      title={t("Earlier states")}
      aside={
        <Button size="sm" onClick={() => setKeeping(true)}>
          {folder ? t("Keep {folder} as it is now", { folder }) : t("Keep everything as it is now")}
        </Button>
      }
    >
      <Load
        query={list}
        empty={
          <Empty icon={History} title={t("Nothing kept yet")}>
            {t("Keep a folder as it is now, and you can see what changed later and put it back.")}
          </Empty>
        }
      >
        {(all) => (
          <List>
            {all.map((s) => (
              <Row
                key={s.id}
                title={s.label}
                sub={`${where(s.path)} · ${tn(s.files, "1 file", "{n} files")} · ${bytes(s.bytes)}`}
                selected={s.id === openId}
                onOpen={() => open(s.id)}
                meta={<Time at={s.created_at} />}
              />
            ))}
          </List>
        )}
      </Load>
      {keeping && <Keep folder={folder} close={() => setKeeping(false)} />}
    </Section>
  );
}

function Keep({ folder, close }: { folder: string; close: () => void }) {
  const [label, setLabel] = useState("");
  const keep = useAction("files.snapshot", {
    onSuccess: () => {
      toast(t("Kept as it is now"));
      close();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={folder ? t("Keep {folder} as it is now", { folder }) : t("Keep everything as it is now")}
      about={t("Nothing is copied twice, so this takes very little space.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="keep" busy={keep.isPending}>
            {t("Keep it")}
          </Button>
        </>
      }
    >
      <form
        id="keep"
        onSubmit={(e) => {
          e.preventDefault();
          keep.mutate({ path: folder || null, label: label.trim() || null });
        }}
      >
        <Field label={t("A name to find it by")} optional error={keep.error?.message}>
          <Input autoFocus value={label} onChange={(e) => setLabel(e.target.value)} />
        </Field>
      </form>
    </Dialog>
  );
}

const words = {
  added: () => t("Added since"),
  changed: () => t("Changed since"),
  removed: () => t("Removed since"),
} as const;
const outcome = {
  added: () => t("Goes to the trash if you put it back"),
  changed: () => t("Goes back to the earlier content"),
  removed: () => t("Comes back"),
} as const;

/** One kept state next to the folder as it is now, and the way back. */
export function StateView({ id, close }: { id: string; close: () => void }) {
  const cmp = useOp("files.snapshot_compare", { id }, { topics: ["files", "file_snapshots"] });
  const back = useAction("files.snapshot_restore", {
    onSuccess: (r) =>
      toast(
        t("Put back: {restored} files written, {trashed} moved to the trash", {
          restored: r.restored,
          trashed: r.trashed,
        }),
      ),
  });
  return (
    <Load query={cmp}>
      {(c) => (
        <div className="flex flex-col">
          <header className="flex items-center gap-1 border-b border-line px-4 py-2">
            <div className="min-w-0 flex-1">
              <h2 className="truncate font-semibold">{c.snapshot.label}</h2>
              <p className="truncate text-sm text-mute">
                {where(c.snapshot.path)} · <Time at={c.snapshot.created_at} />
              </p>
            </div>
            <IconButton icon={X} label={t("Close")} onClick={close} />
          </header>
          <div className="flex flex-col gap-4 p-4">
            <p>
              {c.changes.length
                ? tn(c.changes.length, "1 file differs from now", "{n} files differ from now")
                : t("Nothing differs from now.")}
            </p>
            {c.changes.length > 0 && (
              <List>
                {c.changes.map((x) => (
                  <Row
                    key={x.path}
                    title={x.path}
                    sub={`${words[x.change]()}: ${outcome[x.change]()}`}
                    meta={<span className="nums">{x.size_now != null ? bytes(x.size_now) : ""}</span>}
                  />
                ))}
              </List>
            )}
            <Facts
              className="text-sm"
              rows={[
                [t("Unchanged"), c.unchanged ? tn(c.unchanged, "1 file", "{n} files") : null],
                [t("Kept on"), date(c.snapshot.created_at)],
              ]}
            />
            <div>
              <Button
                kind="primary"
                busy={back.isPending}
                why={c.changes.length ? null : t("It is already the same")}
                onClick={async () => {
                  if (
                    await confirm({
                      title: t("Put {folder} back as it was?", { folder: where(c.snapshot.path) }),
                      about: t(
                        "Files now are kept in their history and files added since go to the trash. Nothing is deleted for good.",
                      ),
                      action: t("Put it back"),
                    })
                  )
                    back.mutate({ id });
                }}
              >
                {t("Put the folder back")}
              </Button>
            </div>
          </div>
        </div>
      )}
    </Load>
  );
}
