import { useCallback, useEffect, useState } from "react";
import { t } from "@/i18n";
import { Choices } from "@/kit";
import { toast } from "@/kit/toast";
import { type Displays, type DockSize, type Side, placeDock } from "./dock-window";

export function useDockPlacement(scope: string, fixed: boolean, side: Side, size: DockSize) {
  const [menu, setMenu] = useState<Displays | null>();
  const place = useCallback(
    (choice?: { revision: number; index: number }) => {
      if (fixed) return;
      void placeDock(scope, { side, size, choice }).then(
        (result) => {
          setMenu(result);
          if (result?.stale) toast(t("The displays changed. Choose a display again."));
        },
        () => toast(t("Could not change the agent dock. Try opening it again.")),
      );
    },
    [scope, fixed, side, size],
  );
  useEffect(() => {
    if (fixed) return;
    const restore = () => place();
    window.addEventListener("chausar-dock-displays", restore);
    restore();
    return () => window.removeEventListener("chausar-dock-displays", restore);
  }, [fixed, place]);
  return { menu, place };
}

export function DockDisplay({ menu, place }: ReturnType<typeof useDockPlacement>) {
  if (!menu || menu.displays.length < 2) return null;
  const names = {
    main: t("Main display"),
    left: t("Left of main display"),
    right: t("Right of main display"),
    above: t("Above main display"),
    below: t("Below main display"),
  };
  const options = menu.displays.map((direction, i, all) => {
    const name = names[direction];
    const duplicate = all.indexOf(direction) !== all.lastIndexOf(direction);
    return {
      value: String(i + 1),
      label: duplicate ? t("{name} (display {number})", { name, number: i + 1 }) : name,
    };
  });
  return (
    <div>
      <p className="font-medium">{t("Dock display")}</p>
      {menu.selected < 0 && (
        <p role="status" className="mt-1 text-sm text-fg2">
          {t("The dock will return to your chosen display when it reconnects.")}
        </p>
      )}
      <Choices
        label={t("Dock display")}
        value={String(menu.selected)}
        onChange={(value) => place({ revision: menu.revision, index: Number(value) })}
        options={[{ value: "0", label: t("Use the current display") }, ...options]}
      />
    </div>
  );
}
