// Only a boolean leaves this isolated world. A controlled input can mirror every
// keystroke into its default, so even apparently prefilled text may be a draft.
(() => {
  const roots = [document];
  const privateField = '[autocomplete*="password" i], [autocomplete*="one-time-code" i], [autocomplete*="cc-" i]';
  const textTypes = new Set(["text", "search", "email", "url", "tel", "number"]);
  while (roots.length) {
    const nodes = document.createTreeWalker(roots.pop(), NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    for (let node; (node = nodes.nextNode());) {
      if (node.nodeType === Node.TEXT_NODE) {
        const parent = node.parentElement;
        if (node.length && parent?.isContentEditable && !parent.closest(privateField)) return true;
        continue;
      }
      if (node.shadowRoot) roots.push(node.shadowRoot);
      if (node instanceof HTMLInputElement && node.type === "file" && node.files?.length) return true;
      if (node instanceof HTMLMediaElement && !node.paused && !node.ended) return true;
      if (node instanceof HTMLInputElement && ["checkbox", "radio"].includes(node.type) && node.checked !== node.defaultChecked) return true;
      if (node instanceof HTMLSelectElement && Array.from(node.options).some(o => o.selected !== o.defaultSelected && (node.multiple || node.size > 1 || o.defaultSelected || o.index !== 0))) return true;
      if (node instanceof HTMLTextAreaElement || (node instanceof HTMLInputElement && textTypes.has(node.type))) {
        if (!node.readOnly && !node.matches(":disabled") && !node.matches(privateField) && node.value.length > 0) return true;
      }
    }
  }
  return false;
})()
