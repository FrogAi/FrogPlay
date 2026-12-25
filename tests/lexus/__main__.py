# Starts the pretend Lexus: python3 -m tests.lexus <iAP2's file or socket> <interface> <its /info> <new folder>

import argparse
import asyncio
import pathlib
import plistlib

from tests.lexus import car, chip


def main():
    parser = argparse.ArgumentParser(prog="python3 -m tests.lexus")
    parser.add_argument("end", help="the file or Unix socket that iAP2 goes over")
    parser.add_argument("interface", help="the network interface that leads to the phone")
    parser.add_argument("info", help="what the car says about itself, as a property list")
    parser.add_argument("folder", help="where everything the phone sends is kept, made by this")
    parser.add_argument("--at-once", action="store_true", help="ask for CarPlay's picture by itself, as in start 2")
    parser.add_argument("--chip", choices=chip.CHIPS, default="older", help="the kind of chip it signs in with")
    parser.add_argument("--early", metavar=("ADDRESS", "PORT"), nargs=2,
                        help="ask for CarPlay there before looking for the phone's service")
    parser.add_argument("--first-sound", choices=["late", "never", "refused"],
                        help="what becomes of the first stream for sound. With `never` the car answers nothing more")
    parser.add_argument("--script", help="what it does by hand, as hands.py describes it")
    parser.add_argument("--wants-proof", choices=["at-once", "later"],
                        help="when to refuse a phone that skips the chip's proof")
    parser.add_argument("--window", action="store_true", help="show the picture")
    arguments = parser.parse_args()

    script = []
    if arguments.script:
        script = [line.split() for line in pathlib.Path(arguments.script).read_text().splitlines()]

    asyncio.run(car.Car(
        arguments.end, arguments.interface, plistlib.loads(pathlib.Path(arguments.info).read_bytes()), arguments.folder,
        arguments.at_once, arguments.chip, arguments.early, arguments.first_sound, script, arguments.wants_proof,
        arguments.window).run())


if __name__ == "__main__":
    main()
