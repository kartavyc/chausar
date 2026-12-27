#!/usr/bin/env python3
"""Every call written out in Rust, `"area.name", json!({...})`, uses only fields its operation knows.

The engine refuses a field that an operation does not know, so one too many breaks the call, and
only when it runs. Reads the operations from ui/src/contracts.ts, or from the file given.
    python3 scripts/known-fields.py [contracts.ts]
"""
import glob
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent
contracts = open(sys.argv[1] if len(sys.argv) > 1 else root / "ui/src/contracts.ts").read()
types = {
    m.group(1): re.sub(r"/\*\*.*?\*/", "", m.group(2), flags=re.S).strip()
    for m in re.finditer(r"^export (?:type|interface) (\w+)(?: =)? ?(.*?)(?=^export |\Z)", contracts, re.M | re.S)
}


def fields(name, seen=()):
    """The field names of a type, or None when it takes any."""
    body = types.get(name)
    if body is None or name in seen or body.startswith("Record<") or body.rstrip(";") in ("unknown", "{}"):
        return None
    out, depth, i, at_name = set(), 0, 0, False
    while i < len(body):
        c = body[i]
        word = re.match(r'"([^"]*)"|([A-Za-z_]\w*)', body[i:])
        if word:
            w = word.group(1) if word.group(1) is not None else word.group(2)
            i += word.end()
            if depth == 1 and at_name and re.match(r"\??\s*:", body[i:]):
                out.add(w)
                at_name = False
            elif depth == 0 and word.group(2) and (w in types or w == "Record"):
                more = fields(w, (*seen, name))
                if more is None:
                    return None
                out |= more
            continue
        # Parentheses group alternatives in ({a: T} | {b: U}) & {common: V}.
        # Only groups outside every object are transparent. Nested fields stay nested.
        if c in "()" and depth == 0:
            i += 1
            continue
        if c in "{[(<":
            depth += 1
            at_name = c == "{" and depth == 1
        elif c in "}])>":
            depth -= 1
        elif c == ";" and depth == 1:
            at_name = True
        i += 1
    return out


def keys(s, i):
    """The names at the top of the object that opens right before `i`."""
    out, depth, at_name = [], 1, True
    while depth:
        c = s[i]
        if c == '"':
            end = i + 1
            while s[end] != '"':
                end += 2 if s[end] == "\\" else 1
            if depth == 1 and at_name and re.match(r"\s*:", s[end + 1 :]):
                out.append(s[i + 1 : end])
                at_name = False
            i = end
        elif s.startswith("//", i):
            i = s.index("\n", i)
        elif c in "{[(":
            depth += 1
        elif c in "}])":
            depth -= 1
        elif c == "," and depth == 1:
            at_name = True
        i += 1
    return out


known = {
    m.group(1): fields(m.group(2)) for m in re.finditer(r'^  "([a-z_]+\.[a-z_]+)": \{ input: (\w+);', contracts, re.M)
}
call = re.compile(r'"([a-z_]+\.[a-z_]+)"\s*(?:\.into\(\)|\.to_string\(\))?\s*,\s*&?json!\(\s*\{')
looked, wrong = 0, []
for path in sorted(glob.glob(str(root / "crates/*/src/**/*.rs"), recursive=True)):
    s = open(path).read()
    for m in call.finditer(s):
        if known.get(m.group(1)) is None:
            continue
        looked += 1
        extra = [k for k in keys(s, m.end()) if k not in known[m.group(1)]]
        if extra:
            line = s[: m.start()].count("\n") + 1
            wrong.append(f"{pathlib.Path(path).relative_to(root)}:{line} {m.group(1)} does not know {', '.join(extra)}")
if len(known) < 100 or looked < 50:
    sys.exit(f"Only {len(known)} operations and {looked} calls found: this check no longer reads the code.")
print("\n".join(wrong) or f"{looked} calls, {len(known)} operations: every field is known.")
sys.exit(bool(wrong))
