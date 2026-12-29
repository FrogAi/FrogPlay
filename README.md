# FrogPlay

**Wireless CarPlay without the long wait.**

The Ottocast U2-Air is a small dongle for your car's USB port. With it, CarPlay shows your iPhone's maps and music on the car's screen without a cable. FrogPlay is free, open-source software that replaces Ottocast's on that dongle. It's built to be fast and light.

[Install guide](docs/install.md) · [How to use it](docs/use.md) · [Get help](#get-help)

## What you get over Ottocast's software

| | FrogPlay | Ottocast's software |
| :- | :- | :- |
| **CarPlay is on the screen after** | About 6 and 7 seconds, in two starts | About 50 seconds, in the fastest of three starts |
| **The dongle is ready for your iPhone after** | About 3.5 seconds, in both starts | About 17 seconds, in all three starts |
| **Your iPhone connected by itself** | In 2 of 2 starts | In 1 of 3 starts |
| **Pause: the music stops after** | About 0.2 seconds | Not measured yet |
| **Skip: the old song stops after** | About 0.2 seconds | Not measured yet |
| **Skip: the next song plays after** | About 1 second | Not measured yet |
| **Play: the music plays after** | About 0.8 seconds | Not measured yet |
| **Size of the software** | 5.7 MB | 9.9 MB |
| **Download for an update** | Up to 5.7 MB | 7.4 MB |
| **Updates** | By themselves over your home Wi-Fi, if you set that up | By hand, on a web page |
| **Settings** | On the car's screen, so far only in the 2019 Lexus ES | On a web page, in any car |
| **Touchpad in the 2019 Lexus ES** | Vibrates | Doesn't vibrate |
| **iPhones it remembers** | One | Several |

The starts were in a 2019 Lexus ES with an iPhone 13 Pro Max, timed from the moment the dongle comes on. Pause, skip and play are for the car's own music buttons. They were measured at a desk, with the same iPhone and a PC in place of the car. [How each one was measured](docs/numbers-to-beat.md)

## Why you'd want it

- **Less waiting.** After you've paired your iPhone once, the dongle connects to it each time you start the car. If nobody has touched your iPhone for a while, you'll often have to unlock it first.
- **Quick music buttons.** In the tests at a desk, a press on the car's pause button stopped the music almost at once.
- **Automatic updates, if you want them.** [Tell the dongle your home Wi-Fi](docs/use.md#get-updates) once, from your PC. From then on, it gets new versions by itself while no car is using it. If your Wi-Fi doesn't reach your car, plug the dongle into a charger at home now and then.
- **No account, and nothing to install on your iPhone.** The dongle only goes online for those updates.
- **A way back.** You save Ottocast's software on your PC first, so you can put it back later.

## Will it work for you?

FrogPlay has been tried with one U2-Air, one iPhone 13 Pro Max and one car, the 2019 Lexus ES. Whether it works with others isn't known.

You need:

- **An Ottocast U2-Air.** The U2-Air Pro is a different dongle, and FrogPlay isn't for it. [Check which one you have](docs/install.md#check-your-dongle) first. That takes a few minutes and changes nothing on the dongle.
- **An iPhone.** Android Auto doesn't work with FrogPlay. The dongle works with one iPhone, until you switch it to another.
- **A car that has CarPlay with a cable.** If its screen doesn't show the dongle's settings, you can still [set up updates and switch to another iPhone](docs/use.md).
- **A PC with Wi-Fi and Windows 10,** to install FrogPlay, to set up updates, and to go back to Ottocast's software. Windows 11 may work too, but wasn't tried.
- **A country that allows Wi-Fi channel 149 in cars.** The dongle's own Wi-Fi can't use any other. The United States and Canada allow it. Japan doesn't, and the United Kingdom only allows it indoors. For another country, look up its rules first.

## Install it

Versions to install are on the [releases page](https://github.com/FrogAi/FrogPlay/releases). If it's empty, the first one isn't out yet.

The [install guide](docs/install.md) goes through it step by step. You add Linux to Windows and type commands, and the last step alone takes more than 20 minutes.

There's no warranty. Two things can leave you with a dongle that doesn't work. One is a loss of power in one particular half second of the install, or of going back. The other is a version of Ottocast's software that FrogPlay wasn't tried with. [Read about both](docs/install.md#the-risk) before you start.

## Get help

If something doesn't work or isn't clear, [ask on GitHub](https://github.com/FrogAi/FrogPlay/issues/new), which needs a free account. Everyone can read what you write there, so leave out private things, such as your Wi-Fi's name and password.

## More

- [How it's built](docs/design.md), and how to [build it from the source code](docs/build.md) if you want to change it
- FrogPlay isn't made or approved by Apple, Lexus or Ottocast.
- FrogPlay is under the MIT license, apart from the parts made for Linux, which are under the GPL-2.0. [This list](docs/borrowed-parts.md) says which those are, and what others wrote.
