import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { guides } from "./app-catalog";
import { ours } from "./catalog-hi";
import { packageRef } from "./index";
import type { Listing } from "./words";

// Never look up a directory entry by publisher-supplied text, a saved account
// title, or a public search hit. Only these reviewed routes have a package.
const routes = new Map([
  ["notion", "https://mcp.notion.com/mcp"],
  ["stripe", "https://mcp.stripe.com"],
]);

export function directoryPackage(id: string, url: string, items: Listing[]) {
  if (routes.get(id) !== url) return;
  return items.find(
    (x) =>
      x.id === id &&
      x.kind === "mcp" &&
      x.source.id === "chausar" &&
      x.source.kind === "chausar" &&
      x.identity.kind === "built_in" &&
      x.publisher.id === "chausar" &&
      x.app_review?.skills.length,
  );
}

export function appMatches(x: Listing, words: string[]) {
  const local = x.identity.kind === "built_in";
  const text = [
    x.title,
    x.summary,
    x.source.title,
    x.publisher.name,
    x.id,
    ours(local, x.title),
    ours(local, x.summary ?? ""),
    ...(x.companion_skills ?? []),
    ...(x.app_review?.skills ?? []).flatMap((s) => [
      s.title,
      s.summary,
      ours(local, s.title),
      ours(local, s.summary),
      s.description,
      ours(local, s.description ?? ""),
    ]),
  ]
    .join(" ")
    .normalize("NFKC")
    .toLowerCase();
  return words.every((word) => text.includes(word));
}

export function AppPackageChoice({ x }: { x: Listing }) {
  const local = x.identity.kind === "built_in";
  const review = x.app_review;
  const ref = packageRef(x);
  return (
    <button
      type="button"
      className="block w-full rounded-lg border-t border-line px-2 py-2 text-left text-sm wrap-anywhere hover:bg-hover"
      onClick={() => openPanel("package", review ? "review/" + review.content + "/" + ref : ref)}
    >
      <bdi className="font-medium">{ours(local, x.title)}</bdi> ·{" "}
      {local ? (
        t("Comes with Chausar")
      ) : (
        <>
          {t("Added source")} · <bdi>{x.source.title}</bdi>
        </>
      )}{" "}
      · {x.version}
      {x.summary && <bdi className="block text-fg2">{ours(local, x.summary)}</bdi>}
      {review?.skills.map((s) => (
        <span key={s.id} className="mt-1 block">
          <bdi className="font-medium">{ours(local, s.title)}</bdi> · {s.version}
          {s.status === "update" && (
            <span className="text-accent-text"> · {t("Skill update available")}</span>
          )}
          {s.status === "conflict" && <span className="text-fail"> · {t("Skill conflict")}</span>}
          {s.status === "saved" && <span> · {t("Saved in this workspace")}</span>}
          <bdi className="block text-fg2">{ours(local, s.summary)}</bdi>
        </span>
      ))}
      {!!x.companion_skills?.length && (
        <span className="mt-1 block text-accent-text">{t("Review the app and included skills")}</span>
      )}
    </button>
  );
}

// A name collision may have no marketplace receipt. The installed skills list
// includes workspace skills too, without guessing which saved ID the owner meant.
export function AppSkillConflict({ x }: { x: Listing }) {
  const owner = useOwner();
  const apps = useHasAll(["mcp.list", "mcp.add", "mcp.test", "mcp.sign_in"]);
  if (!owner || x.kind !== "mcp" || !x.app_review?.skills.some((s) => s.status === "conflict")) return null;
  const guide = apps && !x.installed && guides().find((g) => directoryPackage(g.id, g.url, [x]));
  return (
    <div className="mt-2 space-y-2 text-sm wrap-anywhere">
      <p>
        {t(
          "A skill may already use this name, or your saved copy may have changed. Check the name, instructions and publisher in Installed.",
        )}
      </p>
      <div className="flex flex-wrap gap-x-4 gap-y-2 font-medium text-accent-text">
        <Link className="hover:underline" to="/market?view=installed&kind=skill">
          {t("Review installed skills")}
        </Link>
        {guide && (
          <Link className="hover:underline" to={"/market?view=apps&app=" + guide.id}>
            {t("Review app setup without the skill")}
          </Link>
        )}
      </div>
    </div>
  );
}

export function DirectoryPackage({ id, url }: { id: string; url: string }) {
  const found = useOp(
    "market.search",
    { kind: "mcp" },
    { enabled: routes.get(id) === url, topics: ["mcp_servers", "skills"] },
  );
  if (found.error || !found.data) return null;
  const x = directoryPackage(id, url, found.data.items);
  if (!x) return null;
  return (
    <div className="space-y-1 text-sm">
      <p>{t("You can also review the app with a skill. Connecting here won’t install it.")}</p>
      <AppPackageChoice x={x} />
    </div>
  );
}
