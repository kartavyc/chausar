import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import type { LocalServer } from "@/contracts";
import { asError, useAction, useCall, useHas } from "@/engine";
import { ScopeNote } from "@/features/ai/accounts";
import { works } from "@/features/ai/ask";
import { useLocalServerDiscovery } from "@/features/ai/local-server-discovery";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Input, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { useProviders } from "@/features/ai/use-providers";
import { FinishChoice } from "./finish-choice";
import { listedModel } from "./opencode";
import { beginLocalTest, finishLocalTest, useLocalSetup } from "./local-review";

type Next = { desktop?: boolean; primary?: boolean; onReady?: () => void; onReview: () => void };

export function useLocalSetupAvailable() {
  const discover = useLocalServerDiscovery();
  const add = useHas("providers.add");
  const choices = useHas("providers.choices");
  const mayAdd = useMay("providers.add");
  return discover && add && choices && mayAdd;
}

export function LocalModelOffer(next: Next) {
  const available = useLocalSetupAvailable();
  const setup = useLocalSetup();
  return available ? <LocalModelForm key={setup.scope} {...next} {...setup} /> : null;
}

function LocalModelForm({
  desktop,
  primary = true,
  onReady,
  onReview,
  scope,
  attempt,
}: Next & ReturnType<typeof useLocalSetup>) {
  const id = useId();
  const client = useQueryClient();
  const call = useCall();
  const [selection, select] = useState("");
  const [name, rename] = useState("");
  const inFlight = useRef(false);
  const mounted = useRef(false);
  const checkButton = useRef<HTMLButtonElement>(null);
  const modelList = useRef<HTMLSelectElement>(null);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const scan = useAction("providers.find_local_servers", { quiet: true });
  const add = useAction("providers.add", {
    quiet: true,
    onSuccess: () => void client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const testing = attempt?.outcome === "pending" && (add.isPending || add.isSuccess);
  const busy = scan.isPending || testing;
  const servers = scan.data ?? [];
  const available = servers.filter((server) => server.status === "available" && server.models.length);
  const options = available.flatMap((server) =>
    server.models.map((model) => ({ server, model, value: JSON.stringify([server.base_url, model.id]) })),
  );
  const chosen = options.find((option) => option.value === selection);
  const stale = add.error?.get("need") === "fresh_model_list" || add.error?.code === "auth_required";
  const duplicate = add.error?.get("need") === "different_name" ? add.error : null;
  const review = attempt && !testing;
  const locked = Boolean(attempt) || add.isSuccess;

  useEffect(() => {
    // A slow scan must not pull someone back from a different control.
    if (scan.isSuccess && document.activeElement === checkButton.current) modelList.current?.focus();
  }, [scan.isSuccess]);

  const search = () => {
    if (inFlight.current || locked) return;
    inFlight.current = true;
    select("");
    rename("");
    add.reset();
    scan.mutate({}, { onSettled: () => (inFlight.current = false) });
  };

  const test = async () => {
    if (inFlight.current || stale || duplicate || locked || !chosen || !name.trim()) return;
    const attemptId = beginLocalTest(scope);
    if (!attemptId) return;
    inFlight.current = true;
    const model = chosen.model.id;
    const input = {
      name: name.trim(),
      base_url: chosen.server.base_url,
      test_model: model,
      use_as_first_default: true,
    };
    try {
      const saved = await add.mutateAsync(input);
      if (!works(saved) || !listedModel(saved, model)) {
        finishLocalTest(scope, attemptId, "connection");
        return;
      }
      const choices = await call("providers.choices", {}).catch(() => undefined);
      const usual = choices?.default;
      if (usual?.provider_id !== saved.id || usual.model !== model) {
        finishLocalTest(scope, attemptId, "usual");
        return;
      }
      if (finishLocalTest(scope, attemptId) && mounted.current) {
        toast(t("{name} is your usual model", { name: model }));
        onReady?.();
      }
    } catch (error) {
      const code = asError(error).code;
      if (code === "uncertain" || code === "timeout" || code === "cancelled" || code === "internal") {
        finishLocalTest(scope, attemptId, "connection");
      } else {
        finishLocalTest(scope, attemptId);
      }
    } finally {
      inFlight.current = false;
    }
  };

  if (desktop && review) {
    return (
      <ReviewConnection
        answered={attempt.outcome === "usual"}
        onReview={onReview}
        resume={() => finishLocalTest(scope, attempt.id)}
      />
    );
  }

  return (
    <section aria-labelledby={`${id}-title`} className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id={`${id}-title`} className="font-semibold">
          {t("Use a model you already have")}
        </h2>
        <Button
          ref={checkButton}
          kind={primary && (!available.length || stale) && !review ? "primary" : "plain"}
          className="h-auto! min-h-9 max-w-full py-1.5 whitespace-normal!"
          busy={scan.isPending}
          disabled={locked}
          onClick={search}
        >
          {scan.data || scan.error
            ? t("Check again")
            : desktop
              ? t("Check this computer")
              : t("Check local addresses")}
        </Button>
      </div>
      <p className="text-sm text-fg2">
        {desktop
          ? t(
              "If you use Ollama or LM Studio, open it first. This check only lists models. It sends no messages and downloads nothing.",
            )
          : t(
              "Check Ollama and LM Studio without signing in. This only reads model lists. Online models may still cost money.",
            )}
      </p>
      <div role="status" className="text-sm text-fg2 empty:m-0!">
        {scan.isPending && t("Checking local addresses…")}
        {add.isPending && t("Asking it one short question")}
        {testing && add.isSuccess && t("Confirming your usual model…")}
        {!busy &&
          scan.isSuccess &&
          !chosen &&
          (available.length
            ? t("Choose a model to test.")
            : desktop
              ? t("No models to try here yet. You can check again or look around first.")
              : t("No models available to test at the default addresses."))}
      </div>
      {scan.error && <ErrorNote error={scan.error} />}
      {servers.length > 0 && (
        <ul aria-label={t("Local model servers")} className="divide-y divide-line text-sm">
          {servers.map((server) => (
            <li key={server.base_url} className="py-2">
              <span className="font-medium">{server.name}</span>
              <span className="ml-2 text-mute wrap-anywhere">{server.base_url}</span>
              <p className="text-fg2">{serverStatus(server)}</p>
            </li>
          ))}
        </ul>
      )}
      {available.length > 0 && (
        <form
          className="flex min-w-0 flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            void test();
          }}
        >
          <label htmlFor={`${id}-model`} className="font-medium">
            {t("Model to test")}
          </label>
          <select
            ref={modelList}
            id={`${id}-model`}
            className="min-h-8 w-full rounded-md border border-field/70 bg-surface px-2 text-fg touch:min-h-11"
            value={selection}
            disabled={busy || stale || locked}
            onChange={(event) => {
              const value = event.target.value;
              const server = options.find((option) => option.value === value)?.server;
              if (server !== chosen?.server) rename(server ? t("{name} server", { name: server.name }) : "");
              select(value);
              add.reset();
            }}
          >
            <option value="">{t("Choose a model")}</option>
            {available.map((server) => (
              <optgroup key={server.base_url} label={server.name}>
                {options
                  .filter((option) => option.server === server)
                  .map(({ model, value }) => (
                    <option key={value} value={value}>
                      {model.name === model.id ? model.id : `${model.name} (${model.id})`}
                    </option>
                  ))}
              </optgroup>
            ))}
          </select>
          {chosen && (
            <>
              <p className="text-sm text-fg2 wrap-anywhere">
                {t("Test {model} at {address}", { model: chosen.model.id, address: chosen.server.base_url })}
              </p>
              <Field
                label={t("Connection name")}
                error={duplicate && <span role="alert">{said(duplicate.message)}</span>}
              >
                <Input
                  value={name}
                  maxLength={60}
                  disabled={busy || locked}
                  onChange={(e) => {
                    rename(e.target.value);
                    if (duplicate) add.reset();
                  }}
                />
              </Field>
              <p className="text-sm text-fg2">
                {t(
                  "The test sends one short message without your chats or files. The server may load the model or send the test online. Check the model’s memory needs and whether it can use tools.",
                )}
              </p>
              <ScopeNote />
              <p className="text-sm text-fg2">
                {t("If this is your first connection, the tested model becomes your usual AI.")}
              </p>
              <Button
                className="self-start"
                kind={primary && !stale && !review ? "primary" : "plain"}
                type="submit"
                busy={testing}
                disabled={stale || Boolean(duplicate) || locked || !name.trim()}
              >
                {add.error && !stale && !review && !duplicate ? t("Test again") : t("Test and connect")}
              </Button>
            </>
          )}
        </form>
      )}
      {add.error && !duplicate && <ErrorNote error={add.error} />}
      {stale && (
        <p className="text-sm text-fg2">
          {t("Check the addresses again and choose a model from the new list.")}
        </p>
      )}
      {review && (
        <div className="space-y-2 text-sm text-fg2" role="alert">
          <p>
            {attempt.outcome === "usual"
              ? t("The model answered. Review your usual AI in settings before starting work.")
              : t("Chausar could not confirm the connection. Review AI settings before trying again.")}
          </p>
          <Button kind="primary" onClick={onReview}>
            {t("Review AI settings")}
          </Button>
        </div>
      )}
    </section>
  );
}

// After a restart the result of the original request may be unknown.
// Only read the current choice. Never infer which model answered from the
// order of the list, and never replay a test or restore consent.
function ReviewConnection({
  answered,
  onReview,
  resume,
}: {
  answered: boolean;
  onReview: () => void;
  resume: () => void;
}) {
  const { list, query } = useProviders();
  return (
    <section className="space-y-2 text-sm text-fg2">
      <p role="status">
        {answered
          ? t("The model answered, but we couldn’t confirm it as your usual AI.")
          : t(
              "Setup was interrupted. Check what was saved before testing again. The first test may have cost money.",
            )}
      </p>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <FinishChoice list={list} refreshing={query.isFetching} primary desktop resume={resume} />
      )}
      <Button onClick={onReview}>{t("Review AI settings")}</Button>
    </section>
  );
}

function serverStatus(server: LocalServer) {
  switch (server.status) {
    case "available":
      return server.models.length
        ? t("Models available")
        : t("Download a model in {name}, then check again. Chausar won’t download one for you.", {
            name: server.name,
          });
    case "key_required":
      return t("This address requires a key. Use AI settings to connect with a key.");
    case "unavailable":
      return t("Start the server on its default address, then check again.");
    case "invalid_list":
      return t("The server did not return a model list. Check the server app and try again.");
  }
}
