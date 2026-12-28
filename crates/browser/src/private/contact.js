function contactField(origin, field, value, expires) {
  function findField() {
    if (window !== top || !isSecureContext || window.origin !== origin ||
        location.origin !== origin || document.visibilityState !== "visible") return null;
    const node = document.activeElement;
    const allowedTypes = field === "email" ? ["email", "text"]
      : field === "tel" ? ["tel", "text"] : ["text"];
    if (!(node instanceof HTMLInputElement) || node.getRootNode() !== document ||
        !allowedTypes.includes(node.type) || node.matches(":disabled,[readonly],[aria-disabled='true']") ||
        node.closest("[hidden],[inert],[aria-hidden='true']") || node.value !== "" ||
        node.getAttribute("autocomplete")?.trim().toLowerCase() !== field ||
        !node.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) {
      return null;
    }
    const form = node.form;
    if (!form || new URL(form.action).origin !== origin ||
        Array.from(form.elements).some((item) =>
          item.type === "password" ||
          /(?:^|\s)(?:username|current-password|new-password|one-time-code|cc-[a-z-]+)(?:\s|$)/i
            .test(item.getAttribute("autocomplete") ?? "")
        )) return null;
    const rect = node.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    if (rect.width < 1 || rect.height < 1 || x < 0 || y < 0 || x >= innerWidth || y >= innerHeight ||
        document.elementFromPoint(x, y) !== node) return null;
    return node;
  }

  const node = findField();
  if (expires === undefined) return node;
  if (!node || node !== this || Date.now() >= expires ||
      (node.maxLength >= 0 && value.length > node.maxLength)) return false;

  // Check browser value normalization on a detached input. A refused fill
  // leaves the page untouched. The owner submits the form themselves.
  const check = document.createElement("input");
  check.type = node.type;
  check.value = value;
  if (check.value !== value) return false;
  node.value = value;
  return true;
}
