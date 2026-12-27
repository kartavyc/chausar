import { useComputerBindings, locationName } from "@/features/agents/computer-keys";
import { t } from "@/i18n";
import { Keys } from "@/kit/keys";
import { Dialog } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import { useCommands } from "./commands";
import { ui } from "./layout";

/** Shortcuts that belong to a kind of place rather than a command. */
const places = (enterSends: boolean): [string, [string, string][]][] => [
  [
    "While writing",
    enterSends
      ? [
          ["enter", "Send"],
          ["shift+enter", "New line"],
          ["mod+enter", "Send after the current work"],
        ]
      : [
          ["mod+enter", "Send"],
          ["enter", "New line"],
        ],
  ],
  ["While someone is working", [["mod+.", "Stop"]]],
  [
    "In lists",
    [
      ["j", "Next"],
      ["k", "Previous"],
      ["enter", "Open"],
    ],
  ],
  ["With a side panel open", [["escape", "Close it"]]],
];

export function KeysDialog() {
  const open = useStore(ui, (v) => v.keys);
  const enterSends = useStore(prefs, (p) => p.enterSends);
  const computers = useComputerBindings().flatMap(({ server, combo }) =>
    combo ? [[combo, locationName(server)]] : [],
  );
  const commands = useCommands().filter((c) => c.shortcut);
  // Remember the current opener each time, including after a palette command.
  if (!open) return null;
  return (
    <Dialog
      open
      onOpenChange={(keys) => ui.set((v) => ({ ...v, keys }))}
      title={t("Keyboard shortcuts")}
      width="lg"
    >
      <div className="columns-2 gap-10 narrow:columns-1">
        {[...new Set(commands.map((c) => c.scope))].map((scope) => (
          <Group
            key={scope ?? "global"}
            title={scope ? t(scope) : t("Anywhere")}
            rows={[
              ...(scope === "In Chat" ? [["escape", t("Focus conversation list")]] : []),
              ...commands.filter((c) => c.scope === scope).map((c) => [c.shortcut ?? "", t(c.title)]),
            ]}
          />
        ))}
        {computers.length > 0 && <Group title={t("Switch computer")} rows={computers} />}
        {places(enterSends).map(([title, rows]) => (
          <Group key={title} title={t(title)} rows={rows.map(([k, v]) => [k, t(v)])} />
        ))}
      </div>
    </Dialog>
  );
}
const Group = ({ title, rows }: { title: string; rows: string[][] }) => (
  <section className="mb-5 break-inside-avoid">
    <h3 className="mb-1 text-sm text-mute">{title}</h3>
    <dl className="divide-y divide-line">
      {rows.map(([k, v]) => (
        <div key={`${k}${v}`} className="flex h-8 items-center justify-between gap-4">
          <dt className="truncate">{v}</dt>
          <dd>
            <Keys combo={k ?? ""} />
          </dd>
        </div>
      ))}
    </dl>
  </section>
);
