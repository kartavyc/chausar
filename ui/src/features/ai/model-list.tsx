import { useCallback, useMemo, useState, useSyncExternalStore } from "react";
import { Eye, EyeOff, Pin, PinOff, SlidersHorizontal } from "lucide-react";
import { useCurrentServer, useOp, useWorkspace, type Provider } from "@/engine";
import type { ModelInfo } from "@/contracts";
import { locale, t } from "@/i18n";
import { Button, Dialog, IconButton, SearchField, toast } from "@/kit";
import { openRouterRoute } from "./openrouter-speed";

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
  const me = useOp("people.me", {}).data;
  const device = me?.device_id ?? (me?.role === "owner" ? "owner" : null);
  const key =
    provider && device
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
  return { rules, change, ready: !!key };
}

function canHide(m: ModelInfo, models: ModelInfo[], rules: Rules) {
  return (
    !m.is_default &&
    models.some((other) => other.id !== m.id && (other.is_default || rules.get(other.id) !== "hide"))
  );
}

export function useModelList(p: Provider | undefined, selected?: string | null) {
  const { rules } = useRules(p?.id);
  const models = p?.models.filter((m) => m.id === selected || !openRouterRoute(p, m.id)) ?? [];
  const shown = models.filter((m) => m.is_default || m.id === selected || rules.get(m.id) !== "hide");
  // Keep a way out when the provider retires the last visible model.
  return (shown.length ? shown : models).toSorted(
    (a, b) => Number(rules.get(b.id) === "pin") - Number(rules.get(a.id) === "pin"),
  );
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
  if (m.capabilities.images) words.push(t("Reads images"));
  if (m.capabilities.files) words.push(t("Reads files"));
  if (m.capabilities.tools) words.push(t("Uses tools"));
  if (m.efforts && m.efforts.length > 1) words.push(t("{n} thinking levels", { n: m.efforts.length }));
  return words.join(" · ");
}

export function ModelList({ p, close }: { p: Provider; close: () => void }) {
  const [q, search] = useState("");
  const [limit, show] = useState(50);
  const { rules, change, ready } = useRules(p.id);
  const usual = openRouterRoute(p, p.models.find((m) => m.is_default)?.id);
  const base = p.models
    .filter((m) => !openRouterRoute(p, m.id))
    .map((m) => (m.id === usual ? { ...m, is_default: true } : m));
  const models = base.filter((m) =>
    [m.id, m.name].some((s) => s.toLowerCase().includes(q.trim().toLowerCase())),
  );
  return (
    <Dialog
      open
      title={t("Models for {name}", { name: p.name })}
      about={t(
        "Pin models to the top or hide them from new choices in this workspace on this device. Existing selections and defaults stay visible.",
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
      <SearchField
        value={q}
        onChange={(value) => {
          search(value);
          show(50);
        }}
        aria-label={t("Find a model by name or ID")}
        placeholder={t("Find a model by name or ID")}
      />
      {models.length === 0 && <p className="py-5 text-sm text-fg2">{t("No models match your search.")}</p>}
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
              <IconButton
                icon={hidden ? Eye : EyeOff}
                disabled={!ready || (!hidden && !canHide(m, base, rules))}
                label={hidden ? t("Show {model}", { model: m.id }) : t("Hide {model}", { model: m.id })}
                onClick={() => change(m.id, hidden ? undefined : "hide")}
              />
            </li>
          );
        })}
      </ul>
      {models.length > limit && <Button onClick={() => show(limit + 50)}>{t("Show more models")}</Button>}
    </Dialog>
  );
}

export function ArrangeModels({ p }: { p: Provider }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="flex items-end">
      <IconButton
        icon={SlidersHorizontal}
        label={t("Organise models for {name}", { name: p.name })}
        onClick={() => setOpen(true)}
      />
      {open && <ModelList key={p.id} p={p} close={() => setOpen(false)} />}
    </div>
  );
}
