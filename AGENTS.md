# Tribes

Build a native Rust implementation of Tribes 2 for Apple Silicon macOS, including the M1 MacBook Pro. Prefer Metal. Aim for the original gameplay, visuals and audio.

- Use the supplied game scripts and assets. Prefer interpreting TorqueScript over hardcoding gameplay values. The goal is the full original UI from its GUI definitions, scripts and assets. Custom panels and shortcuts are temporary testing aids.
- Keep input, simulation and networking separate. Resource parsing and simulation must work without a window or GPU. Preserve tested movement and weapon feel.
- Prioritise TribesNext interoperability. Offline work can proceed independently. Server compatibility is unverified. Record evidence for timing, precision and prediction before committing to a network simulation model.

## Working with the repository

- Run Git and Cargo from the worktree root. In the sandbox use `export PATH="/opt/homebrew/opt/rustup/bin:$PATH" CARGO_HOME="$PWD/target/cargo-home"`.
- Read the base installer at `original/tribes2gsi.exe` locally. The TribesNext patch is separate. Keep originals unchanged and installers, extracted assets and caches out of version control. Check ignore rules before staging. Do not assume redistribution rights.
- For code changes run `cargo fmt --check`, `cargo test` and `cargo clippy --all-targets -- -D warnings`. Keep local installer tests separate with `cargo test -- --ignored`. Report checks run, remaining uncertainties and the next useful milestone.

## Handoff

Read the end of the [development log](docs/development-log.md) for current work. Search earlier entries by topic as needed. Record significant findings, verification and next steps there. Keep this file limited to standing instructions.
