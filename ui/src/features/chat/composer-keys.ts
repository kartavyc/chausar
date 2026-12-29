/** A held Return must not submit the next draft or commit a highlighted suggestion.
 * Some Mac input methods clear isComposing on the final keydown but still report 229. */
export function sendKey(
  event: Pick<
    KeyboardEvent,
    | "key"
    | "keyCode"
    | "isComposing"
    | "shiftKey"
    | "altKey"
    | "metaKey"
    | "ctrlKey"
    | "repeat"
    | "defaultPrevented"
  >,
  enterSends: boolean,
) {
  if (
    event.defaultPrevented ||
    event.key !== "Enter" ||
    event.isComposing ||
    event.keyCode === 229 ||
    event.shiftKey ||
    event.altKey
  )
    return;
  const modified = event.metaKey || event.ctrlKey;
  if (!enterSends && !modified) return;
  if (event.repeat) return "ignore";
  return enterSends && modified ? "alternate" : "send";
}
