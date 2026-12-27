import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { type Provider, useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Select } from "@/kit";
import { Link } from "@/shell/router";
import { said } from "./said";
import { useComputer } from "./where";

// Target one program. A full scan also checks unrelated API accounts.
// Detection alone never signs in, tests a model or changes the selected AI.
export function CheckProgram({ list, refresh }: { list: Provider[]; refresh: () => Promise<unknown> }) {
  const has = useHas("providers.detect");
  const computer = useComputer();
  const [open, show] = useState(false);
  const [id, choose] = useState<string>();
  const detect = useAction("providers.detect", {
    quiet: true,
    onSuccess: async () => {
      await refresh();
    },
  });
  const programs = list.filter((p) => p.kind === "program");
  if (!has || !programs.length) return null;
  const selected = programs.find((p) => p.id === id);
  return (
    <section className="grid min-w-0 gap-2 text-sm">
      <Button
        icon={RefreshCw}
        size="sm"
        kind="ghost"
        className="justify-self-start"
        aria-expanded={open}
        onClick={() => show(!open)}
      >
        {t("Check an installed AI")}
      </Button>
      {open && (
        <>
          <p className="text-fg2">
            {computer.on} · {t("Checks one program without sending a message.")}
          </p>
          <div className="flex min-w-0 flex-wrap gap-2">
            <Select
              className="min-w-36 flex-1"
              label={t("AI program")}
              placeholder={t("AI program")}
              value={id}
              options={programs.map((p) => ({ value: p.id, label: p.name }))}
              disabled={detect.isPending}
              onChange={(next) => {
                choose(next);
                detect.reset();
              }}
            />
            <Button
              size="sm"
              busy={detect.isPending}
              disabled={!selected}
              onClick={() => selected && detect.mutate({ id: selected.id })}
            >
              {t("Check again")}
            </Button>
          </div>
          {detect.error && <ErrorNote error={detect.error} />}
          {selected && detect.isSuccess && (
            <div role="status" className="space-y-1 wrap-anywhere">
              <p>{[selected.name, selected.version].filter(Boolean).join(" · ")}</p>
              {selected.reason && <p>{said(selected.name, selected.reason)}</p>}
              {selected.state === "ready" && selected.connected && selected.works_here !== false ? (
                <p>{t("Ready to choose in this chat.")}</p>
              ) : (
                <Link className="underline" to="/settings/ai">
                  {t("AI settings")}
                </Link>
              )}
            </div>
          )}
        </>
      )}
    </section>
  );
}
