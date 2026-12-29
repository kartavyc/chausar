const minimum = 208;
const preferred = 256;
const maximum = 380;
const chat = 500;
const divider = 1;

/** Preserve the saved width when a temporary split or a smaller window leaves less space. */
export function historyLayout(available: number, saved: number, narrow: boolean, right: boolean) {
  const room = available - chat - divider;
  const max = Math.max(minimum, Math.min(maximum, room));
  return {
    inline: !narrow && !right && room >= preferred,
    min: minimum,
    initial: Math.min(preferred, max),
    max,
    width: Math.max(minimum, Math.min(saved, max)),
  };
}
