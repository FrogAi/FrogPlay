# CarPlay-Dongle

## Install

This replaces Ottocast's software on the dongle with this project's. Do it right after the backup, while the dongle is still attached to WSL and in USB recovery. If you change something on Ottocast's settings page after the backup, make a new one first.

1. In WSL, as root, go to this project's folder. Run this command with your own values in place of the three words in capitals:

   ```sh
   python3 -B -m tools.recovery.install BACKUP SOFTWARE COUNTRY
   ```

   - `BACKUP` is the folder with the backup of Ottocast's software. Keep it, because it's your way back, and use the same one for every later install.
   - `SOFTWARE` is the folder with this project's `files.bin`, `linux.bin`, `loader.bin` and `version`.
   - `COUNTRY` is the two-letter code of the country you'll use the dongle in, in capitals, such as `US`. The dongle's Wi-Fi follows that country's rules. Nothing checks the code, so look at it twice.

2. Wait until it says "Done. The dongle can be unplugged". Until then, keep the dongle plugged in, the window with usbipd open and the PC awake. "The risk" says why.

   It begins with a test that takes about 20 minutes. The dongle starts a small part of the new software 20 times, and only when that worked each time does the install go on.

3. On your iPhone, open Settings, then Bluetooth. If the dongle is already in the list, tap the "i" next to it and choose "Forget This Device". Without that, the iPhone can't pair with it again.

4. Plug the dongle into your car and switch the car on. Tap "CarPlay Dongle" in your iPhone's Bluetooth list, and allow CarPlay when your iPhone asks. There's no code to compare. Do this right away, because the dongle takes the first device that pairs with it.

From then on, the dongle calls your iPhone each time you start the car. If CarPlay doesn't come up after a minute, unlock your iPhone. The Bluetooth list may show the dongle as "Not Connected" while you use CarPlay. That's normal, because CarPlay runs over Wi-Fi.

To install a newer version from the PC, or to correct the country, put the dongle into USB recovery and run the install command again. Your iPhone stays paired.

### If the install stops early

Leave the dongle plugged in and read the last line, which says what went wrong.

- **It says what to do:** do that.
- **It doesn't, or the PC went to sleep:** see that usbipd still hands the dongle to WSL, and run the same command again. What's already written stays, and only the test begins again.
- **The dongle lost power:** put it into USB recovery as described below, then run the same command again.
- **You want to give up:** go back to Ottocast's software as described below, before you unplug the dongle. Until the test has passed, Ottocast's software still starts, but the test takes the place of a part that its updates need.

## Put the dongle into USB recovery

The PC can only change what's on the dongle in USB recovery. While Ottocast's software is on it, "Back up" says how to get there. With this project's software, it goes like this:

1. Plug the dongle into the PC and attach it to WSL with usbipd and `--auto-attach`, as you did for the backup. The first time, share it with usbipd once more before that. It's now listed like an iPhone, with the ID `05ac:12a8`, so unplug any real iPhone first.
2. In WSL, as root, go to this project's folder and run this command:

   ```sh
   python3 -B -m tools.recovery.ask
   ```

3. Wait until it says "The dongle is in USB recovery".

If neither of the two copies of the software on the dongle starts anymore, the dongle goes into USB recovery by itself. The command then says so right away.

## Pair another iPhone

If you chose "Forget This Device" on your iPhone, you can pair it again without a PC. Plug the dongle into your car, switch the car on, and unlock the iPhone. When "CarPlay Dongle" shows up in its Bluetooth list, tap it. Do this right away, because the dongle takes the first device that pairs with it.

The dongle works with one iPhone. To pair another one, have it forget the first:

1. Put the dongle into USB recovery.
2. In WSL, as root, go to this project's folder and run this command:

   ```sh
   python3 -B -m tools.recovery.forget
   ```

3. Wait until it says "Done. The dongle can be unplugged". The country stays saved. If the command stops early, run it again. If it then says that the settings are missing, run the install command again.
4. Pair the iPhone as in steps 3 and 4 of the install.

## Go back to Ottocast's software

This puts Ottocast's software and its settings back as they were in your backup.

1. Put the dongle into USB recovery.
2. In WSL, as root, go to this project's folder and run the install command with only your backup's folder:

   ```sh
   python3 -B -m tools.recovery.install BACKUP
   ```

3. Wait until it says "Done. The dongle can be unplugged". Until then, keep the dongle plugged in, the window with usbipd open and the PC awake, for the same reason as at the install. If the command stops early, do the same as there.
4. On your iPhone, choose "Forget This Device" for "CarPlay Dongle". You'll most likely have to pair the iPhone with the dongle again, as you did when it was new.
