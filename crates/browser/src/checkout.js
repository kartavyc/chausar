(() => {
  const checkText = /\b(?:verify (?:your (?:identity|payment|card)|(?:that )?you(?: are|'re) human)|authenticate (?:yourself|your payment)|complete (?:the |your )?security check|i(?:'m| am) not a robot|enter (?:the |your )?(?:verification |security |authentication |one[ -]time )?code|(?:verification|authentication|security) code|one[ -]time (?:password|code)|approve (?:this |the |your )?payment (?:in|on)|3[ -]?d secure (?:challenge|verification|authentication))\b|ओटीपी|सत्यापन कोड|अपनी पहचान सत्यापित/i;
  const checkField = /\b(?:otp|one[ _-]time[ _-](?:code|password)|verification[ _-]code|authentication[ _-]code)\b|ओटीपी|सत्यापन कोड/i;
  const checkFrame = /(?:recaptcha|hcaptcha\.com|challenges\.cloudflare\.com|arkoselabs|funcaptcha|captcha|(?:3ds|3d-secure)[/_-](?:challenge|verification))/i;
  const merchant = /^(?:merchant|payee|seller|व्यापारी)[: ][^\p{N}]+$/iu;
  const amount = /^(?:total(?: amount)?|amount(?: due| to pay)?|कुल)[: ].*(?:[₹£€]|\b(?:INR|USD|EUR|GBP|Rs)\b|US\$)/i;
  const block = "h1,h2,h3,h4,h5,h6,p,div,li,td,th,dt,dd,label,button,section";
  const omit = "input,textarea,select,option,[contenteditable]:not([contenteditable=false]),script,style,noscript";
  const result = { verification: false, details: [] };
  const visible = (node) => node?.getClientRects().length && node.ownerDocument.defaultView.getComputedStyle(node).visibility === "visible";
  const inspect = (doc, depth) => {
    if (!doc.body) return;
    for (const field of doc.querySelectorAll("input, [role=textbox]")) {
      if (!visible(field)) continue;
      const label = ["aria-label", "name", "id", "placeholder"].map(attr => field.getAttribute(attr)).join(" ");
      result.verification ||= field.getAttribute("autocomplete")?.split(/\s+/).includes("one-time-code") === true ||
        field.getAttribute("type") === "password" || checkField.test(label);
    }
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    const lines = new Map();
    let node;
    for (let n = 0; n < 4000 && (node = walker.nextNode()); n++) {
      const parent = node.parentElement;
      if (!visible(parent) || parent.closest(omit)) continue;
      const line = node.textContent.trim().slice(0, 240);
      if (!line) continue;
      const group = parent.closest(block) || parent;
      const text = lines.get(group);
      lines.set(group, text ? (text + " " + line).slice(0, 240) : line);
    }
    for (const line of lines.values()) {
      if (checkText.test(line)) result.verification = true;
      else if (line.length <= 100 && (merchant.test(line) || amount.test(line)) && result.details.length < 32) {
        result.details.push(line);
      }
    }
    for (const frame of doc.querySelectorAll("iframe,frame")) {
      if (!visible(frame)) continue;
      result.verification ||= checkFrame.test(frame.getAttribute("src") || "");
      if (depth < 3 && frame.contentDocument) inspect(frame.contentDocument, depth + 1);
    }
  };
  if (!document.body) return null;
  inspect(document, 0);
  return result;
})()
