# Builds a crate's program for the dongle with cargo, in the folder CARGO_TARGET_DIR names, or else in the crate's own
import os
import subprocess

from pathlib import Path

# Where cargo keeps the libraries it downloads, from Cargo's environment variables page. The programs name it in their
# error messages, so it's renamed to keep this PC's paths out of them (Cargo's trim-paths isn't stable in 1.100)
CARGO_HOME = os.environ.get("CARGO_HOME", Path.home() / ".cargo")

# Rust's name for the dongle's processor and C library
DONGLE = "armv7-unknown-linux-musleabihf"


def for_dongle(crate, name):
    subprocess.run(
        ["cargo", "build", "--bin", name, "--locked", "--quiet", "--release", "--target", DONGLE], check=True,
        cwd=crate, env=os.environ | {
            "RUSTFLAGS": f"--remap-path-prefix={CARGO_HOME}=/cargo -Ctarget-cpu=cortex-a7",
            # For the parts in C, beside the flags in .cargo/config.toml
            "TARGET_CFLAGS": f"-ffile-prefix-map={CARGO_HOME}=/cargo",
        })

    return crate / os.environ.get("CARGO_TARGET_DIR", "target") / DONGLE / "release" / name
