import { Image, PanelsTopLeft, Scissors } from "lucide-react";
import { useCreativeTools } from "@/features/content/creative-tools";
import { Link } from "@/shell/router";
import { t } from "@/i18n";
import type { Listing } from "./words";

export function CreativeStarts() {
  const tools = useCreativeTools();
  if (!tools.photo && !tools.cut && !tools.studio) return null;
  return (
    <section
      className="mb-5 flex flex-wrap items-center gap-x-5 gap-y-2 rounded-xl border border-line bg-surface px-4 py-3"
      aria-label={t("Start in Content")}
    >
      <h3 className="mr-auto text-sm font-semibold">{t("Start in Content")}</h3>
      <div className="flex flex-wrap gap-2">
        {tools.studio && (
          <Link className={link} to="/content">
            <PanelsTopLeft size={16} aria-hidden />
            {t("Create a post")}
          </Link>
        )}
        {tools.photo && (
          <Link className={link} to="/content?tool=photo">
            <Image size={16} aria-hidden />
            {t("Photo editor")}
          </Link>
        )}
        {tools.cut && (
          <Link className={link} to="/content?tool=cut">
            <Scissors size={16} aria-hidden />
            {t("Cut from words")}
          </Link>
        )}
      </div>
    </section>
  );
}
const link =
  "inline-flex min-h-9 items-center gap-2 rounded-lg bg-accent-soft px-3 text-sm font-medium text-accent-text hover:underline";

// Other packages may use an identical label. Only launch the matching installed built-in.
export function CreativeLaunch({ x, leave }: { x: Listing; leave?: () => void }) {
  const tools = useCreativeTools();
  if (x.identity.kind !== "built_in" || x.installed?.health.state !== "working") return null;
  const name = x.installed.installation;
  if (name === "model:whisper-base" && x.id === "model-whisper-base" && tools.cut)
    return (
      <Link className={link} to="/content?tool=cut" onClick={leave}>
        <Scissors size={16} aria-hidden />
        {t("Cut from words")}
      </Link>
    );
  if (name === "model:u2netp" && x.id === "model-u2netp" && tools.photo)
    return (
      <Link className={link} to="/content?tool=background" onClick={leave}>
        <Image size={16} aria-hidden />
        {t("Remove background")}
      </Link>
    );
  return (
    <Link className={link} to="/content" onClick={leave}>
      {t("Open Content")}
    </Link>
  );
}
