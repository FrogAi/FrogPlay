# Use FrogPlay

Some steps here need the PC that you installed FrogPlay with. [The install guide](install.md) explains what a WSL window and USB recovery are.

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
2. [Put the dongle into USB recovery](install.md#put-the-dongle-into-usb-recovery), and keep it plugged in until step 5 is done.
3. In a WSL window, run this command:

   ```sh
   python3 -B -m tools.recovery.home
   ```

4. Type in your Wi-Fi's name and its password. The password doesn't show while you type. The command can't tell whether they're right, so type both carefully.
5. Wait until it says "Done. The dongle can be unplugged". If the command stops early, run it again. If it then says "This dongle doesn't have our software's settings", install the software again, as the end of ["Install"](install.md#install) says, and then run this command again. After that, pair your iPhone as in steps 3 and 4 there.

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

1. [Put the dongle into USB recovery](install.md#put-the-dongle-into-usb-recovery).
2. In a WSL window, run this command:

   ```sh
   python3 -B -m tools.recovery.forget
   ```

3. Wait until it says "Done. The dongle can be unplugged". If the command stops early, run it again. If it then says "This dongle doesn't have our software's settings", install the software again, as the end of ["Install"](install.md#install) says. After that, set up your home Wi-Fi and your other settings again.
4. Pair the iPhone you want to use, as in steps 3 and 4 of ["Install"](install.md#install).
