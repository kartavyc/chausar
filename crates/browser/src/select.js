function(values) {
  if (this.tagName !== "SELECT" || !this.isConnected || this.matches(":disabled") ||
      !values.length || (!this.multiple && values.length !== 1)) return false;
  // Resolve every option before changing any of them. An invalid choice must
  // never fire an input/change handler (some sites submit immediately).
  const options = Array.from(this.options);
  const chosen = new Set();
  for (const value of values) {
    const matches = options.filter(o =>
      o.value === value || o.label.trim() === value || o.text.trim() === value);
    if (matches.length !== 1 || matches[0].matches(":disabled") || chosen.has(matches[0])) return false;
    chosen.add(matches[0]);
  }
  for (const option of options) option.selected = chosen.has(option);
  this.dispatchEvent(new Event("input", { bubbles: true }));
  this.dispatchEvent(new Event("change", { bubbles: true }));
  return true;
}
