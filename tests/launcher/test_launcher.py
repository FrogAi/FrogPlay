import os
import subprocess
import tempfile
import unittest

from pathlib import Path

from tools.launcher import build

# The largest program the launcher takes, from docs/launcher.md
LARGEST_PROGRAM = 4 << 20
# Ed25519's, from RFC 8032
SIGNATURE = 64

# Leaves a mark in the launcher's folder each time it runs
MARKER = b"#!/bin/sh\necho run >> runs\n"

# What the launcher says when a check of the signature fails
UNSIGNED = "It isn't signed with this dongle's key"


class LauncherTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.folder = Path(folder.name)

        cls.tools = build.tools()
        (cls.folder / "launch").write_bytes(build.launcher())
        (cls.folder / "launch").chmod(0o755)
        for name in ["other", "pc"]:
            command = [cls.tools / "key", cls.folder / f"{name}-private", cls.folder / f"{name}-public"]
            subprocess.run(command, check=True)

    def setUp(self):
        self.launch_folder = Path(tempfile.mkdtemp(dir=self.folder))

    def assertRefused(self, code, answer, reason):
        self.assertEqual(code, 1, answer)
        self.assertTrue(answer.startswith("Error: "), answer)
        self.assertIn(reason, answer)
        self.assertEqual(list(self.launch_folder.iterdir()), [])

    def nonce(self):
        code, answer = self.request("GET")
        self.assertEqual(code, 0, answer)

        return answer.strip()

    def request(self, method, body=b"", length=0):
        # Without PATH, Python takes /usr/bin's qemu-arm and not the one tests/check.py looked at
        environment = {"CONTENT_LENGTH": str(length), "PATH": os.environ["PATH"], "REQUEST_METHOD": method}

        # The dongle's processor, which lacks some of what qemu-arm's own can do
        launch = [
            "qemu-arm", "-cpu", "cortex-a7", self.folder / "launch", self.folder / "pc-public", self.launch_folder]

        # As the page runs it, with its errors in the answer
        result = subprocess.run(launch, env=environment, input=body, stderr=subprocess.STDOUT, stdout=subprocess.PIPE)

        return result.returncode, result.stdout.decode()

    def send(self, body):
        return self.request("POST", body, len(body))

    def sign(self, program, nonce, key="pc"):
        command = [self.tools / "sign", self.folder / f"{key}-private", nonce]
        return subprocess.run(command, capture_output=True, check=True, input=program).stdout

    def test_a_new_nonce_replaces_the_old(self):
        old = self.nonce()
        self.nonce()

        self.assertRefused(*self.send(self.sign(MARKER, old)), UNSIGNED)

    # Two requests at once aren't covered: the rename in launch.rs is what keeps them from both using it
    def test_a_nonce_works_once(self):
        body = self.sign(MARKER, self.nonce())

        self.send(body)
        code, answer = self.send(body)

        self.assertEqual(code, 1, answer)
        self.assertEqual((self.launch_folder / "runs").read_text(), "run\n")

    def test_key_keeps_the_private_half_private(self):
        self.assertEqual((self.folder / "pc-private").stat().st_mode & 0o777, 0o600)

    def test_key_replaces_no_file(self):
        for name in ["private", "public"]:
            folder = Path(tempfile.mkdtemp(dir=self.launch_folder))
            (folder / name).write_bytes(b"kept")
            command = [self.tools / "key", folder / "private", folder / "public"]

            code = subprocess.run(command, capture_output=True).returncode

            self.assertEqual(code, 1, name)
            self.assertEqual((folder / name).read_bytes(), b"kept")

    def test_leaves_nothing_behind(self):
        nonce = self.nonce()
        kept = [path.name for path in self.launch_folder.iterdir()]

        self.send(self.sign(b"#!/bin/sh\n", nonce))

        self.assertEqual(kept, ["launch-nonce"])
        self.assertEqual(list(self.launch_folder.iterdir()), [])

    def test_library_tests_pass(self):
        subprocess.run(["cargo", "test", "--lib", "--locked", "--quiet"], check=True, cwd=build.CRATE)

    def test_names_no_folder_of_this_pc(self):
        for program in [self.folder / "launch", self.tools / "key", self.tools / "sign"]:
            for folder in [build.CRATE, Path.home()]:
                self.assertNotIn(str(folder).encode(), program.read_bytes())

    def test_refuses_a_body_cut_short(self):
        body = self.sign(MARKER, self.nonce())

        self.assertRefused(*self.request("POST", body, len(body) + 1), "failed to fill whole buffer")

    def test_refuses_a_program_too_big_for_its_folder(self):
        # Room for half the program
        subprocess.run(["mount", "-t", "tmpfs", "-o", "size=1m", "none", self.launch_folder], check=True)
        self.addCleanup(subprocess.run, ["umount", self.launch_folder], check=True)
        program = b"#!/bin/sh\n" + b"#" * (2 << 20)

        self.assertRefused(*self.send(self.sign(program, self.nonce())), "No space left on device")

    def test_refuses_a_replay_on_an_empty_nonce(self):
        old = "07" * 32

        # Signed for a nonce the body carries, and for one of zeros, as an empty nonce padded out would be
        for body in [bytes.fromhex(old) + self.sign(MARKER, old), self.sign(MARKER, "00" * 32)]:
            # As a request for a nonce leaves it for an instant, or for good when the folder is full
            (self.launch_folder / "launch-nonce").write_bytes(b"")

            self.assertRefused(*self.send(body), "The nonce wasn't whole")

    def test_refuses_another_key(self):
        self.assertRefused(*self.send(self.sign(MARKER, self.nonce(), "other")), UNSIGNED)

    def test_refuses_other_methods(self):
        self.assertRefused(*self.request("PUT"), "PUT isn't answered")

    def test_refuses_over_the_largest_program(self):
        self.nonce()

        code, answer = self.request("POST", length=SIGNATURE + LARGEST_PROGRAM + 1)

        self.assertRefused(code, answer, f"up to {LARGEST_PROGRAM} bytes")

    def test_refuses_without_a_nonce(self):
        self.assertRefused(*self.send(self.sign(MARKER, "00" * 32)), "No such file or directory")

    def test_reports_a_program_that_cant_start(self):
        code, answer = self.send(self.sign(b"not a program", self.nonce()))

        self.assertEqual(code, 1, answer)
        self.assertIn("Exec format error", answer)
        self.assertEqual(list(self.launch_folder.iterdir()), [])

    def test_runs_a_signed_program(self):
        program = b"#!/bin/sh\necho out\necho error >&2\nexit 3\n"

        code, answer = self.send(self.sign(program, self.nonce()))

        self.assertEqual(code, 0, answer)
        self.assertEqual(answer, "out\nerror\nexit status: 3\n")

    def test_runs_in_its_folder_privately_with_no_input(self):
        program = b'#!/bin/sh\npwd\nstat -c %a "$0"\nreadlink /proc/$$/fd/0\n'

        answer = self.send(self.sign(program, self.nonce()))[1]

        self.assertEqual(answer, f"{self.launch_folder}\n700\n/dev/null\nexit status: 0\n")

    def test_runs_the_largest_program(self):
        start = b"#!/bin/sh\necho largest\n#"
        program = start + b"#" * (LARGEST_PROGRAM - len(start) - 1) + b"\n"

        answer = self.send(self.sign(program, self.nonce()))[1]

        self.assertEqual(answer, "largest\nexit status: 0\n")

    def test_sign_refuses_a_short_nonce(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.sign(MARKER, "ab")


if __name__ == "__main__":
    unittest.main()
