import os
import shutil
import signal
import subprocess
import tempfile
import unittest

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from tools.firmware import update_file
from tools.first_access import build
from tools.launcher import build as launcher
from tools.recovery import helper

CASES = ["blocked_folder", "helper", "normal", "power_cut", "refused_driver", "unknown_updater"]
NOBODY = 65534
REPOSITORY = Path(__file__).parents[2]
# How a restart ends the first process of a sandbox, from reboot(2)
RESTARTED = -signal.SIGHUP
SLOTS = {
    0: ("uboot", "u-boot.fex"),
    1: ("env", "env_nor.fex"),
    2: ("boot", "boot.fex"),
    4: ("rootfs", "rootfs.fex"),
}


def run(*command):
    subprocess.run(command, capture_output=True, check=True)


def rehearse(case, base, firmware):
    run("cp", "--archive", *(str(firmware / name) for name in ["customer", "qemu-arm-static", "root"]), str(base))

    (base / "flash").mkdir()
    for number, (name, file) in SLOTS.items():
        shutil.copy(firmware / "factory" / file, base / "flash" / f"{number}-{name}")
    update_file.write(base / "update.img", build.files())
    if case == "helper":
        tools = launcher.tools()
        run(tools / "key", base / "private", base / "public")
        shutil.copy(tools / "sign", base)
        helper.install(base / "customer", (base / "public").read_bytes())

    run("chown", "-R", f"{NOBODY}:{NOBODY}", str(base))
    with open(base / "log", "wb") as log:
        return subprocess.run([
            "setpriv", f"--reuid={NOBODY}", f"--regid={NOBODY}", "--clear-groups",
            "unshare", "--fork", "--kill-child", "--map-root-user", "--mount", "--net", "--pid",
            "bash", str(REPOSITORY / "tests/first_access/sandbox.sh"), str(base), case, str(REPOSITORY)],
            env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin"}, stderr=log, stdin=subprocess.DEVNULL, stdout=log).returncode


def settings(slot):
    # A checksum of 4 bytes and a flag of 1, then each setting, up to the first empty one
    entries = slot[5:].split(b"\0\0")[0].split(b"\0")
    return dict(entry.decode().split("=", 1) for entry in entries)


@unittest.skipUnless("DONGLE_FIRMWARE" in os.environ, "DONGLE_FIRMWARE has to name the folder with Ottocast's files")
class FirstAccessTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        firmware = Path(os.environ["DONGLE_FIRMWARE"])
        cls.factory = {number: (firmware / "factory" / file).read_bytes() for number, (_, file) in SLOTS.items()}

        folder = tempfile.TemporaryDirectory(dir="/var/tmp")
        cls.addClassCleanup(folder.cleanup)
        os.chmod(folder.name, 0o755)

        cls.bases = {case: Path(folder.name) / case for case in CASES}
        for base in cls.bases.values():
            base.mkdir()

        with ThreadPoolExecutor() as pool:
            codes = pool.map(lambda case: rehearse(case, cls.bases[case], firmware), CASES)
            cls.codes = dict(zip(CASES, codes))

    def flash(self, case, number):
        return (self.bases[case] / "flash" / f"{number}-{SLOTS[number][0]}").read_bytes()

    def log(self, case):
        return (self.bases[case] / "log").read_text(errors="replace")

    def storage(self, case):
        return sorted(path.name for path in (self.bases[case] / "storage/files").iterdir())

    def test_blocked_folder_still_puts_everything_back(self):
        log = self.log("blocked_folder")

        self.assertIn("can't create directory '/tmp/first_access/'", self.updater_log("blocked_folder"), log)
        self.assertEqual(settings(self.flash("blocked_folder", 1)), settings(self.factory[1]), log)
        self.assertEqual(self.storage("blocked_folder"), ["bt_conf.ini", "swupdate.log"])
        self.assertEqual(self.codes["blocked_folder"], 0)

    def test_copies_match_the_dongle(self):
        for copy in ["first", "second"]:
            for number, (name, _) in SLOTS.items():
                copied = (self.bases["normal"] / "copy" / copy / f"{number}-{name}.bin").read_bytes()
                self.assertEqual(copied, self.flash("normal", number), self.log("normal"))

    def test_helper_launches_a_signed_program(self):
        launched = (self.bases["helper"] / "launched").read_text()

        self.assertEqual(launched, "launched in /tmp\nexit status: 0\n", self.log("helper"))

    def test_helper_restarts_into_recovery(self):
        self.assertEqual((self.bases["helper"] / "root/loaded/recovery_mark.ko").read_bytes(), build.driver())
        self.assertEqual(self.codes["helper"], RESTARTED, self.log("helper"))

    def test_only_the_settings_slot_is_written(self):
        for number in [0, 2, 4]:
            self.assertEqual(self.flash("normal", number), self.factory[number])

    def test_refused_driver_never_restarts(self):
        log = self.log("refused_driver")

        self.assertIn("couldn't set the recovery mark", log)
        self.assertEqual(self.codes["refused_driver"], 0, log)

    def test_restarts_into_recovery(self):
        for case in ["normal", "power_cut"]:
            self.assertEqual((self.bases[case] / "root/loaded/recovery_mark.ko").read_bytes(), build.driver())
            self.assertEqual(self.codes[case], RESTARTED, self.log(case))

    def test_send_fails_with_its_program(self):
        failed = (self.bases["helper"] / "failed").read_text()

        self.assertEqual(failed, "exit status: 3\nsend ended with 1\n", self.log("helper"))

    def test_settings_and_storage_end_as_they_were(self):
        newer = {"swu_version": "25060512.1501.2"}
        for case, extra in {"normal": {}, "power_cut": newer}.items():
            self.assertEqual(settings(self.flash(case, 1)), settings(self.factory[1]) | extra, self.log(case))
            self.assertEqual(self.storage(case), ["bt_conf.ini", "swupdate.log"])

    def test_storage_is_read_only_while_copied(self):
        self.assertIn(" ro,", (self.bases["normal"] / "storage/mount").read_text())

    def updater_log(self, case):
        return (self.bases[case] / "storage/files/swupdate.log").read_text(errors="replace")

    def test_unknown_updater_is_copied_and_left_waiting(self):
        waiting = settings(self.flash("unknown_updater", 1))

        self.assertNotIn("swu_mode", waiting)
        self.assertEqual(waiting["ly_boot_mode"], "update")
        self.assertIn("bt_conf.ini", self.storage("unknown_updater"))
        self.assertEqual(self.codes["unknown_updater"], 0)
        self.assertIn("Not going on", self.log("unknown_updater"))


if __name__ == "__main__":
    unittest.main()
