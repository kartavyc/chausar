import { useCallback, useMemo, useState, useSyncExternalStore } from "react";
import { Pin, PinOff, SlidersHorizontal } from "lucide-react";
import { useCurrentServer, useOp, useWorkspace, type Provider } from "@/engine";
import type { ModelInfo } from "@/contracts";
import { locale, t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, IconButton, SearchField, Switch, toast } from "@/kit";
import { catalogue, visibleModels } from "./catalogue";

type Mark = "hide" | "pin";
type Rules = Map<string, Mark>;
const changed = new EventTarget();
function read(key: string | null) {
  try {
    return key && localStorage.getItem(key);
  } catch {
    return null;
  }
}
function parse(s: string | null): Rules {
  const entries: Rules = new Map();
  if (!s) return entries;
  try {
    const pairs: unknown = JSON.parse(s);
    if (Array.isArray(pairs))
      for (const entry of pairs) {
        if (!Array.isArray(entry)) continue;
        const [id, mark] = entry;
        if (typeof id === "string" && (mark === "hide" || mark === "pin")) entries.set(id, mark);
      }
  } catch {
    /* A truncated preference must never hide the provider's choices. */
  }
  return entries;
}

/** Only a presentation preference. Never send it with a choice, provider
 * configuration, agent definition, workspace export or assistant prompt. */
function useRules(provider?: string) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const person = useOp("people.me", {});
  const me = person.data;
  const device = me?.device_id ?? (me?.role === "owner" ? "owner" : null);
  const key =
    provider && device && !person.error
      ? "chausar.model-list.v1." + JSON.stringify([server.id, ws.id, device, provider])
      : null;
  const subscribe = useCallback(
    (refresh: () => void) => {
      const update = (e: StorageEvent) => {
        if (e.key == null || e.key === key) refresh();
      };
      window.addEventListener("storage", update);
      changed.addEventListener("changed", refresh);
      return () => {
        window.removeEventListener("storage", update);
        changed.removeEventListener("changed", refresh);
      };
    },
    [key],
  );
  const saved = useSyncExternalStore(
    subscribe,
    () => read(key),
    () => null,
  );
  const rules = useMemo(() => parse(saved), [saved]);
  function change(id?: string, mark?: Mark) {
    if (!key) return;
    try {
      const current = parse(localStorage.getItem(key));
      if (id === undefined) current.clear();
      else if (mark) current.set(id, mark);
      else current.delete(id);
      if (current.size) localStorage.setItem(key, JSON.stringify([...current]));
      else localStorage.removeItem(key);
      changed.dispatchEvent(new Event("changed"));
    } catch {
      toast(t("Could not save the model list on this device."));
    }
  }
  return { rules, change, ready: !!key, person };
}

export function useModelList(p: Provider | undefined, selected?: string | null) {
  const { rules } = useRules(p?.id);
  return p ? visibleModels(p, rules, selected) : [];
}

export function capabilities(m: ModelInfo) {
  const words: string[] = [];
  if (m.hosted?.cloud) words.push(t("Cloud model"));
  if (m.hosted?.priced) words.push(t("Server lists a price"));
  if (m.hosted?.loaded) words.push(t("Loaded"));
  if (!m.hosted && m.is_default) words.push(t("Provider default"));
  if (m.context_window)
    words.push(t("{n} tokens of context", { n: m.context_window.toLocaleString(locale()) }));
  if (m.max_output) words.push(t("Up to {n} tokens per reply", { n: m.max_output.toLocaleString(locale()) }));
  words.push(m.capabilities.images ? t("Reads images") : t("Image support not listed"));
  if (m.capabilities.files) words.push(t("Reads files"));
  if (m.capabilities.tools) words.push(t("Uses tools"));
  if (m.efforts && m.efforts.length > 1) words.push(t("{n} thinking levels", { n: m.efforts.length }));
  return words.join(" · ");
}

export function ModelList({ p, close }: { p: Provider; close: () => void }) {
  const workspace = useWorkspace();
  const [q, search] = useState("");
  const [limit, show] = useState(50);
  const [images, onlyImages] = useState(false);
  const { rules, change, ready, person } = useRules(p.id);
  const base = catalogue(p);
  const visible = base.filter((m) => m.is_default || rules.get(m.id) !== "hide").length;
  const models = base.filter(
    (m) =>
      (!images || m.capabilities.images) &&
      [m.id, m.name].some((s) => s.toLowerCase().includes(q.trim().toLowerCase())),
  );
  return (
    <Dialog
      open
      title={t("Models for {name}", { name: p.name })}
      about={t(
        "Pin or hide models for this account on this device in {workspace}. Reset clears these preferences only. Defaults and existing selections stay visible.",
        { workspace: workspace.name },
      )}
      onOpenChange={(next) => {
        if (!next) close();
      }}
      actions={
        <>
          <Button kind="ghost" disabled={!ready || !rules.size} onClick={() => change()}>
            {t("Reset model list")}
          </Button>
          <Button kind="primary" onClick={close}>
            {t("Done")}
          </Button>
        </>
      }
    >
      {p.account && (
        <p className="mb-2 text-sm wrap-anywhere">{t("Account · {account}", { account: p.account })}</p>
      )}
      {person.error && <ErrorNote error={person.error} onRetry={() => void person.refetch()} />}
      <SearchField
        value={q}
        onChange={(value) => {
          search(value);
          show(50);
        }}
        aria-label={t("Find a model by name or ID")}
        placeholder={t("Find a model by name or ID")}
      />
      <div className="mt-3 text-sm">
        <Checkbox
          label={t("Only models that read images")}
          checked={images}
          onChange={(value) => {
            onlyImages(value);
            show(50);
          }}
        />
      </div>
      {!models.length && (
        <p role="status" className="py-5 text-sm text-fg2">
          {!base.length
            ? t("{name} does not list its models.", { name: p.name })
            : t("No models match your search.")}
        </p>
      )}
      <ul className="mt-2 divide-y divide-line">
        {models.slice(0, limit).map((m) => {
          const pinned = rules.get(m.id) === "pin";
          const hidden = !m.is_default && rules.get(m.id) === "hide";
          const details = capabilities(m);
          return (
            <li key={m.id} className="flex items-center gap-2 py-3">
              <div className="min-w-0 grow space-y-1 wrap-anywhere">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-medium">{m.name || m.id}</span>
                  {pinned && <span className="text-xs font-medium text-accent-text">{t("Pinned")}</span>}
                  {hidden && <span className="text-xs text-mute">{t("Hidden")}</span>}
                </div>
                {m.name && m.name !== m.id && <p className="text-xs text-fg2 select-text">{m.id}</p>}
                {m.description && <p className="text-sm text-fg2">{m.description}</p>}
                {details && <p className="text-xs text-mute">{details}</p>}
              </div>
              <IconButton
                icon={pinned ? PinOff : Pin}
                disabled={!ready}
                label={pinned ? t("Unpin {model}", { model: m.id }) : t("Pin {model}", { model: m.id })}
                onClick={() => change(m.id, pinned ? undefined : "pin")}
              />
              <div className="shrink-0 [&_label]:sr-only">
                <Switch
                  checked={!hidden}
                  disabled={!ready || !!m.is_default || (!hidden && visible <= 1)}
                  label={t("Show {model}", { model: m.id })}
                  onChange={(on) => change(m.id, on ? undefined : "hide")}
                />
              </div>
            </li>
          );
        })}
      </ul>
      {models.length > limit && <Button onClick={() => show(limit + 50)}>{t("Show more models")}</Button>}
    </Dialog>
  );
}

export function ArrangeModels({ p, inline = false }: { p: Provider; inline?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={inline ? "flex" : "flex pt-7"}>
      <IconButton
        icon={SlidersHorizontal}
        label={t("Organise models for {name}", { name: p.name })}
        onClick={() => setOpen(true)}
      />
      {open && <ModelList key={p.id} p={p} close={() => setOpen(false)} />}
    </div>
  );
}
