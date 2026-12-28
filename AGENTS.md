# Tribes

Build a native Rust implementation of Tribes 2 for Apple Silicon macOS, including the M1 MacBook Pro. Prefer Metal there. The same engine also runs in browsers, with WebGPU. Aim for the original gameplay, visuals and audio.

- **Top priority** is to implement gameplay by executing the supplied TorqueScript through the script engine. When a script needs unsupported functionality, extend the interpreter or add the required native engine bindings in Rust. Do not duplicate scripted gameplay rules or hardcode their values in Rust.
- Use the supplied game assets. The goal is the full original UI from its GUI definitions, scripts and assets. Custom panels and shortcuts are temporary testing aids.
- Keep input, simulation and networking separate. Resource parsing and simulation must work without a window or GPU. Preserve tested movement and weapon feel.
- Prioritise TribesNext interoperability. Offline work can proceed independently. Server compatibility is unverified. Record evidence for timing, precision and prediction before committing to a network simulation model.

## Working with the repository

- Run Git and Cargo from the worktree root. In the sandbox use `export PATH="/opt/homebrew/opt/rustup/bin:$PATH" CARGO_HOME="$PWD/target/cargo-home"`.
- Read the base installer at `original/tribes2gsi.exe` locally. The TribesNext patch is separate. Keep originals unchanged and installers, extracted assets and caches out of version control. Check ignore rules before staging. Do not assume redistribution rights.
- For code changes run `cargo fmt --check`, `cargo test` and `cargo clippy --all-targets -- -D warnings`. Keep local installer tests separate with `cargo test -- --ignored`. Report checks run, remaining uncertainties and the next useful milestone.

## Handoff

Read the end of the [development log](docs/development-log.md) for current work. Search earlier entries by topic as needed. Record significant findings, verification and next steps there. Keep this file limited to standing instructions.

## Autonomous development

- Continue working until the assigned objective is complete.
- Proceed automatically between milestones.
- Do not request confirmation for routine engineering decisions.
- Run builds and tests after each significant change.
- Diagnose and resolve failures independently.
- Provide progress updates without waiting for acknowledgement.
- Maintain PROGRESS.md with completed and outstanding work.
- Commit and push changes at logical breakpoints.
- If blocked on one task, continue with independent tasks.
- Only request user input when a decision genuinely requires it.
- Never discard existing user changes.