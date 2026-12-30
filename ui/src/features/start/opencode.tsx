import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type RefObject, createContext, useContext, useId, useLayoutEffect, useRef, useState } from "react";
import { asError, EngineError, type Provider, useCall, useCurrentServer, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { useModelDefault } from "@/features/ai/default-review";
import { useMay } from "@/shell/role";
import { useProviderAccess } from "@/features/ai/access-review";
import { antigravityWarning, hermesWarning } from "@/features/ai/said";
import { Button, Dialog, ErrorNote, SearchField, store, useStore } from "@/kit";
import { OpenCodeGoKey } from "./opencode-key";

// ACP does not send pricing. OpenBot's pinned OpenCode conformance and recommendations confirm these Zen IDs.
// They are labels for entries from the installed program's list, never fallback models.
const zenFree = new Set(["opencode/big-pickle", "opencode/beam-free", "opencode/glm-5.3-flash-free"]);

export const isOpenCode = (p: Provider) => p.id === "opencode" && p.kind === "program" && !p.custom;

// Older engines test Hermes as soon as it connects. Only offer the new flow when
// the engine promises a prompt-free check in the warning the owner will review.
export const isHermes = (p: Provider) =>
  p.id === "hermes" && p.kind === "program" && !p.custom && p.before_connect === hermesWarning;

export const isAntigravity = (p: Provider) =>
  p.id === "antigravity" && p.kind === "program" && !p.custom && p.before_connect === antigravityWarning;

/** Only a single, real entry can identify the model that answered. */
export function listedModel(p: Provider, id?: string | null) {
  if (!id || id.trim() !== id) return undefined;
  const matches = p.models.filter((m) => m.id === id);
  return matches.length === 1 ? matches[0] : undefined;
}

function advertised(p: Provider) {
  if (
    (!isOpenCode(p) && !isHermes(p) && !isAntigravity(p)) ||
    !p.connected ||
    p.state === "not_installed" ||
    p.state === "needs_sign_in"
  ) {
    return [];
  }
  return [
    ...new Map(p.models.filter((m) => m.id.trim() && m.id !== "default").map((m) => [m.id, m])).values(),
  ];
}

export const offersAcpModels = (p: Provider) => advertised(p).length > 0;
export const offersZenFree = (p: Provider) =>
  isOpenCode(p) && advertised(p).some((m) => zenFree.has(m.id) && listedModel(p, m.id));

// Only first setup remembers a draft, scoped to this window, login, workspace
// and the host's revision of this connection. No account or permission is saved.
export const ModelSetup = createContext<
  { key?: string; row: RefObject<HTMLUListElement | null> } | undefined
>(undefined);

function useModelDraft(p: Provider, key?: string) {
  const storage = key && isOpenCode(p) && p.work_revision ? key + ".zen" : undefined;
  const [selected, select] = useState(() => {
    if (!storage) return "";
    try {
      const draft = JSON.parse(sessionStorage.getItem(storage) ?? "null");
      if (draft?.revision === p.work_revision && zenFree.has(draft.model) && listedModel(p, draft.model))
        return String(draft.model);
    } catch {
      // Session storage may be unavailable or from an older build.
    }
    return "";
  });
  function choose(model: string) {
    select(model);
    if (!storage) return;
    try {
      if (zenFree.has(model))
        sessionStorage.setItem(storage, JSON.stringify({ revision: p.work_revision, model }));
      else sessionStorage.removeItem(storage);
    } catch {
      // The current choice still works without storage.
    }
  }
  return [selected, choose] as const;
}

const choosing = store<Record<string, string>>(null, {});

function useScope() {
  const { url } = useCurrentServer();
  const { id } = useWorkspace();
  return JSON.stringify([url, id]);
}

export function useChoosingAcpModel() {
  const scope = useScope();
  return useStore(choosing, (all) => Boolean(all[scope]));
}

type ModelPicker = {
  p: Provider;
  close: () => void;
  /** Ask for its models again, after the person reviewed its access. */
  check: () => void;
  ready: (p: Provider) => void;
};

// A test can change the connection state and time of the last answer. A
// different account, disclosure or model list needs a new selection instead.
function catalogue(p: Provider) {
  return JSON.stringify([
    p.id,
    p.kind,
    p.custom,
    p.account,
    p.continuity?.account_revision,
    p.version,
    p.before_connect,
    p.note,
    p.models.map((m) => m.id),
  ]);
}

export function AcpModels(props: ModelPicker) {
  const scope = useScope();
  return <ModelDialog key={JSON.stringify([scope, catalogue(props.p)])} scope={scope} {...props} />;
}

function ModelDialog({ p, close, check, ready, scope }: ModelPicker & { scope: string }) {
  const name = useId();
  const call = useCall();
  const client = useQueryClient();
  const active = useRef<AbortController>(null);
  const setup = useContext(ModelSetup);
  const [selected, select] = useModelDraft(p, setup?.key);
  const [tested, rememberTest] = useState<{ model: string; provider: Provider }>();
  const [query, search] = useState("");
  const { guarded, review } = useModelDefault();
  const mayAllow = useMay("providers.allow_work") && !!p.work_revision && !!(p.note || p.before_connect);
  const access = useProviderAccess(p, mayAllow);
  const needsAccess = guarded && p.works_here === false;
  const proof =
    tested?.provider.work_revision === p.work_revision &&
    tested?.provider.backup_revision === p.backup_revision
      ? tested
      : undefined;
  const allow = needsAccess && proof?.model === selected;
  const listed = advertised(p);
  const filter = query.trim().toLowerCase();
  const models = filter
    ? listed.filter((m) => [m.id, m.name].some((text) => text.toLowerCase().includes(filter)))
    : listed;
  const found = models.some((m) => m.id === selected) && !!listedModel(p, selected);
  const hermes = isHermes(p);
  const antigravity = isAntigravity(p);
  const openCode = isOpenCode(p);
  // Keep an ambiguous ID visible for recovery, never label it as a usable option.
  const seen = new Set<string>();
  const unclear = new Set<string>();
  for (const { id } of p.models) {
    if (id.trim() !== id || seen.has(id)) unclear.add(id);
    seen.add(id);
  }
  const noKey = (m: Provider["models"][number]) => openCode && zenFree.has(m.id) && !unclear.has(m.id);
  const free = models.filter(noKey);
  const other = models.filter((m) => !noKey(m));
  useLayoutEffect(() => {
    const controller = new AbortController();
    active.current = controller;
    // A reply can arrive in providers.list before the explicit default has been saved.
    choosing.set((all) => ({ ...all, [scope]: name }));
    return () => {
      controller.abort();
      choosing.set((all) => (all[scope] === name ? { ...all, [scope]: "" } : all));
    };
  }, [scope, name, call]);
  const errorNote = useRef<HTMLDivElement>(null);
  const choose = useMutation({
    mutationFn: async (model: string) => {
      const signal = active.current?.signal;
      if (!signal || signal.aborted || !listedModel(p, model)) return;
      try {
        let verified = proof?.model === model ? proof : undefined;
        if (allow) {
          // Granting workspace access is a separate decision. Only offer to
          // save after the owner sees that the model can now be used here.
          const granted = await access.attempt(p, "allow", (_, signal) =>
            call("providers.allow_work", { id: p.id, allowed: true, reviewed: p.work_revision }, signal),
          );
          if (!granted) return;
          if (
            !granted.works_here ||
            !granted.backup_revision ||
            granted.answered_at !== p.answered_at ||
            catalogue(granted) !== catalogue(p)
          ) {
            throw new EngineError({
              code: "conflict",
              message: t("The list or your usual AI changed. Choose again."),
            });
          }
          rememberTest({ model, provider: granted });
          return;
        }
        const save = !needsAccess && (await review(p, signal));
        signal.throwIfAborted();
        if (!verified) {
          rememberTest(undefined);
          const result = await call("providers.test", { id: p.id, model }, signal);
          signal.throwIfAborted();
          if (
            !result.ok ||
            !result.provider.answered_at ||
            !result.provider.connected ||
            result.provider.state !== "ready"
          ) {
            throw new EngineError({ code: "unavailable", message: result.message ?? t("It did not answer") });
          }
          if (catalogue(result.provider) !== catalogue(p) || !listedModel(result.provider, model)) {
            throw new EngineError({
              code: "conflict",
              message: t("The account or model list changed. Choose a model and test it again."),
            });
          }
          verified = { model, provider: result.provider };
          rememberTest(verified);
        }
        if (!save) return;
        await save(verified.provider, model);
        if (!signal.aborted) {
          select("");
          ready({ ...verified.provider, default: true });
        }
      } finally {
        // A reply can change work_revision. Let the row see it before
        // re-enabling the action so a failed save does not suggest a new test.
        await Promise.all([
          client.invalidateQueries({ queryKey: ["providers.list"] }),
          client.invalidateQueries({ queryKey: ["providers.choices"] }),
        ]);
      }
    },
  });
  useLayoutEffect(() => {
    if (choose.error) errorNote.current?.focus();
  }, [choose.error]);
  const group = (label: string, entries: typeof models) =>
    entries.length > 0 && (
      <fieldset disabled={choose.isPending} className="flex min-w-0 flex-col gap-2">
        <legend className="mb-2 font-medium">{label}</legend>
        {entries.map((model) => (
          <label key={model.id} className="flex cursor-pointer items-start gap-2 text-sm wrap-anywhere">
            <input
              className="mt-1 shrink-0 accent-accent"
              type="radio"
              name={name}
              value={model.id}
              checked={selected === model.id}
              disabled={unclear.has(model.id)}
              onChange={() => {
                select(model.id);
                rememberTest(undefined);
                choose.reset();
              }}
            />
            <span className="min-w-0">
              {model.name || model.id}
              {model.name && model.name !== model.id && <span className="block text-mute">{model.id}</span>}
              {unclear.has(model.id) && (
                <span className="block text-fg2">{t("Unclear model ID. Check the list again.")}</span>
              )}
            </span>
          </label>
        ))}
      </fieldset>
    );
  return (
    <Dialog
      open
      title={t("Choose a model from {name}", { name: p.name })}
      // Discovery replaces its trigger with Choose a model. Read the current
      // control when the dialog closes, after the connection has settled.
      returnTo={
        setup && {
          get current() {
            return setup.row.current?.querySelector("button") ?? setup.row.current;
          },
        }
      }
      onOpenChange={(open) => !open && !choose.isPending && close()}
      actions={
        <>
          {choose.isPending ? (
            <p role="status" className="max-h-20 w-full overflow-y-auto text-sm text-fg2 wrap-anywhere">
              {access.pending || (needsAccess && tested?.model === selected)
                ? t("Review access")
                : tested?.model === selected
                  ? t("Saving {model} as your usual model…", { model: selected })
                  : t("Testing {model} with one short message…", { model: selected })}
            </p>
          ) : (
            proof?.model !== selected && (
              <p className="w-full text-sm text-mute">
                {antigravity
                  ? t(
                      "Testing sends one short message to Google and uses your plan’s allowance. It may stay in Antigravity history.",
                    )
                  : hermes
                    ? t(
                        "Testing sends one short message to the selected model. It may cost money and stay in Hermes history.",
                      )
                    : t(
                        "A test sends one short message to OpenCode. It may cost money and stay in your history.",
                      )}
              </p>
            )
          )}
          <Button onClick={close} disabled={choose.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={choose.isPending}
            className="h-auto! min-h-8 max-w-full py-1.5 whitespace-normal!"
            disabled={!found || (allow && !mayAllow)}
            onClick={() => choose.mutate(selected)}
          >
            {allow
              ? t("Review access")
              : proof?.model === selected
                ? t("Save as usual model")
                : needsAccess
                  ? t("Test it")
                  : t("Test and use by default")}
          </Button>
        </>
      }
    >
      <div className="flex min-w-0 flex-col gap-3 [&>button]:h-auto [&>button]:min-h-9 [&>button]:py-1.5 [&>button]:whitespace-normal">
        {(listed.length > 10 || query) && (
          <SearchField
            value={query}
            disabled={choose.isPending}
            aria-label={t("Find a model by name or ID")}
            placeholder={t("Find a model by name or ID")}
            onChange={(value) => {
              search(value);
              select("");
              rememberTest(undefined);
              choose.reset();
            }}
          />
        )}
        {!models.length && <p role="status">{t("No models match your search.")}</p>}
        {openCode && !filter && !offersZenFree(p) && (
          <p role="status" className="text-sm text-fg2">
            {t("No models marked “without a key” were found. Check again or choose another AI.")}
          </p>
        )}
        {group(t("OpenCode Zen without a key"), free)}
        {free.length > 0 && (
          <p className="text-sm text-mute">
            {t("These models can run without an API key. OpenCode Zen availability and prices can change.")}
          </p>
        )}
        {group(
          antigravity
            ? t("Models on your Google AI plan")
            : hermes
              ? t("Models listed by Hermes")
              : t("Other OpenCode models"),
          other,
        )}
        {openCode && other.length > 0 && (
          <p className="text-sm text-mute">{t("Other models may need a sign-in or incur charges.")}</p>
        )}

        {access.dialog}
        {allow ? (
          <p role="status">
            {t("The model answered. Review access for this business before saving it as your usual model.")}
          </p>
        ) : (
          p.works_here === false && (
            <p className="text-sm text-fg2">
              {t(
                "After the test, you can allow this program to work for this business. Access stays off until you agree.",
              )}
            </p>
          )
        )}
        {!openCode ? (
          <Button disabled={choose.isPending} onClick={check} aria-haspopup="dialog">
            {antigravity ? t("Check Antigravity models") : t("Check Hermes models")}
          </Button>
        ) : (
          <OpenCodeGoKey disabled={choose.isPending} onCheck={check} ready={ready} />
        )}
        {choose.error && (
          <div tabIndex={-1} ref={errorNote} className="text-sm wrap-anywhere">
            <ErrorNote error={asError(choose.error)} />
            {!allow &&
              (proof?.model === selected ? (
                <p>{t("The model answered. Save again here without sending another test.")}</p>
              ) : (
                openCode && (
                  <p>
                    {t("Check your usage before testing again. You can also cancel and choose another AI.")}
                  </p>
                )
              ))}
          </div>
        )}
      </div>
    </Dialog>
  );
}
