// Runs in the top frame's isolated world. Return actual nodes to Chrome. The page
// sees no marker, focus change, input event or user note.
(() => {
  const nodes = [], items = [];
  const field = 'input, select, textarea, option, output, label, [contenteditable], [role="textbox" i], [role="searchbox" i], [role="combobox" i], [role="spinbutton" i], iframe, object, embed, [autocomplete]';
  const omit = field + ', form, [role="form" i], dialog, [role="dialog" i], [hidden], [inert], [aria-hidden="true" i], [data-private], [data-sensitive], [data-redact]';
  const choices = 'a[href],button,summary,h1,h2,h3,h4,h5,h6,p,li,td,th,img,[role="link"],[role="button"],[role="tab"],[role="heading"],[role="menuitem"],[role="img"]';
  const neighbors = 'h1,h2,h3,h4,h5,h6,p,blockquote,figcaption,caption,li,td,th';
  const surfaces = /\b(?:sign[\s_-]*(?:in|up)|log[\s_-]*(?:in|on)|auth|oauth|sso|mfa|otp|password|passcode|2fa|checkout|payments?|billing|wallet|banking|private|sensitive|medical|inbox|account|profile|credentials?)\b/iu;
  const secrets = /private key-----|\b(?:token|secret|password|passcode|api[ _-]?key|authorization|cookie|pin|cvv|cvc)\s*(?:[:=]|\sis\s)\s*\S+|\b(?:bearer\s+|sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[\w.-]{10,}|\b(?:https?:\/\/|www\.)\S+|[\w.+-]+@[\w.-]+\.[a-z]{2,}|\d(?:[ .()-]*\d){8,}|[\u0000\u202a-\u202e\u2066-\u2069]/iu;
  const sensitiveWords = /\b(?:pay now|buy now|place (?:your |the )?order|complete purchase|card number|security code|one.time (?:code|password)|social security|routing number|account number)\b|भुगतान करें|कार्ड नंबर|वन टाइम पासवर्ड/u;
  const width = innerWidth, height = innerHeight;
  const clean = s => (s ?? "").replace(/\s+/gu, " ").trim();
  const safe = s => !secrets.test(s) && !sensitiveWords.test(s.toLowerCase());
  const bounded = (s, n) => s.length <= n ? s : s.slice(0, n - 1).replace(/[\ud800-\udbff]$/, "") + "…";
  const visible = el => el.checkVisibility({opacityProperty:true, visibilityProperty:true, contentVisibilityAuto:true});
  const privateElement = el => el.matches(omit) || el.isContentEditable ||
    ["id", "class", "aria-label", "data-testid"].some(name =>
      surfaces.test((el.getAttribute(name) ?? "").replace(/([a-z])([A-Z])/g, "$1 $2")));
  const privateTree = el => {
    for (let ancestor = el; ancestor; ancestor = ancestor.parentElement) {
      if (privateElement(ancestor)) return true;
    }
    return false;
  };
  const clipped = r => [
    Math.max(0, r.left), Math.max(0, r.top), Math.min(width, r.right), Math.min(height, r.bottom),
  ];

  // Visually rendered text only. Exclude hidden/protected subtrees, alternate labels,
  // control values and generated content. Refuse oversized blocks before shortening.
  function rendered(el) {
    const range = document.createRange();
    let words = "", visited = 0;
    function read(node, depth) {
      if (++visited > 120 || depth > 16 || words.length > 4096) return false;
      if (node.nodeType === Node.TEXT_NODE) {
        if (node.length > 4096) return false;
        if (!/\S/u.test(node.data)) {
          words += " ";
          return true;
        }
        range.selectNodeContents(node);
        const rects = Array.from(range.getClientRects());
        if (!rects.length) return true;
        // A partially hidden text node cannot be shared in full.
        if (rects.some(r => {
          if (r.left < 0 || r.top < 0 || r.right > width || r.bottom > height) return true;
          return !node.parentElement.contains(document.elementFromPoint(
            r.left + r.width / 2, r.top + r.height / 2,
          ));
        })) return true;
        words += node.data;
      } else if (node instanceof HTMLElement && !privateElement(node) && visible(node)) {
        if (node.matches("script,style,template,noscript")) return true;
        if (node.matches("br")) words += " ";
        for (let child = node.firstChild; child; child = child.nextSibling) {
          if (!read(child, depth + 1)) return false;
        }
      }
      return words.length <= 4096;
    }
    return read(el, 0) && safe(words) ? clean(words) : null;
  }

  function nearby(el, text) {
    const lines = [];
    // Consider only immediate siblings and one neutral wrapper, never a whole section.
    for (const side of ["previousElementSibling", "nextElementSibling"]) {
      const sibling = el[side] ?? (el.parentElement?.matches("div,li,td,th") ? el.parentElement[side] : null);
      if (!sibling?.matches(neighbors) || privateTree(sibling) || !visible(sibling) || sibling.querySelector(omit)) continue;
      const words = rendered(sibling);
      if (words && words !== text) lines.push(bounded(words, 120));
    }
    return [...new Set(lines)].join("\n");
  }

  // This rule applies even if a checkout has not triggered the managed browser's hold.
  const address = new URL(location.href);
  const route = decodeURIComponent(address.pathname + address.hash);
  const privateQuery = [...address.searchParams.keys()].some(key => /^(?:access_token|code|otp|password|session|token)$/i.test(key));
  if (address.username || address.password || privateQuery ||
      surfaces.test(address.hostname + " " + route + " " + document.title)) {
    return [JSON.stringify({items, truncated: false})];
  }

  let visited = 0, truncated = false;
  for (const el of document.querySelectorAll(choices)) {
    if (++visited > 5000 || items.length >= 100) { truncated = true; break; }
    if (privateTree(el) || el.form || el.querySelector(omit) ||
        (el.closest("a,button") && !el.matches("a,button")) || !visible(el)) continue;
    const [x, y, right, bottom] = clipped(el.getBoundingClientRect());
    const w = right - x, h = bottom - y;
    if (w < 3 || h < 3) continue;
    const top = document.elementFromPoint(x + w/2, y + h/2);
    if (!top || !el.contains(top) || (top.closest(choices) !== el && !el.matches("a,button"))) continue;
    const text = rendered(el);
    if (text === null) continue;
    const label = text || clean(el.getAttribute("aria-label")) ||
      (el.matches("img") ? clean(el.getAttribute("alt")) : "");
    if (!label || label.length > 4096 || !safe(label)) continue;
    const child = el.querySelector("a[href],button");
    if (child && rendered(child) === label) continue;
    // Only the opaque freshness stamp uses the destination.
    const destination = el.href || el.formAction || el.currentSrc || "";
    if (typeof destination !== "string" || destination.length > 8192) continue;
    const excerpt = text ? {text:bounded(text, 160), nearby:nearby(el, text)} : null;
    nodes.push(el);
    items.push({label, destination, rect:[x/width, y/height, w/width, h/height], excerpt});
  }
  return [JSON.stringify({items, truncated}), ...nodes];
})()
