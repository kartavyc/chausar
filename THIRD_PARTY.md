# Work of others that Chausar follows closely

Chausar is AGPL-3.0. Where its code follows another project's code closely, the project, the files
and the licence are named here and in a comment where it is used, and the project's notice is kept
below. Nothing of these projects is built into Chausar or downloaded by it; the code is our own Rust.

## Freefall

https://github.com/walidboulanouar/freefall, MIT licence.

Followed in `crates/computer`:

- `keys.rs`: the chords that are never sent (`sessionChords`, `appOnlyChords` and the refusal of
  typing while Command or Control is held, in `Executor.swift`).

```
MIT License

Copyright (c) 2026 Freefall contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Also followed in `crates/computer`:

- `lists.rs`: what is remembered of a listed control and when it counts as changed
  (`ElementTable.swift`: `ElementSnapshot`, `ElementCheck`, `ElementTableStore`).
- `checked.rs`: comparing what a field holds across editors (`Executor.swift`).

## DeskDive

https://github.com/lymvista/DeskDive, MIT or Apache-2.0 (used here under MIT).

Followed in `crates/computer`:

- `watch.rs` and `platform/mac.rs`: marking our own events in `EVENT_SOURCE_USER_DATA` and
  ignoring them in a listen-only tap; Escape twice, without key repeats, as a stop (`monitor.rs`).
- `checked.rs`: the same action in the same place a fourth time in a row is not done
  (`gate.rs`, `RepeatGuard`).

Its notice:

```
MIT License

Copyright (c) 2026 DeskDive contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
