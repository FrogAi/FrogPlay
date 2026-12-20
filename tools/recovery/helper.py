import shutil
import subprocess
import tempfile

from pathlib import Path

from tools.first_access import build


def add(customer):
    with tempfile.TemporaryDirectory() as folder:
        files, new, old = [Path(folder) / name for name in ["files", "new", "old"]]

        old.write_bytes(customer)
        subprocess.run(["unsquashfs", "-dest", files, "-no-progress", old], check=True)

        install(files)

        # As Ottocast packs it
        subprocess.run(
            ["mksquashfs", files, new, "-all-root", "-b", "256K", "-comp", "xz", "-no-progress"], check=True)

        return new.read_bytes()


def install(files):
    # Ottocast's lyUpdate.sh serves everything in this folder
    page = files / "ota/www/cgi-bin/recovery"
    shutil.copyfile(Path(__file__).parent / "recovery", page)
    page.chmod(0o755)

    (files / "modules/recovery_mark.ko").write_bytes(build.driver())
