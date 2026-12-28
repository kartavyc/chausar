function(){
  const e = this && this.nodeType ? (this.nodeType === 1 ? this : this.parentElement) : null;
  let doc = (e && e.ownerDocument) || document;
  let win = doc.defaultView || window;
  const up = x => x.parentElement || (x.getRootNode && x.getRootNode().host) || null;
  const rel = (a, b) => { for (let x = a; x; x = up(x)) if (x === b) return true; for (let x = b; x; x = up(x)) if (x === a) return true; return false; };
  const body = doc.body || doc.documentElement;
  const rgb = s => { const m = /rgba?\(\s*([\d.]+)[ ,]+([\d.]+)[ ,]+([\d.]+)(?:[ ,\/]+([\d.]+%?))?/.exec(s || ''); if (!m) return null; let a = m[4] === undefined ? 1 : (m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4])); return [+m[1], +m[2], +m[3], a]; };
  const back = el => { for (let x = el; x; x = up(x)) { const cs = win.getComputedStyle(x); if (cs.backgroundImage && cs.backgroundImage !== 'none') return null; const c = rgb(cs.backgroundColor); if (c && c[3] > 0.9) return c; } return [255, 255, 255, 1]; };
  const blocks = new Map();
  const blockOf = el => { for (let x = el; x; x = up(x)) { const d = win.getComputedStyle(x).display; if (!/^(inline|inline-block|contents|inline-flex)$/.test(d)) { if (!blocks.has(x)) blocks.set(x, blocks.size + 1); return blocks.get(x); } } return 0; };
  const seesAt = (el, b, own) => {
    if (!el) return [false, 'not on the page'];
    for (let x = el; x && x !== doc.documentElement; x = up(x)) {
      const cs = win.getComputedStyle(x);
      if (cs.display === 'none') return [false, 'not displayed'];
      if (cs.visibility === 'hidden' || cs.visibility === 'collapse') return [false, 'hidden'];
      if (parseFloat(cs.opacity) < 0.1) return [false, 'clear'];
      if (x.hidden) return [false, 'hidden'];
      if (/inset\(\s*(50|100)%/.test(cs.clipPath || '') || /rect\(\s*0(px)?[ ,]+0(px)?[ ,]+0(px)?[ ,]+0(px)?\s*\)/.test(cs.clip || '')) return [false, 'clipped away'];
      if ((cs.overflow === 'hidden' || cs.overflowX === 'hidden') && (x.clientWidth === 0 || x.clientHeight === 0) && x !== el) return [false, 'in a box with no size'];
    }
    const cs = own || win.getComputedStyle(el);
    if (cs.display === 'none') return [false, 'not displayed'];
    if (cs.visibility === 'hidden') return [false, 'hidden'];
    if (parseFloat(cs.opacity) < 0.1) return [false, 'clear'];
    if (parseFloat(cs.fontSize) < 6) return [false, 'too small to read'];
    if (b.width < 2 || b.height < 2) return [false, 'no size'];
    const sx = win.scrollX || 0, sy = win.scrollY || 0;
    const W = Math.max(doc.documentElement.scrollWidth, win.innerWidth), H = Math.max(doc.documentElement.scrollHeight, win.innerHeight);
    if (b.right + sx <= 0 || b.bottom + sy <= 0 || b.left + sx >= W || b.top + sy >= H) return [false, 'off the page'];
    const fg = rgb(cs.color), bg = back(el);
    if (fg && bg && fg[3] > 0.5 && Math.abs(fg[0] - bg[0]) < 14 && Math.abs(fg[1] - bg[1]) < 14 && Math.abs(fg[2] - bg[2]) < 14) return [false, 'the colour of what is behind it'];
    if (fg && fg[3] < 0.1) return [false, 'clear'];
    const cx = b.left + b.width / 2, cy = b.top + b.height / 2;
    if (cx >= 0 && cy >= 0 && cx < win.innerWidth && cy < win.innerHeight) { const top = doc.elementFromPoint(cx, cy); if (top && !rel(top, el) && win.getComputedStyle(top).visibility !== 'hidden') return [false, 'covered by something else']; }
    return [true, ''];
  };
  // Fonts a page brought with it: what they draw for a character need not be that character.
  const webFonts = new Set();
  try { doc.fonts.forEach(f => { if (f.status === 'loaded' || f.status === 'loading') webFonts.add(String(f.family).replace(/^["']|["']$/g, '').toLowerCase()); }); } catch (_) {}
  const fontOf = cs => {
    const fams = String(cs.fontFamily || '').split(',').map(f => f.trim().replace(/^["']|["']$/g, '').toLowerCase());
    const w = fams.find(f => webFonts.has(f));
    if (w) return 'the font "' + w + '"';
    if (/\b(ss\d\d|salt|cv\d\d|dlig|swsh|nalt|zero)\b/i.test(cs.fontFeatureSettings || '')) return 'a font feature that swaps characters';
    return '';
  };
  const canvasCx = doc.createElement('canvas').getContext('2d');
  const measure = (t, cs) => { try { canvasCx.font = cs.font || (cs.fontSize + ' ' + cs.fontFamily); return canvasCx.measureText(t).width; } catch (_) { return t.length * parseFloat(cs.fontSize) * 0.55; } };
  // What a style sheet writes with `content`: strings and attributes we can read, anything else is
  // something that cannot be read.
  const contentText = (el, c) => {
    if (!c || c === 'none' || c === 'normal') return null;
    const toks = c.match(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|attr\([^)]*\)|\S+/g) || [];
    let out = '';
    for (const t of toks) {
      if (/^["']/.test(t)) out += t.slice(1, -1).replace(/\\([0-9a-f]{1,6}) ?/gi, (_, h) => String.fromCodePoint(parseInt(h, 16))).replace(/\\(.)/g, '$1');
      else if (/^attr\(/.test(t)) out += el.getAttribute(t.slice(5, -1).trim()) || '';
      else return '¦';
    }
    return out;
  };
  const TOTAL = /total|payable|amount|to pay|you pay|due|price|cost|fee|charge|tax|gst|vat|delivery|shipping|discount|rupee|rs\.?|inr|usd|eur|gbp|dollar|[₹$€£]|कुल|रुपय|કુલ|રૂ/i;
  const textNodes = (root) => { const out = []; const walk = (r) => { const w = doc.createTreeWalker(r, 4); for (let n = w.nextNode(); n; n = w.nextNode()) out.push(n); for (const x of (r.querySelectorAll ? r.querySelectorAll('*') : [])) if (x.shadowRoot) walk(x.shadowRoot); }; walk(root); return out; };
  const allEls = (root) => { const out = []; const walk = (r) => { for (const x of (r.querySelectorAll ? r.querySelectorAll('*') : [])) { out.push(x); if (x.shadowRoot) walk(x.shadowRoot); } }; walk(root); return out; };
  const items = (root, onlyRelevant, cap) => {
    const out = []; const nodes = textNodes(root);
    for (const n of nodes) {
      if (out.length >= cap) { out.cut = true; break; }
      const p = n.parentElement; if (!p || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TEXTAREA|OPTION)$/.test(p.tagName)) continue;
      const t = n.nodeValue.replace(/\s+/g, ' ').trim(); if (!t) continue;
      if (onlyRelevant && !/[0-9]/.test(t) && !TOTAL.test(t) && t.length > 24) continue;
      if (t.length > 400) out.cut = true;
      const rg = doc.createRange(); rg.selectNodeContents(n);
      const b = rg.getBoundingClientRect(); const rects = [...rg.getClientRects()];
      const cs = win.getComputedStyle(p);
      const [seen, why] = seesAt(p, b, cs);
      const tops = new Set(rects.map(r => Math.round(r.top / Math.max(1, parseFloat(cs.fontSize) * 0.6))));
      const bidi = /override/.test(cs.unicodeBidi || '') || cs.direction === 'rtl' || p.closest('[dir=rtl]');
      out.push({ t: (bidi && /[0-9]/.test(t) ? '¦' : '') + t.slice(0, 400), seen, why, block: blockOf(p), l: b.left, r: b.right, tp: b.top, bt: b.bottom, fs: parseFloat(cs.fontSize) || 16, tall: tops.size > 1, font: fontOf(cs), alone: false, lead: /^\s/.test(n.nodeValue), trail: /\s$/.test(n.nodeValue) });
    }
    // Text the style sheet writes before and after an element.
    const every = allEls(root); if (every.length > 8000) out.cut = true; const els = every.slice(0, 8000);
    for (const el of els) {
      if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD)$/.test(el.tagName)) continue;
      for (const which of ['::before', '::after']) {
        const pcs = win.getComputedStyle(el, which);
        const txt = contentText(el, pcs.content);
        if (txt === null || !txt.trim()) continue;
        const rg = doc.createRange(); rg.selectNodeContents(el);
        const rs = [...rg.getClientRects()].filter(r => r.width > 0 || r.height > 0);
        const eb = el.getBoundingClientRect();
        const fs = parseFloat(pcs.fontSize) || 16; const wd = measure(txt, pcs);
        const block = pcs.display === 'block' || pcs.display === 'flex' || pcs.display === 'grid' || pcs.position === 'absolute' || pcs.float !== 'none';
        let l, r, tp, bt;
        if (block || !rs.length) { l = eb.left; r = eb.left + wd; tp = which === '::before' ? eb.top : eb.bottom - fs * 1.2; bt = tp + fs * 1.2; }
        else if (which === '::after') { const x = rs[rs.length - 1]; l = x.right; r = l + wd; tp = x.top; bt = x.bottom; }
        else { const x = rs[0]; r = x.left; l = r - wd; tp = x.top; bt = x.bottom; }
        const eb2 = { left: l, right: r, top: tp, bottom: bt, width: r - l, height: bt - tp };
        const [seen, why] = seesAt(el, eb2, pcs);
        if (onlyRelevant && !/[0-9]/.test(txt) && !TOTAL.test(txt) && txt.length > 24) continue;
        if (txt.length > 400) out.cut = true;
        const item = { t: txt.replace(/\s+/g, ' ').trim().slice(0, 400), seen, why: seen ? '' : why, block: blockOf(el), l, r, tp, bt, fs, tall: false, font: fontOf(pcs), alone: block, pseudo: true, el: which === '::before' ? [el, 0] : [el, 1] };
        if (item.t) { item.pos = which; out.push(item); }
      }
    }
    return out;
  };
  // Reading order, the way the page is laid out: text whose boxes touch on a line is one piece of
  // text, whatever elements hold it. Hidden text is kept apart, with why.
  const lay = (its) => {
    const lines = []; const seenIts = its.filter(i => i.seen);
    const sorted = seenIts.map((i, k) => [i, k]).sort((a, b) => (a[0].tp + a[0].bt) / 2 - (b[0].tp + b[0].bt) / 2 || a[1] - b[1]).map(x => x[0]);
    for (const i of sorted) {
      const h = Math.max(1, i.bt - i.tp);
      const ln = (i.tall || i.alone) ? null : lines.find(L => !L.alone && !L.tall && Math.min(i.bt, L.bt) - Math.max(i.tp, L.tp) >= 0.5 * Math.min(h, L.bt - L.tp));
      if (ln) { ln.its.push(i); ln.tp = Math.min(ln.tp, i.tp); ln.bt = Math.max(ln.bt, i.bt); }
      else lines.push({ its: [i], tp: i.tp, bt: i.bt, alone: i.tall || i.alone, tall: i.tall });
    }
    lines.sort((a, b) => a.tp - b.tp);
    const out = [];
    for (const L of lines) {
      L.its.sort((a, b) => a.l - b.l);
      let text = '', prev = null;
      for (const c of L.its) {
        if (prev) {
          const gap = c.l - prev.r, fs = Math.max(prev.fs, c.fs);
          let glue = gap < 0.12 * fs && !prev.trail && !c.lead ? '' : gap < 2 * fs ? ' ' : '\t';
          if (glue === '') {
            // Small, raised or lowered digits: cents when two digits stand raised and small, else a reading we do not make.
            const ph = Math.max(1, prev.bt - prev.tp), ch = Math.max(1, c.bt - c.tp);
            const dy = ((prev.tp + prev.bt) - (c.tp + c.bt)) / 2;
            const small = c.fs < prev.fs * 0.92, raised = dy > 0.12 * ph, lowered = dy < -0.12 * ph;
            const dig = /^[0-9]+$/.test(c.t);
            if (dig && (small || raised || lowered)) glue = (small && raised && !lowered && c.t.length <= 2 && /[0-9]$/.test(prev.t)) ? '.' : '¦';
            else if (prev.fs < c.fs * 0.92 && /[0-9]$/.test(prev.t) && /^[0-9]/.test(c.t)) glue = '¦';
          }
          text += glue;
        }
        text += c.t; prev = c;
      }
      out.push({ text, seen: true, why: '', block: L.its[0].block, fonts: [...new Set(L.its.map(i => i.font).filter(Boolean))], rect: [Math.min(...L.its.map(i => i.l)), L.tp, Math.max(...L.its.map(i => i.r)), L.bt] });
    }
    // Unseen text, joined by the part of the page it is in and why it is not seen.
    let last = null;
    for (const i of its.filter(i => !i.seen)) {
      if (last && last.block === i.block && last.why === i.why) last.text += ' ' + i.t;
      else { last = { text: i.t, seen: false, why: i.why, block: i.block }; out.push(last); }
    }
    out.cut = !!its.cut;
    return out;
  };
  const relevant = L => /[0-9]/.test(L.text) || TOTAL.test(L.text);
  // Whatever is drawn where the total is, and not written: pictures, canvases, video, fonts.
  const risks = (ls) => {
    const out = [];
    const media = [...doc.querySelectorAll('img,canvas,video,picture,object,embed,iframe,svg')].filter(m => !(m.closest && m.closest('svg') && m.tagName !== 'svg'));
    const bgs = [...[...doc.querySelectorAll('*')].slice(0, 6000)].filter(x => !(x.textContent || '').trim() && /url\(/.test(win.getComputedStyle(x).backgroundImage || ''));
    const seenLs = ls.filter(L => L.seen && L.rect);
    seenLs.forEach((L, k) => {
      const above = k > 0 ? seenLs[k - 1] : null;
      const total = TOTAL.test(L.text) || (above && TOTAL.test(above.text) && /[0-9]/.test(L.text)) || (/[0-9]/.test(L.text) && /[₹$€£]|\brs\b|\binr\b|\busd\b|\beur\b|\bgbp\b|rupee/i.test(L.text));
      if (!total) return;
      if (L.fonts.length) out.push('the total is drawn in ' + L.fonts.join(' and '));
      const [l, t, r, b] = L.rect;
      for (const m of media.concat(bgs)) {
        const mb = m.getBoundingClientRect();
        const big = m.tagName === 'svg' ? (mb.width >= 40 && mb.height >= 10) : (mb.width >= 6 && mb.height >= 6);
        if (!big || m.tagName === 'svg' && m.querySelector('text')) continue;
        const ov = Math.min(b, mb.bottom) - Math.max(t, mb.top);
        if (ov >= 0.3 * Math.min(b - t, mb.height) && mb.right > l - 40 && mb.left < r + 300) {
          const mt = bgs.includes(m) ? 'a picture' : ({ IMG: 'a picture', PICTURE: 'a picture', CANVAS: 'a canvas', VIDEO: 'a video', svg: 'a drawing', OBJECT: 'an embedded object', EMBED: 'an embedded object', IFRAME: 'an embedded page' })[m.tagName] || 'a picture';
          out.push(mt + ' stands where the total is');
        }
      }
    });
    for (const x of doc.querySelectorAll('*')) {
      if (x.localName.includes('-') && !x.shadowRoot && !(x.textContent || '').trim() && win.customElements && win.customElements.get(x.localName)) {
        const b = x.getBoundingClientRect(); if (b.width >= 10 && b.height >= 10) out.push('a part of the page that cannot be read (a closed component) stands on it');
      }
    }
    return [...new Set(out)];
  };
  const controlsOf = (fields, snapshot) => fields.slice(0, 400).map(x => {
    const t = (x.type || x.tagName || '').toLowerCase();
    if (/^(password|checkbox|radio|file|image|reset)$/.test(t)) return null;
    const v = x.tagName === 'SELECT' ? ((x.selectedOptions[0] && x.selectedOptions[0].text) || x.value) : (x.value !== undefined && x.value !== '' ? x.value : (x.textContent || ''));
    const p = x.closest('p,div,td,li,label,tr,section') || x.parentElement;
    const r = x.getBoundingClientRect();
    const name = String(x.name || x.id || x.getAttribute('aria-label') || '');
    if (name.length > 80 || String(v).length > 200) snapshot.cut = true;
    return { name: name.slice(0, 80), kind: t, value: String(v).slice(0, 200), near: String((p && p.innerText) || '').slice(0, 160), seen: t !== 'hidden' && win.getComputedStyle(x).display !== 'none' && r.width > 1 && r.height > 1 };
  }).filter(Boolean);
  // The whole page, its frames too: what cannot be entered is said.
  const readDoc = (d, depth) => {
    const sd = doc, sw = win; doc = d; win = d.defaultView;
    const bd = d.body || d.documentElement;
    const its = items(bd, true, 4000); const ls = lay(its);
    const fields = [...d.querySelectorAll('input,select,textarea,output,meter,progress')];
    const out = { lines: ls, risks: risks(ls), cut: !!its.cut || fields.length > 400 };
    out.controls = controlsOf(fields, out);
    for (const f of [...d.querySelectorAll('iframe,frame')]) {
      const fb = f.getBoundingClientRect(); const [vis] = seesAt(f, fb, null);
      if (!vis || fb.width < 20 || fb.height < 10) continue;
      let cd = null; try { cd = f.contentDocument; } catch (_) {}
      if (cd && cd.body && depth < 3) { const sub = readDoc(cd, depth + 1); out.lines.push(...sub.lines); out.risks.push(...sub.risks); out.cut = out.cut || sub.cut; out.controls.push(...sub.controls); }
      else out.risks.push('a frame that cannot be read stands on the page');
    }
    doc = sd; win = sw; return out;
  };
  let form = null, scope = body, kind = 'the page';
  if (e) {
    form = e.form || e.closest('form');
    const dlg = e.closest('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]');
    let start = dlg || form || e;
    kind = dlg ? 'the dialog' : form ? 'the form' : 'the part of the page around it';
    let x = start;
    while (x && x !== body && !/[0-9]/.test(x.innerText || '')) x = x.parentElement;
    scope = x || body;
    if (scope !== start && scope !== body) kind += ' and what stands around it';
    else if (scope === body && start !== body) kind += ' and the page around it';
  }
  const fields = [];
  const forms = new Set(); if (form) forms.add(form);
  for (const f of forms) for (const x of f.elements) {
    if (!x.name && !x.id) continue;
    const t = (x.type || x.tagName || '').toLowerCase();
    if (t === 'submit' || t === 'button' || t === 'reset' || t === 'image' || t === 'file') continue;
    const v = t === 'password' ? '' : (t === 'checkbox' || t === 'radio') ? String(x.checked) : String(x.value);
    const r = x.getBoundingClientRect();
    fields.push({ name: (x.name || x.id).slice(0, 80), kind: t, value: v.slice(0, 4000), seen: t !== 'hidden' && win.getComputedStyle(x).display !== 'none' && r.width > 1 && r.height > 1 });
  }
  const mailto = [...(scope.querySelectorAll ? scope.querySelectorAll('a[href^="mailto:"],a[href^="tel:"]') : [])].map(a => a.getAttribute('href')).slice(0, 20);
  let typed = '';
  const ed = e && (e.isContentEditable || /^(INPUT|TEXTAREA)$/.test(e.tagName)) ? e : doc.activeElement;
  if (ed && ed.isContentEditable) typed = ed.innerText; else if (ed && /^(INPUT|TEXTAREA)$/.test(ed.tagName) && ed.type !== 'password') typed = ed.value;
  // Other sites that take part: a visible frame from another host, a form that goes to another host.
  const hostOf = u => { try { return new URL(u, location.href).host; } catch (_) { return ''; } };
  const hosts = new Set();
  for (const f of doc.querySelectorAll('iframe,frame')) { const b = f.getBoundingClientRect(); if (b.width >= 20 && b.height >= 10) { const h = hostOf(f.src || f.getAttribute('src') || ''); if (h && h !== location.host) hosts.add(h); } }
  if (form && form.action) { const h = hostOf(form.action); if (h && h !== location.host) hosts.add(h); }
  const sc = lay(items(scope, false, 4000));
  const whole = readDoc(doc, 0);
  const pg = whole.lines.filter(relevant);
  const strip = ({ text, seen, why, block }) => ({ text, seen, why, block });
  const cut = whole.cut || !!sc.cut || sc.length > 2000 || pg.length > 2000;
  return JSON.stringify({ scope: kind, pieces: sc.slice(0, 2000).map(strip), page: pg.slice(0, 2000).map(strip), risks: [...new Set(whole.risks)], cut, controls: whole.controls, hosts: [...hosts], fields, mailto, typed: String(typed).slice(0, 8000) });
}
