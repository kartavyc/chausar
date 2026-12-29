import type { GenKind, GenerationProvider } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import type { InputField } from "../workflows/tool-input-shape";
import { decision } from "./orders";
import { defaultProvider, later, mediaKind, mediaKinds } from "./request";

export const makesMedia = (tool: string) => tool === "content.generate" || tool === "content.generate_quote";

export function kindLabel(kind: GenKind) {
  return t({ image: "Picture", video: "Video", voice: "Voiceover", "3d": "3D model" }[kind]);
}

type Input = Record<string, unknown>;

// Only the service can be chosen for a generation. Its connector is not an account ID.
function service(input: Input, providers: GenerationProvider[] | undefined, quote: boolean) {
  const kind = mediaKind(input.kind);
  const current = providers?.find((p) => p.id === input.provider);
  const automatic = kind && (!quote || kind === "voice") ? defaultProvider(kind, providers ?? []) : undefined;
  const omitted = !kind
    ? t("Automatic choice")
    : kind === "voice"
      ? t("This computer")
      : quote
        ? t("Choose a service")
        : t("First connected service");
  const suitable = providers?.filter((p) => !kind || p.kinds.includes(kind)) ?? [];
  let about: string | undefined;
  if (!providers) about = t("The list of services is unavailable. Your choice is unchanged.");
  else if (later(input.provider)) about = t("The workflow supplies this choice.");
  else if (current && kind && !current.kinds.includes(kind))
    about = t("Choose a service that can make this type of media.");
  else if (input.provider != null && !current)
    about = t("This saved service is unavailable. Choose another or clear the field.");
  else if (input.provider == null && !kind)
    about = later(input.kind) ? t("The workflow supplies the media type.") : t("Choose what to make first.");
  else if (!quote && input.provider == null && !automatic)
    about = t("Connect a service in Connections or choose one to check its price.");
  else if (!quote && (current ?? automatic)?.connected === false)
    about = (current ?? automatic)?.connector
      ? t("You can check the price now. Connect this service in Connections before running the step.")
      : t("The built-in voice is unavailable on this computer.");
  else if (automatic && input.provider == null && kind !== "voice")
    about = t("Currently {service}. The first connected service may change.", {
      service: said(automatic.title),
    });
  return {
    label: t("Media service"),
    about,
    omitted,
    unlisted: current ? said(current.title) : t("Saved service unavailable"),
    options: suitable
      .toSorted((a, b) => Number(b.connected) - Number(a.connected))
      .map((p) => ({
        value: p.id,
        label: said(p.title),
        hint: p.connected ? (p.paid ? t("Connected · paid service") : t("Free")) : t("Not connected"),
      })),
  };
}

export function mediaField(
  tool: string,
  field: InputField,
  input: Input,
  providers?: GenerationProvider[],
): InputField {
  const captions = tool === "content.transcribe";
  if (!captions && !makesMedia(tool)) return field;
  const quote = tool === "content.generate_quote";
  const describe = (label: string, about?: string) => ({ ...field, label, about });
  if (field.name === "confirm_cost") {
    const mode = decision(input);
    const local = captions
      ? input.engine === undefined || input.engine === "local"
      : input.provider === "system_speech" || (input.provider == null && input.kind === "voice");
    return {
      ...describe(
        t("Confirm cost"),
        quote
          ? t("A price check never places an order.")
          : local
            ? t("This choice only applies to paid services. Work on this computer is free.")
            : mode === "later"
              ? t("The workflow decides whether to request a paid order when this step runs.")
              : t(
                  "Choose Yes to let a live run request a paid order under your spending permissions. Choose No to check the price only.",
                ),
      ),
      omitted: local ? t("No") : t("Check the price only"),
      unlisted: mode === "approval" ? t("Yes") : mode === "quote" ? t("No") : undefined,
    };
  }
  if (captions) {
    switch (field.name) {
      case "engine":
        return {
          ...describe(
            t("Create captions with"),
            t("If you choose OpenAI, it receives the recording and charges by its length."),
          ),
          omitted: t("This computer (free)"),
          options: [
            { value: "local", label: t("This computer") },
            { value: "openai", label: t("OpenAI (paid)") },
          ],
        };
      case "asset_id":
        return describe(t("Audio or video"), t("Insert the file reference from an earlier step."));
      case "project_id":
        return describe(t("Video project"));
      case "language":
        return describe(
          t("Language"),
          t("Leave blank to detect the language, or enter en for English or hi for Hindi."),
        );
      case "seconds":
        return describe(t("Length in seconds"), t("The recording supplies the length when available."));
      default:
        return field;
    }
  }
  const kind = mediaKind(input.kind);
  const chosen =
    input.provider == null && kind && (!quote || kind === "voice")
      ? defaultProvider(kind, providers ?? [])
      : providers?.find((p) => p.id === input.provider);
  const settings = chosen?.options?.find((o) => o.kind === kind);
  switch (field.name) {
    case "kind":
      return {
        ...describe(t("What to make")),
        options: mediaKinds.map((value) => ({ value, label: kindLabel(value) })),
      };
    case "prompt":
      return describe(input.kind === "voice" ? t("The words to say") : t("Describe what to make"));
    case "provider":
      return { ...field, ...service(input, providers, quote) };
    case "refs":
      return describe(t("Reference files"), t("Use files from the library or an earlier step."));
    case "model":
      return {
        ...describe(
          t("Model name"),
          settings?.needs_model ? t("Enter a model offered by this service.") : undefined,
        ),
        required: field.required || !!settings?.needs_model,
      };
    case "aspect":
      return {
        ...describe(t("Picture or video shape")),
        options: settings?.aspects.length
          ? settings.aspects.map((value) => ({ value, label: value }))
          : undefined,
      };
    case "seconds":
      return {
        ...describe(t("Video length in seconds")),
        options: settings?.seconds.length
          ? settings.seconds.map((value) => ({ value, label: String(value) }))
          : undefined,
      };
    case "voice":
      return { ...describe(t("Voice")), required: field.required || !!settings?.needs_voice };
    case "count":
      return describe(t("How many pictures"), t("The default is one picture."));
    case "name":
      return describe(t("Name in the library"));
    case "expected_quote":
      return describe(t("Previously reviewed price"), t("A different price needs a new decision."));
    case "order_key":
      return describe(t("Order reference"), t("Reuse only when retrying the same paid order."));
    default:
      return field;
  }
}
