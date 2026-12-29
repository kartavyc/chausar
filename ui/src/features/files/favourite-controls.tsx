import { Star } from "lucide-react";
import { createContext, use, useEffect, useState, type ReactNode } from "react";
import type { Entry, File, Me } from "@/contracts";
import { useCurrentServer, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { IconButton, store, toast, useStore, type Store } from "@/kit";
import { libraryReads, visitedFile, visitedFolder } from "./library";
import {
  favouriteLimit,
  preferences,
  preferenceKey,
  sameFavourite,
  type Favourite,
  type Preferences,
} from "./favourites";

const empty = store<Preferences>(null, { items: [], collapsed: [] });
const Saved = createContext<{ store?: Store<Preferences>; items: Favourite[] }>({ items: [] });
export const useFavourites = () => use(Saved).store;

export function LibraryPreferences({ reader, children }: { reader: Me; children: ReactNode }) {
  const server = useCurrentServer();
  const supported = useHasAll([...libraryReads, "workspaces.list"]);
  const [saved, setSaved] = useState<{ server: typeof server; reader: Me; store: Store<Preferences> }>();
  useEffect(() => {
    if (
      !supported ||
      (reader.may && ![...libraryReads, "workspaces.list"].every((op) => reader.may!.includes(op)))
    )
      return;
    let live = true;
    void preferenceKey(server, reader)
      .then((key) => {
        if (live && key)
          setSaved({
            server,
            reader,
            store: store<Preferences>(key, { items: [], collapsed: [] }, { refresh: true }),
          });
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [supported, server, reader]);
  const current = supported && saved?.server === server && saved.reader === reader ? saved.store : undefined;
  const { items } = preferences(useStore(current ?? empty));
  return <Saved value={{ store: current, items }}>{children}</Saved>;
}

function favouriteFor(path: string, workspace: string, file?: File | null, entry?: Entry, agent?: string) {
  // Agent shortcuts must come from the checked agent view, not a folder name.
  if (!!agent !== /^agents(?:\/|$)/i.test(path) || entry?.linked) return;
  const id = file ? visitedFile(file, file.id, workspace) : visitedFolder(entry);
  if (id) return { workspace, id, agent };
}

export function FavouriteButton({
  entry,
  file = entry?.file,
  agent,
}: {
  entry?: Entry;
  file?: File | null;
  agent?: string;
}) {
  const { store: saved, items } = use(Saved);
  const workspace = useWorkspace().id;
  const path = entry?.path ?? file?.path;
  const item = path && favouriteFor(path, workspace, file, entry, agent);
  if (!saved || !item) return null;
  const name = entry?.name ?? file!.name;
  const on = items.some((f) => sameFavourite(f, item));
  return (
    <IconButton
      icon={Star}
      size="sm"
      pressed={on}
      className={on ? "[&_svg]:fill-current" : undefined}
      label={on ? t("Remove {name} from favourites", { name }) : t("Add {name} to favourites", { name })}
      onClick={() => {
        saved.set((value) => {
          const { items, collapsed } = preferences(value);
          const others = items.filter((f) => !sameFavourite(f, item));
          if (!on && others.length >= favouriteLimit) {
            toast(t("Remove a favourite before adding another."));
            return { items, collapsed };
          }
          return preferences({
            items: on ? others : [item, ...others],
            collapsed: on ? collapsed : collapsed.filter((ws) => ws !== item.workspace),
          });
        });
      }}
    />
  );
}
