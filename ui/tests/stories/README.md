# Kit catalogue

From `ui`, run `npm run dev` using the existing dependencies, then open
`http://localhost:5180/tests/stories/`. If `PORT` is set, use that port instead.
This separate Vite development entry is not imported by the app or included in its production build.
It needs no engine or account. All examples use local synthetic state and reset on reload.

Try Tab and Shift+Tab to inspect focus, hover or focus the unavailable action for its reason,
enter a long sample name to see its associated error, filter states, and open and close the dialog
with Escape. The examples show the kit's visible labels, state words, progress figures and action
hierarchy. They are examples of composition, not an exhaustive accessibility audit.

Product screens import shared controls from `@/kit` and compose them without restyling the
primitives. The catalogue imports individual kit modules to keep this standalone entry small.
Keep engine calls, desktop APIs and real data out of catalogue fixtures.
