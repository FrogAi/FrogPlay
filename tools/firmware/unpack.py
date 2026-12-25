# Takes Ottocast's update and its factory image apart. From the project's folder:
#   python3 -B -m tools.firmware.unpack <update> <factory image> <new folder>
import struct
import sys

from pathlib import Path, PureWindowsPath

from tools.firmware import update_file

# Where Ottocast's March 2024 factory image keeps its list of files
COUNT_POSITION = 0x3C
ENTRY_SIZE = 0x400
NAME_POSITION = 0x24
NAME_SIZE = 0x100


def factory_files(path):
    image = Path(path).read_bytes()

    files = {}
    for index in range(struct.unpack_from("<I", image, COUNT_POSITION)[0]):
        name_start = ENTRY_SIZE * (index + 1) + NAME_POSITION
        name_end = name_start + NAME_SIZE
        _, _, size, _, start = struct.unpack_from("<5I", image, name_end)

        name = image[name_start:name_end].split(b"\0")[0].decode()
        files[name] = image[start:start + size]
        if len(files[name]) != size:
            raise ValueError(f"{path} ends in the middle of {name}")

    return files


def save(folder, files):
    folder.mkdir(parents=True)
    for name, data in files.items():
        # Windows' own paths are in the factory image, and none may lead out of the folder
        (folder / PureWindowsPath(name).name).write_bytes(data)


if __name__ == "__main__":
    update, factory, output = sys.argv[1:]

    save(Path(output) / "factory", factory_files(factory))
    save(Path(output) / "update", update_file.read(update))
