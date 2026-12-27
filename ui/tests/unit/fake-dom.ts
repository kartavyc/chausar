/** Enough of a document for React to mount into, with the one browser rule these tests
 * are about: taking the focused element away leaves focus on the body. No layout. */
type Listener = (event: unknown) => void;

export class Node {
  parentNode: Element | null = null;
  constructor(
    public nodeType: number,
    public ownerDocument: Document,
  ) {}
  contains(other: Node | null): boolean {
    for (let n = other; n; n = n.parentNode) if (n === this) return true;
    return false;
  }
  get nextSibling(): Node | null {
    const all = this.parentNode?.childNodes;
    return all?.[all.indexOf(this) + 1] ?? null;
  }
}

class Text extends Node {
  constructor(
    public nodeValue: string,
    document: Document,
  ) {
    super(3, document);
  }
  get textContent() {
    return this.nodeValue;
  }
}

export class Element extends Node {
  childNodes: Node[] = [];
  attributes = new Map<string, string>();
  listeners: { type: string; listener: Listener; capture: boolean }[] = [];
  style = { setProperty() {} };
  namespaceURI = "http://www.w3.org/1999/xhtml";
  scrollTop = 0;
  scrollLeft = 0;
  constructor(
    public tagName: string,
    document: Document,
  ) {
    super(1, document);
  }
  get nodeName() {
    return this.tagName;
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  get lastChild() {
    return this.childNodes.at(-1) ?? null;
  }
  get textContent(): string {
    return this.childNodes.map((n) => (n as Element).textContent).join("");
  }
  set textContent(value: string) {
    while (this.firstChild) this.removeChild(this.firstChild);
    if (value) this.appendChild(new Text(String(value), this.ownerDocument));
  }
  appendChild(child: Node) {
    return this.insertBefore(child, null);
  }
  insertBefore(child: Node, before: Node | null) {
    child.parentNode?.removeChild(child);
    const at = before ? this.childNodes.indexOf(before) : this.childNodes.length;
    this.childNodes.splice(at, 0, child);
    child.parentNode = this;
    return child;
  }
  removeChild(child: Node) {
    if (child.contains(this.ownerDocument.activeElement))
      this.ownerDocument.activeElement = this.ownerDocument.body;
    this.childNodes.splice(this.childNodes.indexOf(child), 1);
    child.parentNode = null;
    return child;
  }
  setAttribute(name: string, value: unknown) {
    this.attributes.set(name, String(value));
  }
  removeAttribute(name: string) {
    this.attributes.delete(name);
  }
  getAttribute(name: string) {
    return this.attributes.get(name) ?? null;
  }
  addEventListener(type: string, listener: Listener, options?: boolean | { capture?: boolean }) {
    const capture = typeof options === "boolean" ? options : !!options?.capture;
    this.listeners.push({ type, listener, capture });
  }
  removeEventListener() {}
  focus() {
    const can = this.attributes.has("tabindex") || ["BUTTON", "INPUT", "TEXTAREA"].includes(this.tagName);
    if (can && this.ownerDocument.body.contains(this)) this.ownerDocument.activeElement = this;
  }
  getBoundingClientRect() {
    return { left: 0, top: 0, width: 1280, height: 800 };
  }
  find(match: (e: Element) => boolean): Element[] {
    const inside = this.childNodes.flatMap((n) => (n instanceof Element ? n.find(match) : []));
    return match(this) ? [this, ...inside] : inside;
  }
}

export class Document extends EventTarget {
  nodeType = 9;
  hidden = false;
  body: Element = new Element("BODY", this);
  documentElement: Element = new Element("HTML", this);
  activeElement: Element = this.body;
  defaultView: unknown = null;
  constructor() {
    super();
    this.documentElement.appendChild(this.body);
  }
  createElement(tag: string) {
    return new Element(tag.toUpperCase(), this);
  }
  createElementNS(_: string, tag: string) {
    return this.createElement(tag);
  }
  createTextNode(text: string) {
    return new Text(text, this);
  }
}

/** Deliver an event the way a browser would: to React's listeners on the root container. */
export function dispatch(root: Element, target: Element, type: string, init: object = {}) {
  const event = {
    type,
    target,
    bubbles: true,
    defaultPrevented: false,
    timeStamp: 1,
    preventDefault() {
      this.defaultPrevented = true;
    },
    stopPropagation() {},
    getModifierState: () => false,
    ...init,
  };
  if (!root.contains(target)) return event;
  for (const capture of [true, false])
    for (const x of root.listeners) if (x.type === type && x.capture === capture) x.listener(event);
  return event;
}
