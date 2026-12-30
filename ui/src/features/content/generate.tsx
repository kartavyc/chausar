import { SpokenText } from "@/features/chat/spoken-text";
/**
 * Make a picture, video, voiceover or 3D model with an AI provider. The price comes first: nothing is
 * sent until the owner has seen it and agreed. Providers are connected in Connections; only the
 * ones that are connected are offered here.
 */
import { useLayoutEffect, useRef, useState } from "react";
import type { GenKind, GenerateInput, Generation, GenerationProvider, Quote } from "@/contracts";
import { useAction, useOp, useHas, useCall, asError, EngineError } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Input, Segmented, Select, money, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay, useOwner } from "@/shell/role";
import { Pick, Thumb, TOPICS } from "./common";
import { needsReview } from "./media-approval";
import { openOrders, OrderLimits, OrderWarning } from "./order-limits";

const KIND: Record<GenKind, string> = {
  image: "Picture",
  video: "Video",
  voice: "Voiceover",
  "3d": "3D model",
};

export function MakeWithAi() {
  const may = useMay("content.generate");
  const [open, setOpen] = useState(false);
  if (!may) return null;
  return (
    <>
      <Button kind="primary" onClick={() => setOpen(true)}>
        {t("Make with AI")}
      </Button>
      {open && <Form onClose={() => setOpen(false)} />}
    </>
  );
}

/** The price in words: a figure, free, or why there is none. */
export function Price({ q }: { q: Quote }) {
  if (!q.paid) return <span>{t("Free. It is made on this computer.")}</span>;
  if (!q.amount) return <span>{t("The price is not known before it is made.")}</span>;
  return (
    <span>
      {q.estimate
        ? t("About {amount}, from the published price list", { amount: money(q.amount, { exact: true }) })
        : money(q.amount, { exact: true })}
    </span>
  );
}

/** Reuse the original request, never the receipt or the decision to spend. */
export function CopyGeneration({ id, assetId }: { id: string; assetId?: string }) {
  const supported = useHas("content.generation_draft");
  const owner = useOwner();
  const may = useMay("content.generate");
  const call = useCall();
  const [pending, setPending] = useState(false);
  const [copy, setCopy] = useState<GenerateInput>();
  if (!supported || !owner || !may) return null;
  async function open() {
    setPending(true);
    try {
      setCopy(await call("content.generation_draft", { id, asset_id: assetId }));
    } catch (error) {
      toast({ tone: "trouble", title: asError(error).message });
    } finally {
      setPending(false);
    }
  }
  return (
    <>
      <Button size="sm" busy={pending} onClick={() => void open()}>
        {assetId ? t("Make again") : t("Reuse settings")}
      </Button>
      {copy && <Form original={copy} onClose={() => setCopy(undefined)} />}
    </>
  );
}

/** Keep selected pictures visible in order even outside the first page or a search filter. */
function Reference({ id, remove }: { id: string; remove: () => void }) {
  const q = useOp("content.asset_get", { id }, { topics: TOPICS });
  const picture = q.data?.asset;
  return (
    <li className="flex min-w-0 items-center gap-2">
      {picture && <Thumb small asset={picture} />}
      <span className="min-w-0 flex-1 wrap-anywhere">
        {q.isPending ? t("Loading…") : picture?.state === "active" ? picture.name : t("Picture unavailable")}
      </span>
      <Button size="sm" kind="ghost" onClick={remove}>
        {t("Remove")}
      </Button>
    </li>
  );
}

export function Form({
  original,
  onClose,
  initialKind,
  initialPrompt,
  initialAspect,
  initialProvider,
  initialPicture,
  fixedKind,
  onMade,
}: {
  onClose: () => void;
  onMade?: (generation: Generation) => void;
  original?: GenerateInput;
  initialKind?: GenKind;
  initialPrompt?: string;
  initialAspect?: string;
  initialProvider?: string;
  initialPicture?: string;
  fixedKind?: GenKind;
}) {
  const providers = useOp("content.providers", {}, { topics: [...TOPICS, "connections"] });
  const [kind, setKind] = useState<GenKind>(fixedKind ?? original?.kind ?? initialKind ?? "image");
  const [prompt, setPrompt] = useState(original?.prompt ?? initialPrompt ?? "");
  const [provider, setProvider] = useState(original?.provider ?? initialProvider ?? "");
  const [aspect, setAspect] = useState(original ? (original.aspect ?? "") : (initialAspect ?? "1:1"));
  const [seconds, setSeconds] = useState(String(original?.seconds ?? 5));
  const [count, setCount] = useState(String(original?.count ?? 1));
  const [models, setModels] = useState<Record<string, string>>(
    original?.model ? { [[original.provider, kind].join("/")]: original.model } : {},
  );
  const [voice, setVoice] = useState(original?.voice ?? "");
  const [refs, setRefs] = useState<string[]>(original?.refs ?? (initialPicture ? [initialPicture] : []));
  const [priced, setPriced] = useState<{
    request: string;
    quote: Quote;
    key?: string;
    changed?: boolean;
  } | null>(null);
  const usable = (providers.data ?? []).filter((p) => p.kinds.includes(kind) && p.connected);
  const other = (providers.data ?? []).filter((p) => p.kinds.includes(kind) && !p.connected);
  const chosen = provider ? usable.find((p) => p.id === provider) : usable[0];
  const same = original && original.provider === chosen?.id;
  const options = chosen?.options?.find((o) => o.kind === kind);
  const key = [chosen?.id, kind].join("/");
  const model = models[key]?.trim();
  const standard = options?.aspects ?? [];
  const shapes =
    same && standard.length && !standard.includes(original.aspect ?? "")
      ? [original.aspect ?? "", ...standard]
      : standard;
  const needsPhoto = options?.needs_photo && (!model || model.endsWith("/image-to-video"));
  const shape = shapes.includes(aspect)
    ? aspect
    : (shapes.find((a) => a === (["9:16", "4:5"].includes(aspect) ? "2:3" : "3:2")) ?? shapes[0]);
  const missing = !prompt.trim()
    ? t("Say what to make first")
    : !options && chosen?.paid
      ? t("Update the connected Chausar server to see supported options.")
      : options?.needs_model && !model
        ? t("Enter a model name first")
        : options?.needs_voice && !voice.trim()
          ? t("Enter a voice ID first")
          : needsPhoto && !refs.length
            ? t("Choose a starting picture first")
            : options?.single_reference && refs.length > 1
              ? t("Choose only one picture for this provider")
              : false;
  const input: GenerateInput = {
    kind,
    prompt: original && original.prompt === prompt ? prompt : prompt.trim(),
    name: original?.name,
    provider: chosen?.id ?? null,
    aspect: shape || null,
    model: model || null,
    voice: options?.needs_voice || (same && original.voice) ? voice.trim() || null : null,
    seconds: kind === "video" ? Number(seconds) : null,
    count: kind === "image" ? (options?.max_count === 1 ? 1 : Number(count)) : null,
    refs: kind === "voice" ? [] : refs,
  };
  // A delayed response for another prompt or a disconnected provider cannot authorise the new one.
  const quote = priced?.request === JSON.stringify(input) ? priced.quote : null;
  const hasSpend = useHas("content.spend");
  const spending = useOp(
    "content.spend",
    {},
    {
      enabled: hasSpend && !!quote?.paid,
      topics: ["content", "content_generations", "policies"],
    },
  );
  // The confirm button stays visible even when the form scrolls. Bring its exact
  // estimate into view too, especially on a phone or after selecting photos.
  const cost = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (quote) cost.current?.scrollIntoView({ block: "nearest" });
  }, [quote]);
  const ask = useAction("content.generate_quote", {
    quiet: true,
    onSuccess: (quote, request) =>
      setPriced({
        request: JSON.stringify(request),
        quote,
        key: quote.paid ? crypto.randomUUID() : undefined,
      }),
  });
  const make = useAction("content.generate", {
    quiet: true,
    onSuccess: (r, submitted) => {
      if (r.needs_confirmation) {
        // The price changed since it was shown; show the new one and ask again.
        setPriced({
          request: JSON.stringify({
            ...submitted,
            confirm_cost: undefined,
            expected_quote: undefined,
            order_key: undefined,
          }),
          key: priced?.key ?? crypto.randomUUID(),
          quote: r.quote,
          changed: true,
        });
        return;
      }
      if (!r.generation?.id || r.generation.kind !== submitted.kind)
        throw new EngineError({ code: "unavailable", message: t("The generation could not be found.") });
      toast({
        title:
          r.generation.state === "queued"
            ? t("It is being made. It goes to the library when done.")
            : t("This order is already in Generations. Check its status there."),
        tone: "done",
      });
      onClose();
      onMade?.(r.generation);
    },
  });
  // Any change to what is asked for needs a new price.
  const change =
    <T,>(f: (v: T) => void) =>
    (v: T) => {
      f(v);
      setPriced(null);
    };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Make with AI")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          {!chosen ? null : quote ? (
            <Button
              kind="primary"
              busy={make.isPending}
              why={missing}
              disabled={quote.paid && hasSpend && (spending.isPending || !!spending.error)}
              onClick={() => {
                const order = {
                  ...input,
                  confirm_cost: true,
                  expected_quote: quote,
                  ...(quote.paid && openOrders(spending.data) && { order_key: priced?.key }),
                };
                make.mutate(order);
              }}
            >
              {quote.paid && quote.amount
                ? t("Make it for about {amount}", { amount: money(quote.amount, { exact: true }) })
                : quote.paid
                  ? t("Agree and make it")
                  : t("Make it")}
            </Button>
          ) : (
            <Button kind="primary" busy={ask.isPending} why={missing} onClick={() => ask.mutate(input)}>
              {t("See the price")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {initialPicture ? (
          <p className="rounded-lg bg-inner p-3 text-sm">
            {t("AI variation")} ·{" "}
            {t("The selected provider gets the pictures and instructions only after you approve the price.")}
          </p>
        ) : original ? (
          <div className="rounded-lg border border-line bg-inner p-3 text-sm">
            <p className="font-medium wrap-anywhere">
              {t("Original")} · {t(KIND[kind])} · {original.model}
            </p>
            <p className="text-fg2">
              {t("Edit a copy. The original stays in your library. Check the new price before you decide.")}
            </p>
          </div>
        ) : !fixedKind ? (
          <Segmented
            label={t("What to make")}
            value={kind}
            onChange={change((v: string) => {
              setKind(v as GenKind);
              if (!chosen?.kinds.includes(v as GenKind)) setProvider("");
            })}
            options={(Object.keys(KIND) as GenKind[]).map((k) => ({ value: k, label: t(KIND[k]) }))}
          />
        ) : null}
        {providers.error ? (
          <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
        ) : providers.isPending ? (
          <p role="status">{t("Checking connections")}</p>
        ) : chosen ? (
          <>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field label={t("Made by")} hint={said(chosen.cost_note)}>
                <Select
                  value={chosen.id}
                  onChange={change((p: string) => {
                    setProvider(p);
                    if (kind === "voice") setVoice(p === original?.provider ? (original.voice ?? "") : "");
                  })}
                  options={usable.map((p) => ({ value: p.id, label: said(p.title) }))}
                />
              </Field>
              {(options?.needs_model || (same && chosen.id !== "system_speech")) && (
                <Field
                  label={t("Model name")}
                  hint={t("Use a model for this media type from the provider’s catalogue.")}
                >
                  <Input
                    value={models[key] ?? ""}
                    onChange={(e) => change(setModels)({ ...models, [key]: e.target.value })}
                  />
                </Field>
              )}
            </div>
            <Field label={kind === "voice" ? t("The words to say") : t("What to make")}>
              <SpokenText value={prompt} write={change(setPrompt)} />
            </Field>
            {(options?.needs_voice || (same && original.voice)) && (
              <Field label={options?.needs_voice ? t("ElevenLabs voice ID") : t("Voice")}>
                <Input value={voice} onChange={(e) => change(setVoice)(e.target.value)} />
              </Field>
            )}
            {shapes.length > 0 && (
              <div className="grid gap-4 sm:grid-cols-2">
                <Field
                  label={t("Shape")}
                  hint={
                    aspect && shape && aspect !== shape
                      ? t("This provider uses {shape} instead of {requested}.", { shape, requested: aspect })
                      : undefined
                  }
                >
                  <Select
                    value={"shape/" + shape}
                    onChange={change((v: string) => setAspect(v.slice("shape/".length)))}
                    options={shapes.map((value) => ({
                      value: "shape/" + value,
                      label: !value
                        ? t("Provider default")
                        : !standard.includes(value)
                          ? value
                          : value +
                            " · " +
                            (value === "1:1"
                              ? t("Square")
                              : value === "9:16"
                                ? t("Story or reel")
                                : value === "16:9" || value === "3:2"
                                  ? t("Wide")
                                  : t("Portrait post")),
                    }))}
                  />
                </Field>
                {options && options.max_count > 1 && (
                  <Field label={t("How many")}>
                    <Select
                      value={count}
                      onChange={change(setCount)}
                      options={Array.from({ length: options.max_count }, (_, n) => ({
                        value: String(n + 1),
                        label: String(n + 1),
                      }))}
                    />
                  </Field>
                )}
                {options && options.seconds.length > 0 && (
                  <Field label={t("Seconds")}>
                    <Select
                      value={seconds}
                      onChange={change(setSeconds)}
                      options={options.seconds.map((n) => ({ value: String(n), label: String(n) }))}
                    />
                  </Field>
                )}
              </div>
            )}
            {kind !== "voice" && (
              <>
                {refs.length > 0 && (
                  <ol
                    className="flex flex-col gap-1 rounded-lg border border-line p-2 text-sm"
                    aria-label={t("Selected pictures")}
                  >
                    {refs.map((id, index) => (
                      <Reference
                        key={id + "/" + index}
                        id={id}
                        remove={() => change(setRefs)(refs.filter((_, n) => n !== index))}
                      />
                    ))}
                  </ol>
                )}
                <Pick
                  label={needsPhoto ? t("Starting picture") : t("Pictures to start from")}
                  chosen={refs}
                  one={options?.single_reference}
                  onChange={change(setRefs)}
                />
              </>
            )}
            {missing && prompt.trim() && <p className="text-sm text-fg2">{missing}</p>}
          </>
        ) : (
          <>
            {provider && (
              <p className="text-sm wrap-anywhere">
                {t("{provider} is no longer connected. Choose where to make this.", {
                  provider: said(other.find((p) => p.id === provider)?.title ?? provider),
                })}
              </p>
            )}
            {usable.length > 0 && (
              <div className="flex flex-wrap gap-2">
                {usable.map((p) => (
                  <Button
                    key={p.id}
                    onClick={() => {
                      setProvider(p.id);
                      setVoice("");
                    }}
                  >
                    {said(p.title)}
                  </Button>
                ))}
              </div>
            )}
            <NotConnected
              alternative={usable.length > 0}
              providers={other}
              onConnect={(c) => {
                onClose();
                openPanel("connector", c);
              }}
            />
          </>
        )}
        {quote && (
          <div ref={cost} className="rounded-lg border border-line p-3 text-sm" role="status">
            <p className="font-medium">
              {priced?.changed && (
                <span className="block">{t("The quote changed. Check it before you confirm.")}</span>
              )}
              <Price q={quote} />
            </p>
            {quote.paid && (
              <p className="text-fg2 break-words">
                {quote.model} · {said(quote.basis)}
              </p>
            )}
            {quote.paid && (kind === "image" || kind === "video") && spending.data && (
              <>
                <OrderLimits report={spending.data} />
                <OrderWarning report={spending.data} count={input.count ?? 1} />
                <p className="text-fg2">
                  {t("The automated run limit does not apply to this direct order.")}
                </p>
              </>
            )}
            {quote.paid && !spending.error && needsReview(spending.data, kind) && (
              <p className="text-fg2">
                {t(
                  "Agents and workflows need your approval for this type of order. Your confirmation here covers this order only.",
                )}
              </p>
            )}
            {quote.paid && !quote.amount && (
              <p className="text-fg2">
                {t("If you agree, the provider can charge your account without an estimate.")}
              </p>
            )}
            {quote.paid && hasSpend && spending.error && (
              <ErrorNote error={spending.error} onRetry={() => void spending.refetch()} />
            )}
            {quote.paid && <p className="text-fg2">{t("Nothing is sent until you agree.")}</p>}
          </div>
        )}
        {ask.error && <ErrorNote error={ask.error} />}
        {make.error && <ErrorNote error={make.error} />}
      </div>
    </Dialog>
  );
}

/** Nothing that makes this kind is connected: what could be, what for and what it costs, and what works without. */
function NotConnected({
  alternative,
  providers,
  onConnect,
}: {
  alternative: boolean;
  providers: GenerationProvider[];
  onConnect: (connector: string) => void;
}) {
  return (
    <div className="flex flex-col gap-3 text-sm">
      {!alternative && <p>{t("Nothing that makes this is connected. Connect one to start.")}</p>}
      {providers.length > 0 && (
        <ul className="flex flex-col divide-y divide-line border-y border-line">
          {providers.map((p) => (
            <li key={p.id} className="flex items-center gap-3 py-2">
              <div className="min-w-0 flex-1">
                <p className="font-medium">{said(p.title)}</p>
                <p className="text-fg2">{said(p.enables)}</p>
                <p className="text-mute">{said(p.cost_note)}</p>
              </div>
              {p.connector && (
                <Button size="sm" onClick={() => onConnect(p.connector as string)}>
                  {t("Connect")}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      <p className="text-fg2">
        {t(
          "Without one you can still make designs from templates, change your own photos, put videos together from your pictures and clips, and make a voiceover on this computer for free.",
        )}
      </p>
    </div>
  );
}
