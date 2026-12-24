# Builds the launcher's programs with cargo, and any other crate's for the dongle, in the folder CARGO_TARGET_DIR names,
# or else in the crate's own
import os
import subprocess

from pathlib import Path

# Where cargo keeps the libraries it downloads, from Cargo's environment variables page. The programs name it in their
# error messages, so it's renamed to keep this PC's paths out of them (Cargo's trim-paths isn't stable in 1.100)
CARGO_HOME = os.environ.get("CARGO_HOME", Path.home() / ".cargo")
CRATE = Path(__file__).parent

# Rust's name for the dongle's processor and C library
DONGLE = "armv7-unknown-linux-musleabihf"


def cargo(crate, *arguments, flags=""):
    environment = os.environ | {
        "RUSTFLAGS": f"--remap-path-prefix={CARGO_HOME}=/cargo {flags}",
        # For the parts in C, beside the flags in .cargo/config.toml
        "TARGET_CFLAGS": f"-ffile-prefix-map={CARGO_HOME}=/cargo"}
    subprocess.run(
        ["cargo", "build", "--locked", "--quiet", "--release", *arguments], check=True, cwd=crate, env=environment)

    return crate / os.environ.get("CARGO_TARGET_DIR", "target")


def for_dongle(crate, name):
    folder = cargo(crate, "--bin", name, "--target", DONGLE, flags="-Ctarget-cpu=cortex-a7")

    return folder / DONGLE / "release" / name


def launcher():
    return for_dongle(CRATE, "launch").read_bytes()


def tools():
    # The folder with key and sign, for this PC
    return cargo(CRATE, "--bin", "key", "--bin", "sign") / "release"
