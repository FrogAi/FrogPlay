# Numbers to beat

What Ottocast's own software, version 25060512.1501.2, did in a 2019 Lexus ES with an iPhone 13 Pro Max on 2026-12-22. Ours has to be faster.

| Start | The car was off for | From pressing start to CarPlay | The iPhone joined by itself |
| :- | :- | :- | :- |
| 1 | About 20 hours | Over 2 minutes, a miss | No |
| 2 | About 5 minutes | About 74 s, by calculation | No |
| 3 | About a minute | 54 s, read off a film | Yes |

## Each step

In seconds on the dongle's own clock, which starts about 5.5 s after the press.

| Step | Start 1 | Start 2 | Start 3 |
| :- | :- | :- | :- |
| The car sees the dongle | 5.7 | 5.7 | 5.7 |
| The car asks to swap USB roles | 7.1 | 6.8 | 7.3 |
| The car has signed in | 8.1 | 7.9 | 8.4 |
| CarPlay is set up with the car | 10.4 | 10.1 | 10.5 |
| The hotspot starts | 15.0 | 14.5 | 15.1 |
| The iPhone answers over Bluetooth | 84.7, by hand | 14.9 | 15.4 |
| The iPhone is on the hotspot | 85.7, by hand | 64.4, by hand | 43.4 |
| The iPhone's first picture | Not within 167 | 68.5 | 48.5 |

When CarPlay hasn't started 13 to 16 s after the iPhone answered over Bluetooth, Ottocast's software resets the hotspot and starts over, which costs 21 to 23 s. That happened four times in the first start, twice in the second and once in the third.

The three starts weren't alike. In the first, the dongle called another device that was paired with it before the iPhone. In the second, the iPhone was probably on the Wi-Fi at home. Before the third, the iPhone was meant to be kept off that Wi-Fi.

Two small programs of this project were in Ottocast's software during these starts, for getting into the dongle. They don't seem to have slowed it: Ottocast's own programs began 4.4 to 4.7 s after Linux, with them and without.

## Ours

Two starts in the same car with the same iPhone on 2026-12-27, with an earlier build of ours, from the log that the dongle keeps. The iPhone joined by itself both times. How long the car had been off and whether the iPhone was locked wasn't written down.

In seconds on the dongle's own clock again.

| Step | Start 1 | Start 2 |
| :- | :- | :- |
| The car asks to swap USB roles | 1.5 | 1.4 |
| The hotspot is open | 1.9 | 1.9 |
| The car has signed in | 2.5 | 2.5 |
| The set-up of CarPlay with the car begins | 2.8 | 2.9 |
| The iPhone answers over Bluetooth | 2.4 | 3.2 |
| The iPhone is on the hotspot | 3.3 | 4.7 |
| The iPhone's first picture | 4.8 | 5.8 |

That clock begins when Linux does. With Ottocast's software that's 1.8 s after the dongle comes on, measured after ten restarts. With ours it's 1.4 to 1.7 s, and 0.6 to 0.9 s of that is an estimate, for the time that Linux takes to unpack itself. So from the dongle coming on:

| | Ours | Ottocast's |
| :- | :- | :- |
| The hotspot | Open after 3.3 to 3.6 s | Begins to start after 16.3 to 16.9 s |
| CarPlay is on the screen | About 6 s and about 7 s | About 50 s in the fastest start, about 70 s in the next, and a miss |

Ottocast's log doesn't say when its hotspot is open. From what follows in the log, that's up to about a second later.

"On the screen" is the moment the dongle has the iPhone's first picture for the car. How long the car then takes to show it isn't in any log.

From pressing start it's about 4 s more with both: 54 s with Ottocast's, read off the film, and about 10 and 11 s with ours, by calculation. That's if the car powers the dongle equally fast each time.

## Pause, skip and play

Ours, on 2026-12-26 at a desk, with the same iPhone and Spotify, and a PC that plays the car. The PC sent the presses of the car's own music buttons. Pressing pause on the touchpad or on the iPhone goes another way and takes longer, and wasn't timed with this software. Nothing of this has been timed in a car yet.

Each time runs from the moment the PC sends the press until it would play the sound. The Lexus says that its sound is heard 35 ms after that, so the last column has that added.

| Press | Until | Presses | Middle | With the Lexus's 35 ms |
| :- | :- | -: | -: | -: |
| Pause | The music is silent | 9 | 0.15 s | 0.19 s |
| Skip | The old song is silent | 8 | 0.15 s | 0.19 s |
| Skip | The next song plays | 8 | 1.02 s | 1.06 s |
| Play | The music plays | 10 | 0.73 s | 0.77 s |

The recording has 0.14 s more in all but two of the plays, because the PC's USB connection stalled once and the rest of that recording came later. That's taken off here.

Nobody has measured this with Ottocast's software yet.

## Size

| | Ours | Ottocast's |
| :- | :- | :- |
| Linux | 2.2 MB | 2.0 MB |
| Everything else that runs | 3.5 MB | 7.9 MB |
| **Together** | **5.7 MB** | **9.9 MB** |
| Download for an update | Up to 5.7 MB | 7.4 MB |

Ours has the small program that starts Linux in the sum too, with 0.07 MB. Ottocast's is without the second system that only runs for updates, which takes 2.0 MB more, and without this project's two small programs. Neither counts the dongle's own startup program, which both use.

Ottocast's download has its Linux and most of its programs, but not the 2.5 MB of system files below them, which stay as they are. Ours has everything but the small program that starts Linux, and the dongle skips the parts of it that it already has in place.

The dongle keeps two copies of ours, so that an update that goes wrong can't leave it without one. So ours fills 11.3 MB of the dongle's 16 MB in all, and Ottocast's 11.9 MB.
