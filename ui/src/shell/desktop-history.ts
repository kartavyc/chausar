import { typing } from "@/kit/keys";
import { back, forward } from "./router";

export function listenToDesktopHistory() {
  if (!window.__TAURI__) return;
  const keys = new Set<string>();
  const buttons = new Set<number>();

  function claim(event: KeyboardEvent | MouseEvent) {
    if (event.defaultPrevented || !event.cancelable || document.hidden) return false;
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return false;
    if (typing(document.activeElement) || event.composedPath().some(typing)) return false;
    if (
      document.querySelector(
        '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"], [role="menu"][data-state="open"], [data-shortcut-recording], [data-chat-recording]',
      )
    )
      return false;
    event.preventDefault();
    return true;
  }

  function key(event: KeyboardEvent) {
    const move = event.key === "BrowserBack" ? back : event.key === "BrowserForward" ? forward : null;
    if (!move) return;
    if (event.type === "keyup") {
      if (keys.delete(event.key)) event.preventDefault();
    } else if (event.repeat) {
      if (keys.has(event.key)) event.preventDefault();
    } else {
      keys.delete(event.key);
      if (event.isComposing || event.keyCode === 229 || !claim(event)) return;
      keys.add(event.key);
      move();
    }
  }

  function mouse(event: MouseEvent) {
    const move = event.button === 3 ? back : event.button === 4 ? forward : null;
    if (!move) return;
    if (event.type === "mousedown") {
      buttons.delete(event.button);
      if (!claim(event)) return;
      buttons.add(event.button);
      move();
    } else if (buttons.has(event.button)) {
      // The destination might have focused an editor since the press.
      event.preventDefault();
      if (event.type === "auxclick") buttons.delete(event.button);
    }
  }

  function reset() {
    keys.clear();
    buttons.clear();
  }

  window.addEventListener("keydown", key);
  window.addEventListener("keyup", key);
  window.addEventListener("mousedown", mouse);
  window.addEventListener("mouseup", mouse);
  window.addEventListener("auxclick", mouse);
  window.addEventListener("blur", reset);
  return () => {
    window.removeEventListener("keydown", key);
    window.removeEventListener("keyup", key);
    window.removeEventListener("mousedown", mouse);
    window.removeEventListener("mouseup", mouse);
    window.removeEventListener("auxclick", mouse);
    window.removeEventListener("blur", reset);
  };
}
