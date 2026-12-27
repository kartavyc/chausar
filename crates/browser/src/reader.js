// Fixed expression for a Chrome isolated world. No page methods, HTML, hrefs, attribute
// labels, form values, remote requests or actions are returned to the caller.
(() => {
  const blocks = [];
  let left = 48000, visited = 0, truncated = false, words = "", level = 0;
  const skip = "script,style,template,noscript,iframe,object,embed,canvas,video,audio,svg,form,input,textarea,select,option,button,nav,aside,footer,dialog,[hidden],[inert],[contenteditable],[aria-hidden=true i],[role=navigation],[role=menu],[role=toolbar],[role=textbox],[role=search],[role=button]";
  const hidden = (el) => {
    if (el.matches(skip) || el.isContentEditable) return true;
    const s = getComputedStyle(el);
    return s.display === "none" || s.visibility !== "visible" || s.opacity === "0" ||
      s.contentVisibility === "hidden" || s.clipPath === "inset(50%)" ||
      (s.overflow === "hidden" && (el.clientHeight <= 1 || el.clientWidth <= 1));
  };
  const flush = () => {
    const text = words.trim().replace(/\s+/gu, " ");
    words = "";
    if (text) blocks.push({level, text});
    if (blocks.length >= 800) truncated = true;
  };
  const range = document.createRange();
  function visit(node, depth) {
    if (++visited > 20000 || depth > 96) { truncated = true; return; }
    if (node.nodeType === Node.TEXT_NODE) {
      const n = Math.min(node.length, left);
      const chunk = node.substringData(0, n);
      if (/\S/u.test(chunk)) {
        range.setStart(node, 0);
        range.setEnd(node, n);
        if (!range.getClientRects().length) return;
      }
      // Bound even a single huge text node, without splitting a Unicode pair.
      words += chunk.replace(/[\ud800-\udbff]$/, "");
      left -= n;
      if (n < node.length || !left) truncated = true;
      return;
    }
    if (!(node instanceof HTMLElement) || hidden(node)) return;
    if (node.localName === "br") { flush(); return; }
    const heading = /^h[1-6]$/.test(node.localName) ? Number(node.localName[1]) : 0;
    const boundary = heading || !["inline", "inline-block", "contents"].includes(getComputedStyle(node).display);
    const previous = level;
    if (boundary) flush();
    if (heading) level = heading;
    for (let child = node.firstChild; child && !truncated; child = child.nextSibling) visit(child, depth + 1);
    if (boundary) flush();
    level = previous;
  }
  // Prefer the main landmark. Keep sibling articles on indexes and fall back on the body.
  const body = document.body;
  let root = document.querySelector('main, [role="main"]');
  if (!root && document.getElementsByTagName("article").length === 1) root = document.querySelector("article");
  let depth = 0;
  for (let p = root; p; p = p.parentElement) {
    if (++depth > 96 || hidden(p)) { root = null; break; }
  }
  if (body && !hidden(document.documentElement)) {
    visit(root ?? body, 0);
    flush();
    if (root && !blocks.length && !truncated) { visit(body, 0); flush(); }
  }
  return { blocks, truncated };
})()
