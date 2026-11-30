# Changelog

## 0.9.4 - RNS 3.5.5 2026/11/30

- fixed: crash when evaluating cycles with nested stacks, e.g. `<[a, b], c>` (#118)
- fixed: inconsistent channel (note column) assignment of stacks in cycles
- fixed: missing note-offs for rests at the beginning of a cycle
- fixed: allow multi digit float numbers in cycles, e.g. `a*16.5`
- fixed: playground failed to share scripts with unicode characters
- changed: all rests in cycles are now passed to `map` functions (usually as `"~"`) and count as steps, including leading, consecutive and degraded ones
- changed: runtime errors in scripts now include the script name and, if known, a line number
- changed: Rust API: `has_lua_callback_errors` and `lua_callback_errors` now return `CallbackError`s. Callback errors are no longer logged by the library
- added: Rust API: export `BeatTimePattern` and `SecondTimePattern` in `pattrns::patterns`

## 0.9.3 - RNS 3.5.4 - 2025/11/18

- fixed: incorrect poly channel flattening in cycles (#92)
- fixed: inverse behavior for sample assignment in cycles (#91)
- fixed: allow constructing note and chords from integer or hex strings (#98)
- fixed: handle recursive table structures in `table.tostring` extension

## 0.9.2 - RNS 3.5.2 - 2025/07/28

- fixed: cloned pattern instances shared context values with original pattern instance
- added: new c++ bindings and instructions on how to build your own patterns library for Renoise 
- added: add doc links to playground quickstart scripts

## 0.9.1 - RNS-3.5 - 2025/07/07 

_initial public release._
