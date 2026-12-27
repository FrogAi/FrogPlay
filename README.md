# FrogPlay

This is free software for the Ottocast U2-Air, a small USB dongle that lets a car with wired CarPlay use CarPlay without the cable. It replaces the software that comes on the dongle.

**This isn't finished yet.** So far it has only run at a desk, with one U2-Air, one iPhone 13 Pro Max and a PC that plays the part of the car. It hasn't run in a real car, and there's nothing to download yet. The first version comes after a test in a 2019 Lexus ES. It isn't made or approved by Apple, Lexus or Ottocast.

What you get:

- **CarPlay without the cable.** After you've paired your iPhone once, the dongle calls it each time you start the car. An iPhone that has been lying untouched for a while often doesn't hear that until you unlock it.
- **Settings on your car's screen,** if the car has a touchpad that the dongle knows. So far that's only the one beside the seat in the 2019 Lexus ES. In other cars, they may not show up.
- **Updates over your home Wi-Fi,** if you set them up.
- **A way back.** You save Ottocast's software before you install this, so that you can put it back later.

Start with "Check your dongle". If something doesn't work or isn't clear, [open an issue on GitHub](https://github.com/FrogAi/FrogPlay/issues), where everyone can read it.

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

## Change the settings

The dongle has a page of its own on your car's screen, if the car has a touchpad that the dongle knows. So far that's only the one beside the seat in the 2019 Lexus ES. If your car doesn't show the page, you can still get updates and pair another iPhone, as the next parts say.

To open the page, press "Dongle" among CarPlay's apps. Move around with the touchpad, press it to choose, and use its back button to go back. The "Dongle" icon takes the place of your car's own icon, so the way to your car's menu is on this page now.

- **Lexus Menu:** goes to your car's own menu, for example to the radio.
- **Forget iPhone:** lets another iPhone pair with the dongle. "Pair another iPhone" has the steps.
- **Full Access:** whether your iPhone keeps everything available while you drive. At first it's on "Only when parked", and your car can have the iPhone hide the keyboard, long lists and the phone's number pad. With "Also while driving" they stay, for the driver too, until you switch it back. Typing or reading a list at the wheel can cause a crash, so leave that to a passenger. A change works at once.
- **Updates:** with "On", the dongle gets new versions of its software by itself, as "Get updates" describes. "Off" stops that. "Needs Wi-Fi" means that the dongle doesn't know your home Wi-Fi yet.
- **Home Wi-Fi:** shows which Wi-Fi the dongle uses for updates, and when it last checked for one. You can have it forget that Wi-Fi here, but add one only from the PC, as "Get updates" says.
- **Restart:** restarts the dongle. CarPlay stops, and then comes back by itself. If the screen is frozen, unplug the dongle and plug it back in instead.

## Get updates

The dongle can get new versions of its software by itself, over your home Wi-Fi. They come from this project's releases on GitHub. If you don't set this up, CarPlay works all the same, and you can update from the PC.

1. In your router's settings, check your home Wi-Fi. Its security has to be WPA2, or WPA2 together with WPA3, and its name can't be hidden. Otherwise the dongle can't join it.
2. Put the dongle into USB recovery, and keep it plugged in until step 5 is done.
3. In a WSL window, run this command:

   ```sh
   python3 -B -m tools.recovery.home
   ```

4. Type in your Wi-Fi's name and its password. The password doesn't show while you type. The command can't tell whether they're right, so type both carefully.
5. Wait until it says "Done. The dongle can be unplugged". If the command stops early, run it again. If it then says "This dongle doesn't have our software's settings", install the software again, as the end of "Install" says, and then run this command again. After that, pair your iPhone as in steps 3 and 4 of "Install".

This also switches "Updates" on. Your iPhone stays paired, and your other settings stay as they are.

If your Wi-Fi gets a new name or a new password, do these steps again.

The dongle doesn't keep your password, but it keeps a key made from it, and that key opens your Wi-Fi. If your dongle gets stolen or lost, change your Wi-Fi's password. Before you give the dongle away, put it into USB recovery and run `python3 -B -m tools.recovery.home forget`, and then `python3 -B -m tools.recovery.forget`. Keep the dongle plugged in until the second one is done too. After that, the key is gone, and the next owner can pair an iPhone. "Forget" on the dongle's page isn't enough for this, because the old key can stay in the dongle's memory for a long time.

### When it updates

The dongle checks for a new version once each time it gets power, and once after each drive. It does so when no car has used it for a minute. After a drive, that works if your car's USB port stays on for a while and your Wi-Fi reaches the car. If not, plug the dongle into a USB charger at home now and then, for about five minutes.

To see whether it works, look at "Home Wi-Fi" on the dongle's page. If it still says "No check yet" after five minutes at a charger at home, the name or the password may have a typo. Do the steps above again. If the last check was long ago, plug the dongle into a charger at home. If that changes nothing, your Wi-Fi may have a new name or password.

If your car doesn't show the page, put the dongle into USB recovery and run `python3 -B -m tools.recovery.log`. It prints what the dongle did at its last starts, and after that you can unplug the dongle. "no update: there's no newer version" means that it works. "no update: the home Wi-Fi is out of reach, or its password is another one" means that it doesn't. To stop the updates there, run `python3 -B -m tools.recovery.home forget`.

You can unplug the dongle or start your car in the middle of an update. The version you had keeps working, and the update goes on the next time.

## Pair another iPhone

The dongle works with one iPhone at a time, so it has to forget the one it has before another can pair. The country, your home Wi-Fi and your other settings stay.

If you only chose "Forget This Device" on your iPhone, you can pair it again. Plug the dongle into your car, switch the car on and unlock the iPhone. When "CarPlay Dongle" shows up in its Bluetooth list, tap it. Do this right away, because the dongle takes the first device that pairs with it.

**If your car shows the dongle's page, and the first iPhone is connected:**

1. Have the other iPhone with you in the car. If its Bluetooth list already has "CarPlay Dongle", tap the "i" next to it and choose "Forget This Device".
2. On the dongle's page, choose "Forget iPhone", and then "Forget". CarPlay stops, and the dongle restarts.
3. In the other iPhone's Bluetooth list, tap "CarPlay Dongle", and allow CarPlay when it asks. Do this right away, because the dongle takes the first device that pairs with it.

**If you can't open the page, and you have the first iPhone with you:**

1. In the first iPhone's Bluetooth list, tap the "i" next to "CarPlay Dongle" and choose "Forget This Device". If the other iPhone has it in its list too, do the same there.
2. Plug the dongle into your car, switch the car on, and keep the first iPhone unlocked and close by. The dongle notices that this iPhone has forgotten it.
3. When "CarPlay Dongle" shows up in the other iPhone's Bluetooth list, tap it, and allow CarPlay when it asks. Do this right away, because from then on the dongle takes the first device that pairs with it.

**If the first iPhone is gone, or someone else's device paired first:**

1. Put the dongle into USB recovery.
2. In a WSL window, run this command:

   ```sh
   python3 -B -m tools.recovery.forget
   ```

3. Wait until it says "Done. The dongle can be unplugged". If the command stops early, run it again. If it then says "This dongle doesn't have our software's settings", install the software again, as the end of "Install" says. After that, set up your home Wi-Fi and your other settings again.
4. Pair the iPhone you want to use, as in steps 3 and 4 of "Install".

## Go back to Ottocast's software

This puts Ottocast's software and its settings back as they were in your backup.

1. Put the dongle into USB recovery.
2. In a WSL window, run the install command with only your backup's folder:

   ```sh
   python3 -B -m tools.recovery.install backup
   ```

3. Wait until it says "Done. The dongle can be unplugged". Until then, keep the dongle plugged in, the window with usbipd open and the PC awake, for the same reason as at the install. If the command stops early, do the same as there.
4. On your iPhone, choose "Forget This Device" for "CarPlay Dongle". You'll most likely have to pair the iPhone with the dongle again, as you did when it was new.

## Build it yourself

You only need this if you want to change the software.

1. A dongle gets its updates from the address in the file `carplay/publisher`, and checks them with the key in there. To have yours take your own builds, put your own address and key into that file first. The top of `tools/update.py` says how to make a key.
2. In a WSL window, install the programs that build it. They need about 4 GB of room:

   ```sh
   apt install --yes bc bison cmake flex patch python3-cryptography squashfs-tools
   curl --proto '=https' --tlsv1.2 --silent --show-error --fail https://sh.rustup.rs | sh -s -- -y
   curl https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz | tar --directory /opt --extract --xz
   echo 'export PATH=/opt/zig-x86_64-linux-0.17.1:$PATH' >> /root/.bashrc
   ```

   Then close the window and open a new WSL window, so that Linux finds them.

3. In a WSL window, build everything into the folder `build`, and pack it into the folder `my-software`:

   ```sh
   python3 -B -m tests.check build none
   python3 -B -m tools.pack build VERSION my-software
   ```

   The first command takes about 20 minutes, or longer on a slower PC, and shows nothing for most of that time. The folder `build` needs about 5 GB of room.

   In place of `VERSION`, put a whole number that's higher than the one in `software/version`. A dongle only updates itself to a higher version than it has. If you pack again later, put a new name in place of `my-software`, because the folder can't be there yet.

   `none` means that no tests run. The top of `tests/check.py` says how to run them. Some need Ottocast's files and a recording of a car, which aren't part of this project.

4. Install it as "Install" describes, with `my-software` in place of `software`.
5. If you put in your own address, dongles with your software look there for newer builds. The top of `tools/update.py` says how to make the file that your address has to offer.

## License

This project is under the MIT license, apart from `linux/` and `tools/first_access/recovery_mark.c`. Those are under the GPL-2.0, like Linux itself, because they're made for it. [`docs/borrowed-parts.md`](docs/borrowed-parts.md) lists what others wrote, each part with its license.
