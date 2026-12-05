# Working on smoothscroll

Small macOS menu-bar app. `crates/engine` is pure scrolling maths (no platform
code, no unsafe); `crates/app` is the AppKit/Quartz shell. The engine is a port
of Mos's algorithm — credit Mos, and never paste Mos source or comments.

Before you finish: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`. Build the app with `scripts/bundle.sh`.

House rules
- Smallest change that solves the problem. No new files, dependencies, features,
  settings or abstractions unless asked.
- No handling for states that cannot occur. Validate at boundaries (config load,
  CGEvent fields) once; trust it afterwards.
- Event path (tap callbacks, clock tick, engine): no panics, no allocation
  beyond the one CGEvent copy, locks held for a few lines only.
- Comments say why, never what. No doc comment that restates a name. No
  references to tasks, agents, specs, or how the code got here.
- A test must be able to fail for a reason a user would care about. No tests of
  lookup tables, std, or defensive branches. No benchmarks, no examples.
- Delete what you replace: no dead code, `#[allow]` without a reason, or
  compatibility shims.
- Docs are README.md only (plus this file). Don't add other markdown files.
