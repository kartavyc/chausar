type Space = { id: string; name: string; state?: string };
const key = (w: Space) => w.name.normalize("NFKC").trim().replace(/\s+/g, " ").toLowerCase();

// Names are editable and need not be unique. Shorten the random end of the id,
// not its clock prefix. The label must stay stable across device and list order.
export function workspaceName(w: Space, spaces: readonly Space[] = []) {
  const name = key(w);
  const matches = spaces.filter((x) => x.id !== w.id && x.state === w.state && key(x) === name);
  if (!matches.length) return w.name;
  let n = 4;
  while (n < w.id.length && matches.some((x) => x.id.slice(-n) === w.id.slice(-n))) n += 2;
  return w.id.slice(-n).toUpperCase() + " · " + w.name;
}
