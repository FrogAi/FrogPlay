# Starts Ottocast's OP-TEE and U-Boot from the dongle's memory, as their first startup stage does from the flash, and
# has U-Boot start something of ours in place of the flash's Linux. Writes nothing to the flash.
#
# The addresses in OP-TEE and U-Boot are the ones their first stage fills in, read in its code, June 2025
import struct
import zlib

from tools.recovery import flash, memory

# In its first startup stage, behind the settings of the memory, and what OP-TEE gets out of it
FIRST_STAGE_SETTINGS = (0x38, 128)
OPTEE_SETTINGS = (0xF0, 8)

# Ottocast's package with OP-TEE, U-Boot and its hardware description
PACKAGE = (0x10000, 0x48000)
PACKAGE_ENTRY = struct.Struct("<64s5I")
PACKAGE_HEADER = struct.Struct("<16s6I")
PACKAGE_SEED = 0x5F0A6C39

# U-Boot's command that reads Linux from the flash, and "return 0"
READ_COMMAND = (0x6A94, bytes.fromhex("2de9f041a0b09046"))
SKIPPED = bytes.fromhex("00207047")

# What U-Boot's settings say as long as it starts Linux from the `boot` slot, from Ottocast's factory file. After an
# update that didn't finish they say something else
NORMAL = [
    b"boot_normal=sunxi_flash read 0x4007f800 ${boot_partition};bootm 0x4007f800",
    b"boot_partition=boot",
    b"bootcmd=run setargs_nor boot_normal",
    b"ly_boot_mode=normal",
]

# Where the few instructions go that start OP-TEE, in memory that nobody uses until Linux runs (chosen)
START = 0x40100000


def check_settings():
    # U-Boot writes the flash when the two copies of its settings differ, or when one is broken
    start, size = flash.SLOTS["env"]
    settings = flash.read(start, size)
    first, second = settings[:size // 2], settings[size // 2:]

    if first != second:
        raise ValueError("U-Boot's two copies of its settings differ, so it would write the flash")
    if zlib.crc32(first[4:]) != int.from_bytes(first[:4], "little"):
        raise ValueError("U-Boot's settings are broken, so it would use others")
    if not set(NORMAL) <= set(first[4:].split(b"\0")):
        raise ValueError("U-Boot has been told to start something else")


def pieces():
    package = flash.read(*PACKAGE)
    _, _, checksum, _, _, count, size = PACKAGE_HEADER.unpack_from(package)
    total = sum(word for word, in struct.iter_unpack("<I", package)) - checksum + PACKAGE_SEED
    if size != len(package) or total % (1 << 32) != checksum:
        raise ValueError("The dongle's flash doesn't hold the package of Ottocast's second startup stage")

    found = {}
    for place in range(count):
        name, begin, length, _, _, address = PACKAGE_ENTRY.unpack_from(package, 64 + 368 * place)
        found[name.rstrip(b"\0").decode()] = (address, bytearray(package[begin:begin + length]))

    return found


def start(image, address):
    check_settings()
    parts = pieces()
    optee, optee_code = parts["optee"]
    u_boot, u_boot_code = parts["u-boot"]
    description = u_boot + 0x200000

    settings = flash.read(*FIRST_STAGE_SETTINGS)
    # As they are once the memory works
    settings = memory.read(memory.SETUP_SETTINGS, memory.SETTINGS[1]) + settings[memory.SETTINGS[1]:]
    optee_code[0x2C:0x2C + len(settings)] = settings
    optee_code[0xEC:0xEC + OPTEE_SETTINGS[1]] = flash.read(*OPTEE_SETTINGS)

    place, code = READ_COMMAND
    if u_boot_code[place:place + len(code)] != code:
        raise ValueError("This isn't the U-Boot whose command to read Linux is known")
    u_boot_code[place:place + len(SKIPPED)] = SKIPPED
    u_boot_code[0x30:0x30 + len(settings)] = settings
    # It started from the flash, an OP-TEE is there, no monitor is, and no key came in. Then the package's size, and the
    # memory's in MB
    struct.pack_into("<I", u_boot_code, 0xE4, 3)
    struct.pack_into("<3B", u_boot_code, 0x4E8, 1, 0, 0)
    struct.pack_into("<2I", u_boot_code, 0x4F4, PACKAGE[1], 64)

    starter = memory.assemble(
        memory.HERE / "second_stage.S", DESCRIPTION=description, OPTEE=optee, U_BOOT=u_boot)
    first = memory.build_start(START)

    memory.write(memory.LOG, bytes(memory.LOG_HEADER.size))
    for where, data in [
        (address, image), (optee, optee_code), (u_boot, u_boot_code), (description, parts["dtb"][1]), (START, starter)]:
        memory.write(where, bytes(data))
    memory.run(memory.SETUP, first)
