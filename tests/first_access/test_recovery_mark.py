import os
import re
import subprocess
import tempfile
import unittest

from pathlib import Path

from tools.first_access import build

# Where QEMU's Orange Pi PC has the V831's register
EMULATED_REGISTER = 0x01F00108
# The smallest machine Ottocast's Linux starts on
MACHINE = """/dts-v1/;

/memreserve/ 0x47000000 0x100000;

/ {
    #address-cells = <1>;
    #size-cells = <1>;
    compatible = "allwinner,sun8iw19p1";
    interrupt-parent = <&gic>;
    model = "Test";

    chosen { };

    cpus {
        #address-cells = <1>;
        #size-cells = <0>;

        cpu@0 {
            compatible = "arm,cortex-a7";
            device_type = "cpu";
            reg = <0>;
        };
    };

    gic: interrupt-controller@1c81000 {
        #interrupt-cells = <3>;
        compatible = "arm,cortex-a7-gic";
        interrupt-controller;
        reg = <0x01c81000 0x1000>, <0x01c82000 0x2000>;
    };

    memory@40000000 {
        device_type = "memory";
        reg = <0x40000000 0x08000000>;
    };

    timer {
        arm,cpu-registers-not-fw-configured;
        clock-frequency = <24000000>;
        compatible = "arm,armv7-timer";
        interrupts = <1 13 0xf08>, <1 14 0xf08>, <1 11 0xf08>, <1 10 0xf08>;
    };
};
"""
# In Ottocast's Linux 4.9.118, build 508: the system call that loads a driver, and where Linux stops without a disk
INIT_MODULE = 0xC00489B4
PANIC = 0xC004AE84

REPOSITORY = Path(__file__).parents[2]
# Passes the machine's description on to Linux, as a startup stage would
START = ".arm\nldr r2, =0x43000000\nmov r0, #0\nmvn r1, #0\nldr r3, =0x40008000\nbx r3\n"


def load(driver, linux, folder):
    (folder / "driver.ko").write_bytes(driver)
    (folder / "machine.dts").write_text(MACHINE)
    (folder / "no_options").write_bytes(b"\0")
    (folder / "start.S").write_text(START)

    for command in [
        ["dtc", "-q", "-O", "dtb", "-o", "machine.dtb", "machine.dts"], ["arm-linux-gnueabihf-gcc", "-c", "start.S"],
        ["arm-linux-gnueabihf-objcopy", "-O", "binary", "start.o", "start.bin"]]:
        subprocess.run(command, check=True, cwd=folder)

    files = {
        linux: 0x40008000,
        "machine.dtb": 0x43000000,
        "start.bin": 0x43800000,
        "driver.ko": 0x47000000,
        "no_options": 0x47080000,
    }
    loaders = [f"-device loader,addr={address:#x},file={file},force-raw=on" for file, address in files.items()]
    emulator = " ".join([
        "qemu-system-arm -M orangepi-pc -S -display none -gdb stdio -m 1G -monitor none -serial null",
        "-device loader,addr=0x43800000,cpu-num=0", *loaders])

    # Linux calls its own function, and comes back to the same stop with the answer
    steps = [
        "set architecture arm", f"target remote | exec {emulator}", f"hbreak *{PANIC:#x}", "continue",
        "set $r0 = 0xc7000000", f"set $r1 = {len(driver)}", "set $r2 = 0xc7080000", f"set $lr = {PANIC + 1:#x}",
        f"set $pc = {INIT_MODULE:#x}", "continue", 'printf "answer %d\\n", $r0',
        f"monitor xp /1wx {EMULATED_REGISTER:#x}", "kill"]
    output = subprocess.run(
        ["gdb-multiarch", "-batch", "-nx", *(f"--eval-command={step}" for step in steps)], capture_output=True,
        cwd=folder, text=True)
    text = output.stdout + output.stderr

    return int(re.search(r"answer (-?\d+)", text)[1]), int(re.search(r"1f00108: (0x\w+)", text)[1], 16)


@unittest.skipUnless("DONGLE_FIRMWARE" in os.environ, "DONGLE_FIRMWARE has to name the folder with Ottocast's files")
class RecoveryMarkTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.firmware = Path(os.environ["DONGLE_FIRMWARE"])

    def load(self, driver):
        with tempfile.TemporaryDirectory() as folder:
            return load(driver, self.firmware / "kernel.raw", Path(folder))

    def test_first_startup_stage_looks_for_the_same_mark(self):
        boot0 = (self.firmware / "factory/boot0_spinor.fex").read_bytes()

        for source in [build.FOLDER / "recovery_mark.c", REPOSITORY / "tools/recovery/start.S"]:
            values = re.findall(r"#define\s+RECOVERY_\w+\s+(0x\w+)", source.read_text())

            self.assertEqual(len(values), 2)
            for value in values:
                self.assertIn(int(value, 16).to_bytes(4, "little"), boot0)

    def test_leaves_the_mark(self):
        driver = build.driver(f"-DRECOVERY_REGISTER={EMULATED_REGISTER:#x}")

        self.assertEqual(self.load(driver), (0, 0x5AA5A55A))

    def test_only_the_address_differs_on_the_dongle(self):
        emulated = build.driver(f"-DRECOVERY_REGISTER={EMULATED_REGISTER:#x}")
        pairs = enumerate(zip(build.driver(), emulated, strict=True))
        differing = [place for place, (one, other) in pairs if one != other]

        # The two instructions that load it are 8 bytes
        self.assertLess(differing[-1] - differing[0], 8)

    def test_refused_by_another_linux(self):
        driver = build.driver(f"-DRECOVERY_REGISTER={EMULATED_REGISTER:#x}").replace(b"4.9.118", b"4.9.119")

        self.assertEqual(self.load(driver), (-8, 0))


if __name__ == "__main__":
    unittest.main()
