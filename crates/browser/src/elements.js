// Runs in the top frame's isolated world. Return actual nodes to Chrome, never selectors or
// page HTML to the client. The page sees no marker, focus change, input event or user note.
(() => {
  const nodes = [], items = [];
  const field = 'input, select, textarea, option, output, label, [contenteditable], [role="textbox" i], [role="searchbox" i], [role="combobox" i], [role="spinbutton" i], iframe, object, embed, [autocomplete]';
  const omit = field + ', [hidden], [inert], [aria-hidden="true" i]';
  const choices = 'a[href],button,summary,h1,h2,h3,h4,h5,h6,p,li,td,th,img,[role="link"],[role="button"],[role="tab"],[role="heading"],[role="menuitem"],[role="img"]';
  const privateField = 'input[type=password i], [autocomplete*="password" i], [autocomplete*="one-time-code" i], [autocomplete*="cc-" i]';
  const width = innerWidth, height = innerHeight;
  const clean = s => (s ?? "").replace(/[\u202a-\u202e\u2066-\u2069]/g, "").replace(/\s+/gu, " ").trim();
  let visited = 0, truncated = false;
  for (const el of document.querySelectorAll(choices)) {
    if (++visited > 5000 || items.length >= 100) { truncated = true; break; }
    if (el.closest(omit) || el.isContentEditable || el.querySelector(field) ||
        el.closest("form")?.querySelector(privateField) || (el.closest("a,button") && !el.matches("a,button"))) continue;
    if (!el.checkVisibility({opacityProperty:true, visibilityProperty:true, contentVisibilityAuto:true})) continue;
    const r = el.getBoundingClientRect();
    const x = Math.max(0, r.left), y = Math.max(0, r.top);
    const w = Math.min(width, r.right) - x, h = Math.min(height, r.bottom) - y;
    if (w < 3 || h < 3) continue;
    const top = document.elementFromPoint(x + w/2, y + h/2);
    if (!top || !el.contains(top) || (top.closest(choices) !== el && !el.matches("a,button"))) continue;
    const label = clean(el.innerText) || clean(el.getAttribute("aria-label")) ||
      (el.matches("img") ? clean(el.getAttribute("alt")) : "");
    if (!label || label.length > 4096) continue;
    // Prefer the actual control over an identically labelled paragraph around it.
    const child = el.querySelector("a[href],button");
    if (child && clean(child.innerText) === label) continue;
    // Include the destination in the comparison without showing or saving it in the draft.
    const destination = el.href || el.formAction || el.currentSrc || "";
    if (typeof destination !== "string" || destination.length > 8192) continue;
    nodes.push(el);
    items.push({label, destination, rect:[x/width, y/height, w/width, h/height]});
  }
  return [JSON.stringify({items, truncated}), ...nodes];
})()
