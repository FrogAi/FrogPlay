# Rust style

Where the project's own code style rules and Rust's usual tools differ, the project's win. The picks, so they can be changed later:

- **clippy's `needless_late_init` is off,** in `dongle/recorder/Cargo.toml`. It asks for `let x = if c { a } else { b }`, a conditional expression, where the project's rules write the branches out, each assigning the value.
- **Imports go in three groups:** the standard library, then other crates, then our own, as in `tools/launcher/src/bin/launch.rs`. Python's imports follow the same rule. rustfmt keeps whatever groups it finds, since its setting for them, `group_imports`, isn't stable.
- **rustfmt isn't run.** When a list wraps, rustfmt's stable layouts end it with a trailing comma and the closing bracket on a line of its own (`fn_params_layout` in rustfmt's `Configurations.md`, read 2026-12-20), and its setting for the comma, `trailing_comma`, isn't stable. The project's rules pack a wrapped list and close it on its last line, as the RFC 8032 test's signature does in `tools/launcher/src/lib.rs`.
