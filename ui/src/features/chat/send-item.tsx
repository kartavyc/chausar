import { useRef, useState } from "react";
import { Check, LayoutDashboard, MessagesSquare, SendHorizontal } from "lucide-react";
import type { DirectPeople, DirectTarget } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { identityColour } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Avatar, Button, Dialog, ErrorNote, Textarea, cx, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { display } from "./direct-name";

type Item = {
  target: DirectTarget;
  title: string;
  preview: string;
};

// One directory observer per conversation or dashboard, never one per row.
// Freeze the item when the menu is used, even if another edit arrives.
export function useSendItem() {
  const ws = useWorkspace();
  const has = useHasAll(["direct.share", "direct.resolve", "direct.people"]);
  const may = useMay("direct.share");
  const online = useStatus().state === "online";
  const [item, select] = useState<Item>();
  const enabled = has && may && ws.kind === "business" && ws.state === "active";
  const q = useOp(
    "direct.people",
    {},
    {
      enabled,
      topics: ["devices", "workspaces"],
      every: item ? 5000 : 60_000,
    },
  );
  const people = enabled && !q.error && online ? q.data : undefined;
  return {
    share: people?.peers.length ? select : undefined,
    dialog: item && enabled && (
      <SendItem key={ws.id} item={item} people={people} workspace={ws.name} close={() => select(undefined)} />
    ),
  };
}

function SendItem({
  item,
  people,
  workspace,
  close,
}: {
  item: Item;
  people?: DirectPeople;
  workspace: string;
  close: () => void;
}) {
  const call = useCall();
  const [choice, pick] = useState<{ me: string; peer: string; label: string }>();
  const [note, edit] = useState("");
  const [busy, set] = useState(false);
  const [fault, fail] = useState<ReturnType<typeof asError>>();
  const lock = useRef(false);
  const [key, renew] = useState(() => crypto.randomUUID());
  const peers = people?.peers ?? [];
  const recipient =
    choice &&
    choice.me === people?.me &&
    peers.find((p) => p.key === choice.peer && choice.label === display(p, peers));
  const message = item.target.kind === "message";
  const Icon = message ? MessagesSquare : LayoutDashboard;
  const fallback = message ? t("Shared a chat message") : t("Shared a dashboard page");
  function changed() {
    renew(crypto.randomUUID());
    fail(undefined);
  }
  async function send() {
    if (lock.current || !recipient || !choice) return;
    lock.current = true;
    set(true);
    fail(undefined);
    try {
      await call("direct.share", {
        pair: { me: choice.me, peer: choice.peer },
        client_id: key,
        text: note.trim() || fallback,
        target: item.target,
      });
      toast(t("Sent in direct messages"));
      close();
    } catch (e) {
      fail(asError(e));
    } finally {
      set(false);
      lock.current = false;
    }
  }
  return (
    <Dialog
      open
      title={t("Send to teammate")}
      about={t("Only someone who already has access to {name} can open this.", { name: workspace })}
      onOpenChange={(open) => {
        if (!open && !lock.current) close();
      }}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            icon={SendHorizontal}
            disabled={!recipient}
            busy={busy}
            onClick={() => void send()}
          >
            {t("Send link")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <section className="flex gap-3 rounded-xl border border-line bg-inner p-3">
          <Icon className="mt-1 shrink-0 text-accent-text" size={19} aria-hidden />
          <div className="min-w-0 space-y-1">
            <h3 className="line-clamp-2 text-sm font-medium wrap-anywhere">
              <bdi>{item.title}</bdi>
            </h3>
            {item.preview && (
              <p dir="auto" className="line-clamp-3 text-sm text-fg2 wrap-anywhere">
                {item.preview}
              </p>
            )}
            <p className="text-xs text-mute">
              {message
                ? t("The link stops working if the message changes. Its text stays in the chat.")
                : t("Figures stay live. The link stops working if the dashboard is edited.")}
            </p>
          </div>
        </section>
        <fieldset disabled={busy}>
          <legend className="mb-2 text-sm font-medium">{t("Choose a teammate")}</legend>
          <div className="grid max-h-48 gap-1 overflow-y-auto">
            {people &&
              peers.map((p) => {
                const label = display(p, peers);
                const selected = !!recipient && recipient.key === p.key;
                return (
                  <label
                    key={p.key}
                    className={cx(
                      "flex cursor-pointer items-center gap-2 rounded-xl border px-3 py-2 text-sm focus-within:ring-2 focus-within:ring-inset focus-within:ring-accent",
                      selected ? "border-accent bg-accent-soft" : "border-transparent hover:bg-hover",
                    )}
                  >
                    <input
                      type="radio"
                      name="recipient"
                      className="sr-only"
                      checked={selected}
                      aria-label={label}
                      onChange={() => {
                        pick({ me: people.me, peer: p.key, label });
                        changed();
                      }}
                    />
                    <Avatar size={30} color={identityColour(p.key)} name={label} />
                    <bdi className="min-w-0 flex-1 wrap-anywhere">{label}</bdi>
                    {selected && <Check size={17} className="text-accent-text" aria-hidden />}
                  </label>
                );
              })}
          </div>
          {(!peers.length || (choice && !recipient)) && (
            <p className="text-sm text-fg2" role="status">
              {t("The recipient is unavailable. Check workspace access and your connection.")}
            </p>
          )}
        </fieldset>
        <label className="block space-y-1.5 text-sm">
          <span>{t("Note for your teammate (optional)")}</span>
          <Textarea
            rows={2}
            maxRows={5}
            maxLength={2000}
            readOnly={busy}
            placeholder={fallback}
            value={note}
            onChange={(e) => {
              edit(e.target.value);
              changed();
            }}
          />
        </label>
        <p className="text-xs text-fg2">
          {t("Only the link and your note go to direct messages. No AI is involved.")}
        </p>
        {fault && <ErrorNote error={fault} />}
      </div>
    </Dialog>
  );
}
