# What the car says over iAP2: who it is, its sign-in, and what it wants to hear

import asyncio
import struct

from tests.lexus import iap2, link

# In the order of 3:578 to 3:595
ASKS_FOR = struct.pack(">7H", 0x5001, 0x6801, 0x4155, 0xFFFA, 0xFFFC, 0xAE01, 0x4E0C)
SENDS = struct.pack(">11H", 0x5000, 0x5002, 0x6800, 0x6802, 0x6803, 0x4154, 0x4156, 0xFFFB, 0xAE00, 0xAE02, 0xAE03)

BUTTONS = bytes.fromhex("050c0901a101150025017501950409b009b109b509b681027501950481037501950209b909bc810275019506"
                        "8103c0")  # 3:665 to 3:667

IDENTIFICATION_LENGTH = 336  # 3:574

# The line for each part of the phone's request. How the car words them isn't known: these are those of a receiver that
# doesn't know yet where it is (NMEA 0183)
PLACES = {
    1: "$GPGGA,,,,,,0,,,,,,,,*66\r\n",
    2: "$GPRMC,,V,,,,,,,,,,N*53\r\n",
}

# What the phone says until it's signed in, the same in all three starts
SIGN_IN = [0x1D00, 0x1D02, 0xAA00, 0xAA02, 0xAA05]

ANSWERS_AFTER = 0.01  # 3:648 to 3:654
SIGNS_AFTER = 0.26  # 3:620 to 3:633


class Accessory:
    def __init__(self, car_end, chip, info, kept, report):
        self.files_offered = 0

        self.car_end = car_end
        self.chip = chip
        self.heard = []
        self.info = info
        self.kept = kept
        self.report = report

        self.signed_in = asyncio.Event()

    async def answer(self, number, body):
        parts = iap2.split_parts(body)

        # What the car does after another order isn't known
        self.heard.append(number)
        if self.heard[:len(SIGN_IN)] != SIGN_IN[:len(self.heard)]:
            self.report(f"The phone signs in by {' '.join(f'{number:04X}' for number in self.heard)}")

        match number:
            case 0x1D00:
                self.say(0x1D01, identification(self.info))
            case 0xAA00:
                self.say(0xAA01, [(0, self.chip.certificate)])
            case 0xAA02:
                signature = self.chip.sign(dict(parts)[0])

                await asyncio.sleep(SIGNS_AFTER)
                self.say(0xAA03, [(0, signature)])
            case 0xAA05:
                # LIVI's parts: the current the phone may draw, and whether it should charge. The values are a guess
                self.say(0xAE03, [(0, struct.pack(">H", 2400)), (1, b"\1")])
                self.signed_in.set()

                await asyncio.sleep(ANSWERS_AFTER)
                self.start_controls()
                self.ask_for_power()
            case 0xFFFA:
                for wanted, _ in parts:
                    if wanted in PLACES:
                        self.say(0xFFFB, [(0, text(PLACES[wanted]))])
            case 0x1D02 | 0x4155 | 0x4E0C | 0x5001 | 0x6801 | 0xAE01 | 0xFFFC:
                pass
            case _:
                raise ValueError(f"The car didn't ask for {number:04X}")

    def ask_for_calls(self):
        # The numbers are those of 3:1081 to 3:1089. That the parts are empty is a guess, from the length
        self.say(0x4154, empty_parts(*range(5), *range(7, 11)))

    def ask_for_power(self):
        # Five empty parts, by the length. Which of LIVI's six they are is a guess
        self.say(0xAE00, empty_parts(0, 1, 2, 4, 5))

    def ask_for_song(self):
        # The Lexus asks for 26 and 17 of them, by the length and the bits of 3:759, and which ones isn't known. An
        # iPhone answers these: the title, the length, the album and the artist, and the state, the place and the app
        self.say(0x5000, [(0, group(*empty_parts(1, 4, 6, 12))), (1, group(*empty_parts(0, 1, 7)))])

    async def run(self):
        await self.car_end.open()

        while True:
            session, number, body = await self.car_end.receive()

            if session == link.FILES:
                self.take_file(body)
            else:
                self.kept.note("phone", f"{number:04X}", length=6 + len(body), body=body)
                await self.answer(number, body)

    def say(self, number, parts):
        message = iap2.message(number, parts)

        self.kept.note("car", f"{number:04X}", length=len(message), body=message[6:])
        self.car_end.send(link.CONTROL, message)

    def start_controls(self):
        control = self.info["hidDevices"][0]

        # That the parts 1 and 2 hold these numbers from /info is a guess, from xcertplay's names for them
        self.say(0x6800, [
            (0, struct.pack(">H", 1)), (1, struct.pack(">H", control["hidVendorID"])),
            (2, struct.pack(">H", control["hidProductID"])), (4, BUTTONS)])

    def take_file(self, body):
        self.kept.note("phone", "file", body=body)

        # The first offer gets no answer, the second 2 bytes (2:2378). That they say "go on" is a guess, from xcertplay
        if body[1] == 4:
            self.files_offered += 1
            if self.files_offered > 1:
                self.car_end.send(link.FILES, bytes([body[0], 1]))


def empty_parts(*identifiers):
    return [(identifier, b"") for identifier in identifiers]


def group(*parts):
    return b"".join(iap2.part(identifier, value) for identifier, value in parts)


# All but the lists and the language is a guess, from LIVI and xcertplay. The serial number fills up the length
def identification(info):
    parts = [
        (0, text(info["oemIconLabel"])), (1, text(info["model"])), (2, text(info["manufacturer"])), (3, text("")),
        (4, text(info["firmwareRevision"])), (5, text(info["hardwareRevision"])), (6, SENDS), (7, ASKS_FOR), (8, b"\2"),
        (9, struct.pack(">H", 0)), (12, text("en")), *((13, text(language)) for language in info["hidLanguages"]),
        (16, group((0, struct.pack(">H", 0)), (1, text("CarPlay")), (2, b""), (3, b"\1"), (4, b""))),
        (18, group((0, struct.pack(">H", 1)), (1, text("Buttons")), (2, b"\1"))),
        (22, group((0, struct.pack(">H", 2)), (1, text("Location")), (17, b""), (18, b"")))]
    parts[3] = 3, text("0" * (IDENTIFICATION_LENGTH - len(iap2.message(0x1D01, parts))))

    return parts


def text(value):
    return value.encode() + b"\0"
