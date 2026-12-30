import { EngineError, type Provider, useCall, useOperations } from "@/engine";
import { t } from "@/i18n";
import { sameAi } from "./required";

// Older servers don't accept the optional transaction guard.
export function useDefaultGuard() {
  const schema = useOperations().data?.get("providers.set_default")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !!schema?.properties?.reviewed;
}

// A first answer can make an account eligible for its first revision. In
// that case compare the saved choice across the test, then bind the write
// to the answer. Never silently borrow a newer revision on a delayed save.
export function useModelDefault() {
  const call = useCall();
  const guarded = useDefaultGuard();
  const review = async (p: Provider, signal?: AbortSignal) => {
    const previous = guarded && !p.backup_revision && (await call("providers.choices", {}, signal));
    return async (answered: Provider, model: string) => {
      const reviewed = answered.backup_revision;
      if (
        answered.id !== p.id ||
        answered.account !== p.account ||
        answered.continuity?.account_revision !== p.continuity?.account_revision ||
        answered.default !== p.default ||
        (guarded && (!reviewed || (p.backup_revision && reviewed !== p.backup_revision))) ||
        (previous && !sameAi(previous.default, (await call("providers.choices", {}, signal)).default))
      ) {
        throw new EngineError({
          code: "conflict",
          message: t("The list or your usual AI changed. Choose again."),
        });
      }
      const saved = await call(
        "providers.set_default",
        { id: p.id, model, ...(guarded ? { reviewed } : {}) },
        signal,
      );
      if (!sameAi(saved.default, { provider_id: p.id, model })) {
        throw new EngineError({
          code: "conflict",
          message: t("The model answered. Review your usual AI in settings before starting work."),
        });
      }
    };
  };
  return { guarded, review };
}
