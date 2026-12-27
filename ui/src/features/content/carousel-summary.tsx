import { ArrowDown, ArrowUp } from "lucide-react";
import { useState } from "react";
import type { ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Section, Textarea } from "@/kit";
import { useCan } from "@/shell/role";
import { ThumbOf, TOPICS } from "./common";
import type { Piece } from "./campaign";

export type CarouselCopy = { caption: string; alt: Record<string, string> };
type Props = { project: ContentProject; copy: CarouselCopy; pieces: Piece[] };

export function CarouselSummary(props: Props) {
  const can = useCan();
  const [base, edit] = useState<Props>();
  return (
    <Section
      title={t("Carousel")}
      aside={
        can("content.project_save") && (
          <Button size="sm" onClick={() => edit(props)}>
            {t("Edit order and caption")}
          </Button>
        )
      }
    >
      {props.copy.caption && (
        <p className="mb-2 text-sm whitespace-pre-wrap wrap-anywhere">{props.copy.caption}</p>
      )}
      <p className="text-sm text-fg2">
        {t("Review each slide at full size. You can change the artwork in its editor.")}
      </p>
      {base && <Order {...base} close={() => edit(undefined)} />}
    </Section>
  );
}

function Order({ project, copy, pieces, close }: Props & { close: () => void }) {
  const entries = useOp("content.campaign_calendar", { id: project.id }, { topics: TOPICS });
  const [order, setOrder] = useState(pieces);
  const [caption, setCaption] = useState(copy.caption);
  const [alt, describe] = useState(copy.alt);
  const save = useAction("content.project_save", { quiet: true, onSuccess: close });
  function move(index: number, to: number) {
    const next = order.slice();
    next.splice(index, 1);
    next.splice(to, 0, order[index]!);
    setOrder(next);
  }
  return (
    <Dialog
      open
      title={t("Edit order and caption")}
      onOpenChange={(v) => !v && !save.isPending && close()}
      actions={
        <>
          <Button kind="ghost" onClick={close} disabled={save.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            onClick={() =>
              save.mutate({
                id: project.id,
                version: project.version,
                body: { ...(project.body as object), carousel: { caption, alt }, pieces: order },
              })
            }
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <fieldset disabled={save.isPending} className="min-w-0 space-y-4">
        <Field label={t("Shared caption")} optional>
          <Textarea value={caption} rows={3} maxLength={2200} onChange={(e) => setCaption(e.target.value)} />
        </Field>
        {order.map((piece, i) => (
          <div className="min-w-0 space-y-2 border-t border-line pt-3" key={piece.id}>
            <div className="flex items-center gap-1">
              {Object.values(entries.data?.find((entry) => entry.piece_id === piece.id)?.proofs ?? {}).map(
                ({ render }) =>
                  render?.asset_id ? <ThumbOf key={render.id} id={render.asset_id} small /> : null,
              )}
              <span className="flex-1 truncate text-sm font-medium">{t("Slide {n}", { n: i + 1 })}</span>
              <IconButton
                size="sm"
                label={t("Move slide {n} up", { n: i + 1 })}
                icon={ArrowUp}
                disabled={!i}
                onClick={() => move(i, i - 1)}
              />
              <IconButton
                size="sm"
                label={t("Move slide {n} down", { n: i + 1 })}
                icon={ArrowDown}
                disabled={i === order.length - 1}
                onClick={() => move(i, i + 1)}
              />
            </div>
            <Field label={t("Image description")} optional>
              <Textarea
                rows={2}
                maxLength={500}
                value={alt[piece.id] ?? ""}
                onChange={(e) => describe({ ...alt, [piece.id]: e.target.value })}
              />
            </Field>
          </div>
        ))}
        {save.error && <ErrorNote error={save.error} />}
      </fieldset>
    </Dialog>
  );
}
