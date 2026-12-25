# Collects the license texts and copyright lines of everything built into what we share, out of the parts themselves, in
# one file that goes beside it. In WSL, from the project's folder:
#   python3 -B -m tools.notices <build folder> <new file>
# <build folder> is what tests/check.py built, and PATH needs the cargo and the Zig that built it
import html
import re
import shutil
import subprocess
import sys
import tempfile

from pathlib import Path

from tools import build


def copyrights(folder):
    # The lines in its code
    lines = set()
    for file in folder.rglob("*"):
        if file.suffix in [".S", ".c", ".h", ".rs", ".s"]:
            # One that ends like this goes on in the next line
            text = re.sub(r"(Copyright .*(?:,|\band))\s*\n\W*", r"\1 ", file.read_text())
            lines.update(line.strip() for line in re.findall(r'Copyright [^\n"*\\]+', text))

    return "\n".join(sorted(lines))


def fetched(part, script, name, file, checksum):
    # The script has the address that it gets the part from under that name, with the part's version in it
    [address] = re.findall(f"^{name}=(.+)", Path(script).read_text(), re.MULTILINE)
    with tempfile.TemporaryDirectory() as folder:
        text = Path(folder) / "text"
        subprocess.run(["tools/fetch.sh", f"{address}/{file}", checksum, text], check=True)

        return {f"{part}, from {address}": [text.read_text()]}


def said(*command):
    return subprocess.check_output(command, text=True).strip()


def texts(folder):
    # Also of what it has inside, such as Opus, and the copyright lines, since not every license text has them all
    licenses = [
        file.read_text() for file in sorted(folder.rglob("*")) if re.match("COPYING|COPYRIGHT|LICENSE", file.name)]
    if not licenses:
        sys.exit(f"{folder} has no license text")

    return [*licenses, copyrights(folder)]


if __name__ == "__main__":
    built, target = map(Path, sys.argv[1:])
    [hostapd], [libnl], [linux], [rules], [wpa_supplicant] = [built.glob(f"{name}-*/") for name in [
        "hostapd", "libnl-tiny", "linux/linux", "wireless-regdb", "wpa_supplicant"]]
    rust = Path(said("rustc", "--print", "sysroot"))
    zig = Path(shutil.which("zig")).parent

    musl = zig / "lib/libc/musl"
    musl_version = (musl / "src/internal/version.h").read_text().split('"')[1]
    rust_licenses = rust / "share/doc/rust/licenses"
    release, llvm = re.findall(
        "^(?:release|LLVM version): (.+)", said("rustc", "--verbose", "--version"), re.MULTILINE)
    # Rust's own list, where a picture of a package stands before each library that others wrote
    page = (rust / "share/doc/rust/COPYRIGHT-library.html").read_text()
    library, *listed = html.unescape(re.sub("<[^>]+>", "", page)).split("\N{PACKAGE} ")
    listed = dict(text.split("\n", 1) for text in listed)

    parts = {
        # Zig has LLVM's own text with its copyright lines, and Rust hasn't
        f"LLVM {llvm}'s libunwind, crtbegin, crtend and builtins": texts(zig / "lib/libunwind"),
        f"Rust {release}'s standard library": [
            library, *[file.read_text() for file in sorted(rust_licenses.iterdir()) if file.stem in library]],
        f"Zig {said('zig', 'version')}'s compiler-rt": [(zig / "LICENSE").read_text()],
        hostapd.name: [*texts(hostapd), (hostapd / "README").read_text()],
        # It has no license text, and names this one in its code
        libnl.name: [(linux / "LICENSES/preferred/LGPL-2.1").read_text(), copyrights(libnl)],
        f"{linux.name}, with the fixes in linux/changes.patch": [(linux / name).read_text() for name in [
            "COPYING", "LICENSES/preferred/GPL-2.0", "LICENSES/exceptions/Linux-syscall-note"]],
        # Its own text only names the BSD license that its memcpy for ARM has
        f"musl {musl_version}": [*texts(musl), (rust_licenses / "BSD-2-Clause.txt").read_text()],
        rules.name: texts(rules),
        wpa_supplicant.name: [*texts(wpa_supplicant), (wpa_supplicant / "README").read_text()],
        # Both as they were on 2026-12-25
        **fetched("Inter", "page/build.sh", "font", "OFL.txt",
                  "5b9321a4298cfeb6b34354164a1c3afc3db114569984c502b9b35d988fd58c57"),
        **fetched("Realtek's firmware", "radio/build.sh", "firmware", "LICENSES/LICENCE.rtlwifi_firmware.txt",
                  "a61351665b4f264f6c631364f85b907d8f8f41f8b369533ef4021765f9f3b62e"),
    }

    # The program itself has its folder behind its version
    crates = set(re.findall(r"^(\S+) v(\S+)$", said(
        "cargo", "tree", "--edges", "normal", "--locked", "--manifest-path", "carplay/Cargo.toml", "--prefix", "none",
        "--target", build.DONGLE), re.MULTILINE))
    # Rust names the libraries in its own by where their code was
    rust_crates = set()
    for file in (rust / "lib/rustlib" / build.DONGLE / "lib").glob("*.rmeta"):
        rust_crates.update(re.findall(r"/cargo/registry/\w+/([\w-]+)-([\d.]+)/src/", file.read_text("latin-1")))

    for name, version in rust_crates:
        if f"{name}-{version}" in listed:
            parts[f"{name}-{version}"] = [listed[f"{name}-{version}"]]
        else:
            crates.add((name, version))
            # Puts it into cargo's folder where it isn't there
            said("cargo", "info", "--quiet", f"{name}@{version}")

    for name, version in crates:
        [folder] = Path(build.CARGO_HOME).glob(f"registry/src/*/{name}-{version}")
        # Some licenses ask for where the code is
        parts[f"{folder.name}, from https://crates.io/crates/{name}/{version}"] = texts(folder)

    with target.open("w") as file:
        for name, part in sorted(parts.items()):
            print("#" * 80, name, "#" * 80, *part, file=file, sep="\n\n")
