import { useState } from "react";
import type { Render } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, StateLabel } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { Download } from "./assets";
import { Canvas } from "./canvas";
import { TOPICS } from "./common";
import { formats } from "./starts";
import { renderWords } from "./words";

type Props = {
  template: string;
  slots: Record<string, string>;
  brand?: string;
  preset: string;
  why?: string | false;
};

/** Only an explicit click creates projects. The engine saves and queues every size together. */
export function ExportSet({ template, slots, brand, preset, why }: Props) {
  const can = useCan();
  const [open, show] = useState(false);
  const [sizes, choose] = useState<string[]>([]);
  const presets = useOp("content.presets", {});
  const save = useAction("content.design_set", { quiet: true });
  const has = useHas("content.design_set");
  if (!has || !can("content.design_set")) return null;
  function start(selected: string[]) {
    save.mutate({ template, slots, brand_id: brand ?? null, presets: selected });
  }
  const jobs = save.data;
  const single = (jobs || save.isPending) && sizes.length === 1;
  const close = () => {
    if (save.isPending) return;
    show(false);
    save.reset();
  };
  const list = formats();
  return (
    <>
      <Button
        why={why}
        busy={save.isPending}
        onClick={() => {
          choose([preset]);
          show(true);
          start([preset]);
        }}
      >
        {t("Save PNG")}
      </Button>
      <Button
        kind="ghost"
        size="sm"
        why={why}
        onClick={() => {
          choose([preset, ...list.map((s) => s.value).filter((s) => s !== preset)]);
          show(true);
        }}
      >
        {t("More sizes")}
      </Button>
      {open && (
        <Dialog
          open
          title={jobs ? t("Saved designs") : t("Export sizes")}
          width={single ? "sm" : "lg"}
          onOpenChange={(v) => !v && close()}
          actions={
            <>
              <Button kind="ghost" disabled={save.isPending} onClick={close}>
                {jobs ? t("Done") : t("Cancel")}
              </Button>
              {!jobs && (
                <Button
                  kind="primary"
                  busy={save.isPending}
                  why={!sizes.length && t("Choose a size")}
                  onClick={() => start(sizes)}
                >
                  {t("Save and export")}
                </Button>
              )}
            </>
          }
        >
          <p className="mb-4 text-sm text-fg2">
            {jobs
              ? t(
                  "Open the designs in Projects. Finished PNGs stay in the library even if you close this window.",
                )
              : t("Each size gets an editable design and a PNG in your library. Nothing is posted.")}
          </p>
          {save.error && <ErrorNote error={save.error} />}
          <div
            className={
              single
                ? "grid"
                : jobs?.length === 2
                  ? "grid grid-cols-2 gap-4"
                  : "grid grid-cols-2 gap-4 sm:grid-cols-4"
            }
          >
            {list.map(({ value, label }) => {
              const job = jobs?.find((r) => r.preset === value);
              if ((jobs && !job) || (single && value !== sizes[0])) return null;
              const size = presets.data?.find((p) => p.id === value);
              return (
                <div className="min-w-0 space-y-2" key={value}>
                  <div className="flex h-40 items-center justify-center rounded-lg bg-inner p-2">
                    <Canvas presentation="sample" body={{ template, preset: value, slots }} brand={brand} />
                  </div>
                  {job ? (
                    <h3 className="text-sm font-semibold">{label}</h3>
                  ) : (
                    <Checkbox
                      label={label}
                      checked={sizes.includes(value)}
                      disabled={save.isPending}
                      onChange={(checked) =>
                        choose((old) => (checked ? [...old, value] : old.filter((s) => s !== value)))
                      }
                    />
                  )}
                  {size && (
                    <p className="nums text-xs text-fg2">
                      {size.width} × {size.height} px
                    </p>
                  )}
                  {job && <Result original={job} />}
                </div>
              );
            })}
          </div>
        </Dialog>
      )}
    </>
  );
}

function Result({ original }: { original: Render }) {
  const can = useCan();
  const status = useOp("content.render_get", { id: original.id }, { topics: TOPICS });
  const r = status.data ?? original;
  if (status.error) return <ErrorNote error={status.error} onRetry={() => void status.refetch()} />;
  return (
    <>
      <StateLabel state={r.state} words={renderWords} />
      {r.error && <p className="text-sm text-fg2">{r.error}</p>}
      <div className="flex flex-wrap gap-1">
        {r.state === "done" && r.asset_id && <Download id={r.asset_id} />}
        {r.state === "failed" && can("content.render_retry") && <Retry id={r.id} />}
        <Button size="sm" kind="ghost" onClick={() => go("/content/projects/" + r.project_id)}>
          {t("Open design")}
        </Button>
      </div>
    </>
  );
}
export function Retry({ id }: { id: string }) {
  const retry = useAction("content.render_retry");
  return (
    <Button size="sm" busy={retry.isPending} onClick={() => retry.mutate({ id })}>
      {t("Try again")}
    </Button>
  );
}
