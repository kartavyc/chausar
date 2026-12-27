import { useEffect, useState } from "react";
import type { Connection } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, cx, Dialog, List, Load, Row, SearchField, Select, StateIcon, type Tone } from "@/kit";
import { useOwner } from "@/shell/role";

/** Whose account this is, when it is one client's: said in words, and the owner's to change. */
export function Belongs({ x }: { x: Connection }) {
  const owner = useOwner();
  const [open, setOpen] = useState(false);
  const who = x.belongs_to?.title;
  return (
    <div className="flex flex-col gap-1 pb-2 text-sm text-fg2">
      {x.orphaned && (
        <Note tone="needs">{t("Its client was removed. It sends nothing until you say whose it is.")}</Note>
      )}
      {who && <p>{t("Belongs to {name}", { name: who })}</p>}
      {owner && (
        <div>
          <Button size="sm" onClick={() => setOpen(true)}>
            {who || x.orphaned ? t("Change whose it is") : t("Say whose it is")}
          </Button>
        </div>
      )}
      {open && <Choose x={x} onClose={() => setOpen(false)} />}
    </div>
  );
}

function Choose({ x, onClose }: { x: Connection; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  // Customers, the kinds an installed playbook calls its client, and any kind an account already
  // belongs to.
  const cards = useOp("connectors.list", {});
  const kinds = useOp("objects.types", {});
  const playbooks = useOp("playbooks.client_types", {}, { topics: ["playbooks"] });
  const named = new Map<string, string>();
  for (const k of (playbooks.data as { types?: { type: string; title: string }[] } | undefined)?.types ?? [])
    named.set(k.type, k.title);
  const used = new Set(["customer", ...named.keys()]);
  for (const c of cards.data?.connectors ?? [])
    for (const n of c.connections) if (n.belongs_to) used.add(n.belongs_to.type);
  if (x.belongs_to) used.add(x.belongs_to.type);
  const options = [...used].map((name) => ({
    value: name,
    label: kinds.data?.find((k) => k.name === name)?.title ?? named.get(name) ?? name,
  }));
  const [kind, setKind] = useState(x.belongs_to?.type ?? "customer");
  const [q, setQ] = useState("");
  useEffect(() => {
    const h = setTimeout(() => setQ(typed), 200);
    return () => clearTimeout(h);
  }, [typed]);
  const found = useOp(
    "objects.query",
    { type: kind, search: q || null, where: [], sort: [{ field: "title", dir: "asc" }], limit: 20 },
    { keep: true },
  );
  const save = useAction("connections.belongs", { onSuccess: onClose });
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("Whose account is it?")}>
      <div className="flex flex-col gap-4">
        <p className="text-fg2">
          {t(
            "An account that belongs to a client is never chosen on its own. A new message from it must be about that client. If the client is removed, it sends nothing until you say whose it is.",
          )}
        </p>
        {options.length > 1 && (
          <Select label={t("Kind of record")} value={kind} options={options} onChange={setKind} />
        )}
        <SearchField
          aria-label={t("Search records")}
          placeholder={t("Search records")}
          value={typed}
          onChange={setTyped}
        />
        <Load
          query={found}
          rows={3}
          empty={<p className="text-fg2">{t("Nothing found")}</p>}
          isEmpty={(v) => (v.rows ?? []).length === 0}
        >
          {(v) => (
            <List>
              {(v.rows ?? []).map((r) => (
                <Row
                  key={r.id}
                  title={r.title}
                  selected={x.belongs_to?.id === r.id}
                  onOpen={() => save.mutate({ id: x.id, to: { type: r.type, id: r.id } })}
                />
              ))}
            </List>
          )}
        </Load>
        <div className="flex gap-2">
          {(x.belongs_to || x.orphaned) && (
            <Button busy={save.isPending} onClick={() => save.mutate({ id: x.id, to: null })}>
              {t("Belongs to nobody")}
            </Button>
          )}
          <Button kind="ghost" onClick={onClose}>
            {t("Not now")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

/** A state in words that may run to several lines, as a phone needs. */
export function Note({ tone, children }: { tone: Tone; children: string }) {
  return (
    <p className={cx("flex items-start gap-1.5", tone === "needs" ? "text-wait-strong" : "text-fail")}>
      <StateIcon tone={tone} className="mt-0.5 shrink-0" />
      <span className="min-w-0">{children}</span>
    </p>
  );
}
