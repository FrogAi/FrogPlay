# What the car asks for on its own and by hand. Each line of a script holds the seconds since RECORD was answered, then
# one of: back, give screen, give sound, leave, lift, limit, next, night, pause, picture, play, press, previous, siri,
# take screen, take sound, or touch with how far across and down, each 0 to 255

import asyncio
import struct

from tests.lexus import modes

HOLDS_FOR = 0.1  # Seconds that a button is down. Chosen

# Seconds from RECORD's answer to the car's first changeModes (2:1098 to 2:1120, 3:1096 to 3:1122)
WANTS_PICTURE_AFTER = 0.24
WANTS_SCREEN_AFTER = 1.27

# The bits of each control's report, from its description in /info
BUTTONS = {
    "back": ("Touchpad Button", 2),
    "next": ("MediaButtons", 1),
    "pause": ("MediaButtons", 8),
    "play": ("MediaButtons", 4),
    "press": ("Touchpad Button", 1),
    "previous": ("MediaButtons", 2),
}
RESOURCES = {
    "screen": modes.SCREEN,
    "sound": modes.SOUND,
}


class Hands:
    def __init__(self, changes, command, info, leave, who_has):
        self.changes = changes
        self.command = command
        self.leave = leave
        self.modes = who_has

        self.finger = 0, 0

        self.controls = {control["name"]: control["uuid"] for control in info["hidDevices"]}

    async def act(self, action, *what):
        if action in BUTTONS:
            control, bit = BUTTONS[action]

            await self.report(control, bytes([bit]))
            await asyncio.sleep(HOLDS_FOR)
            await self.report(control, b"\0")
        elif action == "give":
            await self.change(self.modes.give(RESOURCES[what[0]]))
        elif action == "leave":
            self.leave()
        elif action == "lift":
            await self.touch(0)
        elif action == "limit":
            # In catplay's words, as the next one. The logs have neither
            await self.command("setLimitedUI", params={"limitedUI": True})
        elif action == "night":
            await self.command("setNightMode", params={"nightMode": True})
        elif action == "picture":
            self.modes.keeps_screen = False
            await self.command("requestUI")
        elif action == "siri":
            # catplay's numbers for a button that goes down and up. That the Lexus asks this way is a guess
            await self.command("requestSiri", params={"siriAction": 2})
            await asyncio.sleep(HOLDS_FOR)
            await self.command("requestSiri", params={"siriAction": 3})
        elif action == "take":
            await self.change(self.modes.take(RESOURCES[what[0]], modes.TAKE))
        elif action == "touch":
            self.finger = [int(distance) for distance in what]
            await self.touch(1)
        else:
            raise ValueError(f"The car can't do {action}")

    async def change(self, *resources):
        async with self.changes:
            self.modes.settle(resources, await self.command("changeModes", params={"resources": resources}))

    # That reports go this way, and a press is one down and one up, is a guess, from catplay
    async def report(self, control, data):
        await self.command("hidSendReport", hidReport=data, uuid=self.controls[control])

    async def run(self, recorded, at_once, script):
        loop = asyncio.get_running_loop()

        if at_once:
            await asyncio.sleep(recorded + WANTS_PICTURE_AFTER - loop.time())
            await self.change(self.modes.give(modes.SCREEN), self.modes.take(modes.SOUND, modes.BORROW))
            await self.act("picture")
        else:
            await asyncio.sleep(recorded + WANTS_SCREEN_AFTER - loop.time())
            await self.change(self.modes.take(modes.SCREEN, modes.TAKE))

        for seconds, *action in script:
            await asyncio.sleep(recorded + float(seconds) - loop.time())
            await self.act(*action)

    async def touch(self, down):
        await self.report("SingleTouch Touchpad", struct.pack("<BHH", down, *self.finger))
