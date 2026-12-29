# Install FrogPlay

You check your dongle, save what's on it, and then put FrogPlay in its place. Read "The risk" before you start.

## Check your dongle

This takes a few minutes and changes nothing on the dongle.

1. Plug the dongle into a PC. With the PC or a phone, join the dongle's own Wi-Fi, as Ottocast's manual describes.
2. Open `http://192.168.1.101` in a browser. The first line of the page is made of three numbers, such as `25060512.1501.2`.
   - **The number in the middle** says which dongle it is, and it has to be `1501`. With another one, stop here, because this software isn't for your dongle.
   - **The other two** say which software from Ottocast is on it. This project was only tried with a dongle that showed `25060512.1501.2`. If yours shows something else around the `1501`, look at the second risk below before you go on.
3. Join your usual Wi-Fi again.

## The risk

There's no warranty, and two things can leave you with a dongle that doesn't work.

**1. The dongle loses power at the wrong moment of the install.** The install begins with a test. Right after that, it writes the small program that starts everything else, which takes about half a second. If the power goes in that half second, the dongle never starts again. Nothing here can repair it without opening its case. Going back to Ottocast's software has the same half second, near its end.

The same can happen if the command stops with an error and you unplug the dongle then. The error may have come in that half second. So leave the dongle plugged in, and run the command again first.

So plug the dongle straight into the PC, with nothing in between. Plug a laptop into its charger, and set the PC not to go to sleep. Then leave the dongle, the PC and its Wi-Fi alone until the command says "Done. The dongle can be unplugged". The install takes more than 20 minutes.

If the power goes at any other moment, the dongle isn't lost. "If the install stops early" says how to go on.

**2. The backup doesn't know your dongle's updater.** Ottocast's own updater helps to make the backup, and only some versions of it were tried. With another one, you still get the backup. But the dongle then stays in Ottocast's update mode, and unplugging it doesn't help. No way out of that has been tried yet.

Updates over your home Wi-Fi have neither risk. A new version goes beside the one you have, which keeps working if the power goes.

## What you need

- **An Ottocast U2-Air** that "Check your dongle" found to be the right one.
- **A country where a car may use Wi-Fi channel 149.** The dongle's own Wi-Fi can't use any other channel. Japan doesn't allow this one at all, and the United Kingdom only indoors. If you aren't sure about your country, look up its rules for Wi-Fi channel 149 first.
- **A PC with Wi-Fi and Windows 10,** version 2004 or newer. Windows 11 may work too, but wasn't tried.
- **[WSL](https://learn.microsoft.com/windows/wsl/install) with Ubuntu 24.04.** WSL is the part of Windows that runs Linux, and Ubuntu is the Linux to put in it. To install both, right-click PowerShell in the Start menu, choose "Run as administrator", and run `wsl --install -d Ubuntu-24.04`. Then restart the PC. Ubuntu asks you for a new user name and a password when it starts for the first time.
- **[usbipd-win](https://github.com/dorssel/usbipd-win/releases/latest),** which hands the dongle from Windows to WSL. For most PCs, it's the file whose name ends in `x64.msi`.

### Get the PC ready

You do this once, before the backup. The dongle isn't needed for it.

1. Open PowerShell and run `wsl -d Ubuntu-24.04 -u root`. What you type in this window now goes to Linux, as root, the user who may install programs there.
2. Install the programs that the next steps need:

   ```sh
   apt update
   apt install --yes build-essential curl gcc-arm-linux-gnueabihf git libusb-1.0-0-dev pkg-config
   ```

3. Get this project. Then get xfel, which talks to the dongle over USB, and have Linux find it from now on:

   ```sh
   git clone https://github.com/FrogAi/FrogPlay /opt/frogplay
   git clone --branch v1.4.0 https://github.com/xboot/xfel /opt/xfel
   make -C /opt/xfel
   echo 'export PATH=/opt/xfel:$PATH' >> /root/.bashrc
   ```

4. Close the window. Open PowerShell again and run this:

   ```powershell
   wsl -d Ubuntu-24.04 -u root --cd /opt/frogplay
   ```

   When the steps below say "WSL window", they mean one that you opened with this command.

5. In that window, get the software for the dongle. It goes into a folder called `software`:

   ```sh
   curl --location --remote-name https://github.com/FrogAi/FrogPlay/releases/latest/download/install.zip
   python3 -m zipfile --extract install.zip software
   ```

If you install a newer version from the PC later, run `git pull` in a WSL window first, and then step 5 again.

## Back up

This saves everything that's on the dongle, so that you can go back to Ottocast's software later. After that, it gets the dongle ready for the install.

Ottocast's updater changes a few of the dongle's settings for this. They're put back before anything is copied, so your backup has them as they were.

1. Plug the dongle into the PC, and have the PC join the dongle's own Wi-Fi. If the PC also has a network cable, unplug that. Windows may say that this Wi-Fi has no internet, which is normal. Then wait ten seconds, because WSL loses its connection for a moment when the PC changes networks.
2. In a WSL window, run these commands:

   ```sh
   python3 -B -m tools.first_access.build for-updater.img
   python3 -B -m tools.first_access.copy_memory 192.168.1.101 for-updater.img backup
   ```

   The first one makes a file for Ottocast's updater. The second one gives it to the dongle, and then copies the dongle's whole memory twice, into a new folder called `backup`.

3. Wait until it says "Done. Both copies are the same, and the dongle is in USB recovery". USB recovery is the state in which the PC can change what's on the dongle. Keep the dongle plugged in from here until the install is done. If you unplug it before that, it starts with Ottocast's software again.

   If it stops early, read the last few lines. If they say that the dongle stays in Ottocast's update mode, it's the second risk above, and another try doesn't help. Otherwise, or if the dongle lost power, unplug the dongle, plug it back in, and join its Wi-Fi again. Then run the second command with another name in place of `backup`, and use that name in all later steps.

4. Join your usual Wi-Fi again, and plug the network cable back in. Then wait ten seconds again.
5. Copy the backup from WSL to Windows:

   ```sh
   cp -r backup /mnt/c/Users/Public/Documents/frogplay-backup
   ```

   It's now in `C:\Users\Public\Documents`. From there, put another copy in a safe place, such as on a USB stick. If the folder in WSL is gone one day, put `/mnt/c/Users/Public/Documents/frogplay-backup` in place of `backup` in the commands below. The folder has two files of 16 MB each, `first.bin` and `second.bin`. Don't lose them, because Ottocast's software can't be put back without them. Don't share them either, because they hold Ottocast's software and your dongle's own serial number.

6. Right-click PowerShell in the Start menu, choose "Run as administrator", and run `usbipd list`. Find the line with `1f3a:efe8`, which is how a dongle in USB recovery shows up. The line begins with its bus ID, such as `2-3`. Allow WSL to use it, with your bus ID in place of `BUSID`:

   ```powershell
   usbipd bind --busid BUSID
   ```

7. Open another PowerShell window, this time without "Run as administrator", and keep a WSL window open too. Hand the dongle to WSL, again with your bus ID:

   ```powershell
   usbipd attach --wsl --busid BUSID --auto-attach
   ```

   To see whether it worked, run `usbipd list` again in the window from step 6. The dongle's line now says "Attached".

   Leave the new window open until the install is done. During the install's test, the dongle disconnects and comes back 20 times. That isn't a loss of power, and this window hands it to WSL again each time.

The dongle is now ready for "Install". If you'd rather stop here, unplug it and plug it back in, and it starts with Ottocast's software as before.

## Install

This replaces Ottocast's software on the dongle with this project's. Do it right after the backup, while the dongle is still attached to WSL and in USB recovery. If you change something on Ottocast's settings page after the backup, make a new one first.

1. In a WSL window, run this command with your country's code in place of `COUNTRY`:

   ```sh
   python3 -B -m tools.recovery.install backup software COUNTRY
   ```

   - `backup` is the folder that "Back up" made. Keep it, because every later install and the way back need it.
   - `software` is the folder with this project's software from "Get the PC ready".
   - `COUNTRY` is the two-letter code of the country you'll use the dongle in, in capitals, such as `US`. The dongle's Wi-Fi follows that country's rules. Nothing checks the code, so look at it twice. With a wrong one, CarPlay may not come up, or the dongle may use its Wi-Fi in a way that isn't allowed where you are.

2. Wait until it says "Done. The dongle can be unplugged". Until then, keep the dongle plugged in, the window with usbipd open and the PC awake. "The risk" says why.

   It begins with a test that takes about 10 minutes. The dongle starts a small part of the new software 20 times, and only when that worked each time does the install go on.

3. On your iPhone, open Settings, then Bluetooth. If the dongle is already in the list, tap the "i" next to it and choose "Forget This Device". Without that, the iPhone can't pair with it again.

4. Plug the dongle into your car and switch the car on. Tap "CarPlay Dongle" in your iPhone's Bluetooth list, and allow CarPlay when your iPhone asks. There's no code to compare. Do this right away, because the dongle takes the first device that pairs with it.

From then on, the dongle calls your iPhone each time you start the car. If CarPlay doesn't come up after a minute, unlock your iPhone. The Bluetooth list may show the dongle as "Not Connected" while you use CarPlay. That's normal, because CarPlay runs over Wi-Fi.

[Use FrogPlay](use.md) has the rest: the settings, updates and how to pair another iPhone.

To install a newer version from the PC, or to correct the country, get the newest software first. The end of "Get the PC ready" says how. Then put the dongle into USB recovery and run the install command again. Your iPhone stays paired.

### If the install stops early

Leave the dongle plugged in, because unplugging it now can be the first risk above. Read the last line, which says what went wrong.

- **It says what to do:** do that. If it asks for "the software from back then", it means the version that you were installing when it failed. The `install.zip` of every version is in [this project's releases](https://github.com/FrogAi/FrogPlay/releases).
- **It says that the flash chip or the startup stages aren't the ones "that our software was tried with":** the number fits, but this software still isn't for your dongle. Nothing on the dongle was changed. Unplug it and plug it back in, and it starts as before.
- **It says that xfel is still running:** run `pgrep xfel` in a WSL window now and then. When that prints nothing anymore, run the same command again.
- **It doesn't, or the PC went to sleep:** run `usbipd list` in PowerShell. If the dongle's line doesn't say "Attached", hand it to WSL as in step 7 of "Back up". Then run the same command again. What's already written stays, and only the test begins again.
- **The dongle lost power:** plug it back in, and run `usbipd list` in PowerShell.
  - If the list has `1f3a:efe8`, the dongle is in USB recovery already. Hand it to WSL and run the same command again.
  - If not, Ottocast's software still starts. Do steps 1 to 4 of "Back up" again, with `way-in` in place of `backup`, which only gets the dongle into USB recovery. Then hand it to WSL and run the same command again, still with your first backup. The new one isn't good for the way back, because the test has already changed a part of the dongle.
- **You want to give up:** go back to Ottocast's software as described below, before you unplug the dongle. Until the test has passed, Ottocast's software still starts, but the test takes the place of a part that its updates need.

## Put the dongle into USB recovery

The PC can only change what's on the dongle in USB recovery. While Ottocast's software is on it, "Back up" says how to get there. With this project's software, it goes like this:

1. Unplug any iPhone from the PC, because the dongle now shows up like one. Then plug the dongle in, open PowerShell with "Run as administrator", and run `usbipd list`. Find the line with `05ac:12a8`. If it says "Not shared", allow WSL to use it, with the bus ID from that line:

   ```powershell
   usbipd bind --busid BUSID
   ```

   In another PowerShell window, without "Run as administrator", hand it to WSL. Leave that window and a WSL window open until you're done with the dongle:

   ```powershell
   usbipd attach --wsl --busid BUSID --auto-attach
   ```

   When it worked, `usbipd list` says "Attached" in the dongle's line.

2. In a WSL window, run this command:

   ```sh
   python3 -B -m tools.recovery.ask
   ```

3. Wait until it says "The dongle is in USB recovery". On a PC that hasn't had this dongle in USB recovery before, WSL has to be allowed to use it there too. Step 6 of "Back up" says how. If the command has stopped with "Nothing changed for 90 s" by then, run it again.

If neither of the two copies of the software on the dongle starts anymore, the dongle goes into USB recovery by itself. The command then says so right away.

## Go back to Ottocast's software

This puts Ottocast's software and its settings back as they were in your backup.

1. Put the dongle into USB recovery.
2. In a WSL window, run the install command with only your backup's folder:

   ```sh
   python3 -B -m tools.recovery.install backup
   ```

3. Wait until it says "Done. The dongle can be unplugged". Until then, keep the dongle plugged in, the window with usbipd open and the PC awake, for the same reason as at the install. If the command stops early, do the same as there.
4. On your iPhone, choose "Forget This Device" for "CarPlay Dongle". You'll most likely have to pair the iPhone with the dongle again, as you did when it was new.
