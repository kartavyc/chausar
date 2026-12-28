/**
 * The desktop window's own frame. macOS and Linux have one appearance for the whole app, and a
 * forced one also changes what pages read as the computer's setting. So it is forced only while
 * every open window wants the same light or dark. Otherwise the frame follows the computer and each
 * page still draws its own choice.
 */
import type { Theme } from "./appearance";

type Frame = { setTheme?: (theme: "light" | "dark" | null) => Promise<void> };
type Bridge = { window?: { getCurrentWindow?: () => Frame } };

const name = "chausar.frame";

/** Returns what to call whenever this window's choice may have changed. */
export function watchFrame(choice: () => Theme): () => void {
  const frame = (window.__TAURI__ as Bridge | undefined)?.window?.getCurrentWindow?.();
  const locks = navigator.locks;
  if (!frame?.setTheme || !locks || typeof BroadcastChannel === "undefined") return () => {};

  // Each open window holds a lock named after its choice. A closed window's lock goes with it.
  let held: Theme | undefined;
  let release = async () => {};
  async function hold(theme: Theme) {
    let done = () => {};
    let finished: Promise<unknown> = Promise.resolve();
    await new Promise<void>((granted, failed) => {
      finished = locks.request(`${name}:${theme}`, { mode: "shared" }, () => {
        granted();
        return new Promise<void>((resolve) => (done = resolve));
      });
      finished.catch(failed);
    });
    await release();
    held = theme;
    release = async () => {
      done();
      await finished;
    };
  }
  async function match() {
    const open = (await locks.query()).held ?? [];
    const wanted = new Set(open.map((lock) => lock.name).filter((n) => n?.startsWith(`${name}:`)));
    const only = wanted.size === 1 ? [...wanted][0]!.slice(name.length + 1) : null;
    await frame!.setTheme!(only === "light" || only === "dark" ? only : null);
  }

  // One change at a time. A shell that refuses leaves the frame following the computer.
  let last = Promise.resolve();
  const next = (task: () => Promise<void>) => void (last = last.then(task).catch(() => {}));
  const others = new BroadcastChannel(name);
  others.addEventListener("message", () => next(match));
  // A window that closed could not say so. Look again when this one comes forward.
  window.addEventListener("focus", () => next(match));
  return () =>
    next(async () => {
      const theme = choice();
      if (theme === held) return;
      await hold(theme);
      // Told first: on Windows each window sets its own frame.
      others.postMessage(null);
      await match();
    });
}
