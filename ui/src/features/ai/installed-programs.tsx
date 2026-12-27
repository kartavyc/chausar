import { type Provider, useHas } from "@/engine";
import { t } from "@/i18n";
import { useMayConnectAI } from "./where";
import { Link } from "@/shell/router";

export function mightFindProgram(p: Provider) {
  return (
    p.kind === "program" &&
    !p.custom &&
    (p.state === "not_installed" || (p.state === "unhealthy" && p.fix?.kind === "install"))
  );
}

export function InstalledPrograms({ list }: { list: Provider[] }) {
  const has = useHas("providers.recheck");
  const canConnect = useMayConnectAI();
  // A presence-only check records the program as off and clears its old install instructions.
  const found = list.filter(
    (p) => p.kind === "program" && !p.custom && !p.connected && p.state === "off" && !p.reason && !p.fix,
  );
  if (!has || !canConnect || !found.length) return null;
  return (
    <div role="status" className="grid gap-1 text-sm">
      {found.map((p) => (
        <p key={p.id} className="wrap-anywhere">
          {t("{name} was found. Connect it before choosing a model.", { name: p.name })}{" "}
          <Link className="underline" to={`/settings/ai?program=${encodeURIComponent(p.id)}`}>
            {t("Set up {name}", { name: p.name })}
          </Link>
        </p>
      ))}
    </div>
  );
}
