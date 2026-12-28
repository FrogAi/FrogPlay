# Design

How the software on the dongle is put together. A line says so where something isn't built yet. A number says where it comes from: *measured* on a dongle, *counted* from sizes and speeds, *estimated*, or *chosen*.

## Programs

| Program | What it does | When it ends |
| :- | :- | :- |
| `init` | The first program Linux starts. It counts this start (see "The flash"), opens its copy's packed files, and starts `carplay`. From then on it keeps the log of starts, says when the start was a good one, and starts `carplay` again when that ends | Linux restarts the dongle |
| `carplay` | Everything else: the drivers, Bluetooth, the car, the iPhone, sound, settings, updates | `init` writes down why, ends what's left of the hotspot, and starts it again |
| `hostapd` | The hotspot | `carplay` ends too, and `init` starts both again |
| `carplay update` | Fetches, checks and writes an update | `carplay` opens the hotspot again |
| `wpa_supplicant` | Joins the home Wi-Fi for that | The update gets no address there, and ends |

- `init` is a small program of its own inside Linux's file, since `carplay` lies in the packed files that it has to open first. Both copies hold the same Linux, so it reads in the loader's word START which one it belongs to. When that's neither, it ends without a write. So Linux started from memory on a dongle that still has Ottocast's software never touches the flash.
- `init` owns all that only an installed dongle has: the count of starts in the clock chip, the record of both copies, the log of starts and the light. It learns what to do from four lines that `carplay` prints (`states.rs`). So `carplay` is the same program in a test from memory, and nothing in it asks whether it's installed.
- `carplay` starts `hostapd` with the settings from the storage. For an update it stops it and starts the last two in its place, since the radio can't do both at once. They're programs of their own because an ended program is no worse than a loss of power, which an update has to stand anyway. So a car never waits for one.
- What ends by itself is started again once. If it ends again before CarPlay has run, or the radio isn't there within its limit, the dongle restarts. That's one more failed start, so a version that can't run loses its turn.
- No other program runs. Linux does the Bluetooth connections, the hotspot's radio, and the network. `carplay` does the rest itself, giving out addresses and finding names on the network included.

`carplay` feeds the watchdog from its main loop, `init` never does. So a `carplay` that hangs restarts the dongle within 16 seconds, the longest this watchdog can wait, or 24 right after the program has opened it (measured in the emulator).

## Inside `carplay`

**One main loop** waits for whatever comes next: the car, the iPhone, Bluetooth, or a timer. It never sleeps for a fixed time and never asks over and over. It feeds the watchdog each time a timer of 5 seconds goes off (chosen).

**The sound is in that loop too.** It's unpacked packet by packet when the car is due to get it, never a whole burst. A thread of its own with real-time priority comes only if music has gaps without one.

**Files**, each with one job:

| File | Job |
| :- | :- |
| `accessory.rs` | The accessory messages inside a CarPlay session, where they go on without Bluetooth |
| `addresses.rs` | Gives each device on the hotspot an address, and asks for one at home |
| `apple_chip.rs` | Has the Apple chip sign, and reads its certificate once in each start |
| `bluetooth.rs` | Calls the iPhone, takes its call, and holds the connection to it |
| `cable.rs` | The cable to the car: an iPhone on it, the swap of USB roles, and back |
| `car.rs` | What the car is told in the accessory protocol: which iPhone we are. What goes on between the car and the real one |
| `clock.rs` | The iPhone's clock, which every time in its session is by, and ours, which the car goes by |
| `clock_chip.rs` | The words that outlive a restart, and the restart itself |
| `copies.rs` | The record of both copies in the flash: which one goes first |
| `description.rs` | What the iPhone is told about the car |
| `display.rs` | The car's screen, picture by picture |
| `dongle.rs` | The dongle's USB port: which role it has, and its way into USB recovery |
| `drive.rs` | Only in tests: a drive with a made-up iPhone, whose parts are in `drive/` |
| `drivers.rs` | Loads the drivers |
| `fetch.rs` | Reads a file from a web server, from any place in it on |
| `flash.rs` | Reads, writes and erases parts of the flash |
| `h264.rs` | Packs a picture of ours for the car's screen, down to its bits in `h264/` |
| `home.rs` | Gets onto the home Wi-Fi, and from there to the internet |
| `hotspot.rs` | Opens the hotspot, and answers there who asks for an address or for our CarPlay |
| `iap2.rs` | Apple's accessory messages, which both halves speak, from either end |
| `init.rs` | The program `init` |
| `invite.rs` | Says on the car's network that an iPhone is there, and where the car's CarPlay is once the car asks for us |
| `line.rs` | A connection that nobody ever waits for, encrypted or not |
| `linux.rs` | What Rust's library doesn't have of Linux: Bluetooth's connections, news about devices and networks, some settings of connections, and waiting for several things at once |
| `log.rs` | The log of starts |
| `main.rs` | The main loop, and the order of a start |
| `microphone.rs` | What the car's microphone hears, as the iPhone wants it |
| `modes.rs` | Who has the screen and the sound while no iPhone is there to say it, and how our page gets the iPhone's screen |
| `names.rs` | What's said and asked on a network about who has CarPlay where |
| `networks.rs` | Finds the car's network, and has Linux use it |
| `opus.rs` | Unpacks Opus, and packs what the microphone hears |
| `page.rs` | The settings page: what's on it, and what the touchpad does there. `page/look.rs` is how it looks, and `page/canvas.rs` what that's drawn with |
| `pairing.rs` | Bluetooth's settings, and who may pair and connect |
| `password.rs` | The password step of the iPhone's first pairing |
| `phone.rs` | What the iPhone is told in the accessory protocol: who we are, the hotspot, and where our CarPlay is |
| `plist.rs` | Reads and writes Apple's property lists |
| `pose.rs` | What the car reads from an iPhone on a cable, and the answers to what it asks one |
| `random.rs` | Random numbers, and names made of them |
| `requests.rs` | The form of what's asked and answered on a CarPlay connection |
| `screen.rs` | The iPhone's screen, picture by picture |
| `secrecy.rs` | The keys that come from a shared secret, and the encrypted pieces of a connection |
| `services.rs` | Tells an iPhone what the dongle offers over Bluetooth, and finds the same on the iPhone |
| `set_up.rs` | What every first program needs from Linux |
| `settings.rs` | What the settings page shows and changes |
| `sign_in.rs` | Signs the iPhone in on its CarPlay connection: the pairing, the short check, and the chip's proof. Asks the car for its chip's proof |
| `signal.rs` | How well the dongle hears its iPhone over Wi-Fi, for the log |
| `sound.rs` | A sound of the iPhone's: holds it packed, asks for what's missing of music, and unpacks it when its turn comes |
| `speaker.rs` | One of the car's streams for sound: which format it gets, packet by packet by our own clock, and what its microphone sends back |
| `states.rs` | The four lines that `init` waits for |
| `storage.rs` | The settings and the pairing, which outlive a loss of power |
| `streams.rs` | What a session has beside the connection where the iPhone asks: one where we do, the clock, the streams |
| `timings.rs` | How long things take while CarPlay runs, for the log |
| `touchpad.rs` | What the car's touchpad and its buttons mean for our page |
| `turn.rs` | One turn of the car as our USB device, from the swap to its end |
| `update.rs` | Checks an update, and writes it into the spare copy |
| `updater.rs` | The two programs that look for an update, and what `carplay update` does |
| `usb.rs` | The car's end of the accessory protocol on the cable |
| `wired.rs` | The car's half: the wired CarPlay session |
| `wireless.rs` | The iPhone's half: the wireless CarPlay session |

**What's special to the U2-Air** is in these places:

- `carplay/src/dongle.rs`: how the USB port changes roles, and how to get into USB recovery
- `carplay/src/apple_chip.rs`: which bus the Apple chip is on
- `linux/options` and the hardware description in `linux/source`, which has the ports of Bluetooth, Wi-Fi and the light
- `loader/flash.rs` and `loader/loader.ld`
- the layout of the flash, below
- the dongle's name, in `carplay/src/phone.rs`, and in `carplay/src/update.rs` and `tools/update.py`, so that no other one takes its updates
- `tools/recovery`: its startup stages, its flash chip, and what the clock chip and the watchdog have to be told

## The order of a start

Nothing here waits for a fixed time. Each step starts when what it needs is there, and steps with the same need run side by side.

| Step | Needs |
| :- | :- |
| Show the car an iPhone on a cable | Linux |
| Read the settings and the pairing | Linux |
| Load the Bluetooth driver, then the Wi-Fi driver, which can't start its half of the radio while Bluetooth's is held off | Linux |
| Open the hotspot | Wi-Fi driver, settings |
| Call the paired iPhone | Hotspot open, Bluetooth ready, pairing, and a car that has asked us to swap (`0x51`) |
| Send the hotspot's details | The iPhone asks for them over Bluetooth, the hotspot is open, and a car has asked us to swap |
| Answer the iPhone's address request | The iPhone is on the hotspot |
| Tell the iPhone where our CarPlay is, so that it comes there | The iPhone says that CarPlay can start, and the car's description |
| Set up the iPhone's session | The car's description |
| Swap USB roles | The car asks |
| Set up the car's session | The car is back as a device |
| Open the car's screen | The iPhone's picture |

- **The two halves never wait for each other, apart from two things.** The iPhone's session needs the car's description, and the car's screen needs the iPhone's first picture.
- **The iPhone on the cable is in our program,** through what Linux calls a raw gadget: Linux passes on every question of the car, and the program answers it. Linux's usual ways can't show what an iPhone does. One refuses its sound part, which is in the configuration that the Lexus picks, one takes a single configuration, and Linux's own sound and keyboard parts look different from an iPhone's. Linux's documentation calls raw gadget a tool for tests, since a program can describe a broken device with it. Ours only ever describes this one. It has a thread of its own, so the car gets its answers while everything else still starts.
- **The network to the car comes up by itself,** beside the accessory protocol, and neither waits for the other.
- **No car, no call.** On a charger the iPhone is left alone, also when it calls by itself: it only gets the hotspot's details once a car has asked us to swap. Otherwise it would leave the Wi-Fi it has (seen when one was paired without a car). And the dongle can fetch an update there. The Lexus asks us to swap 1.0 to 1.5 s after its first question (measured in the car). A call at that question would come sooner. Whether that's worth it is for the work on the starting time.
- **The start is ready** once the car can see the dongle, the hotspot is open and Bluetooth answers. `carplay` says so, and `init` writes 3 to START and takes the recovery mark away. When that takes more than 20 seconds (chosen, ten times what it takes from the flash), `init` restarts the dongle. A hang before that gives the other copy its turn, and a second one in a row ends in USB recovery until the dongle is unplugged. A hang after it counts as a failed start. A 4 in START is for a restart that was planned: the one into USB recovery that the PC asks for, the one after an update, and the ones from the settings page. For the last three `carplay` ends, and `init` writes down what's still in memory for the log of starts and restarts the dongle.
- **The car's description is read at every start,** and the iPhone's session waits for it. The Lexus gives its screen and its controls new IDs each time (measured in the car), so an iPhone that went ahead with the last ones would have to start over.
- **The car is held after its session is set up, before its screen opens.** The log keeps how long the car stays there, and whether it gives up.
- **The hotspot stays up when the iPhone is slow.** Ottocast's software takes it down after 12 s and starts over, which lost about 21 s each time (measured in the car).
- **A question to the network is asked again** after 0.25 s, then after twice as long each time, up to every 2 s (chosen). It's also asked at once when the network comes up. Another project lost 5 s to one lost question.

### Time

Counted from the restart. No estimate here is a target.

| Until the hotspot is open | Seconds | From |
| :- | -: | :- |
| Ottocast's two startup stages | 0.34 | measured in ten starts |
| The small loader reads Linux | 0.4 | measured, 1.9 MB with its checksum. The flash alone would take half of that at 80 Mbit/s |
| Linux unpacks itself | 0.6 to 0.9 | estimated |
| Linux until the first program | 0.2 | measured |
| Drivers, random numbers, the hotspot | 1.5 | measured in ten starts from the flash. From memory it's 0.9 |

| From the hotspot to the first picture | Seconds | From |
| :- | -: | :- |
| The iPhone's half: call, sign in, join, session | 1.4 to 4.9 | estimated, with other projects' and Ottocast's times |
| The car's half: swap, sign in, session | 4.7 | measured with Ottocast's software, from the car seeing the dongle to its session |

## What goes through

**The picture** isn't unpacked. The main loop reads one whole picture, opens the iPhone's encryption in place, puts on the car's, and writes it. It has to hold a whole picture, since the iPhone's proof that nothing was changed is at its end. It holds one at most: when the car is slower, the program stops reading, and the iPhone has to wait. Whether it then leaves pictures out or sends them late gets measured, against the limit below.

**The car's first picture is always a whole one,** whichever half is ready first. The iPhone starts each stream of pictures with one, and all of them wait in the iPhone's own connection until the car's screen is open. So nothing is kept here, and the iPhone isn't asked for one.

**Sound to the car** arrives packed and leaves unpacked, at a rate that the car lists. It waits packed, and the car needs music 0.45 s after its first packet came, since the iPhone sends it in bursts, and all but the first come up to 0.43 s late (measured in seven songs). There's no quicker way for music over Wi-Fi: an iPhone that isn't offered this stream plays its music by itself, and nothing else that a car can offer or ask for made it send sooner (tried). From then on the car gets each packet by our clock, which is the one it asks for, 73 ms before it's due (chosen), so a short halt here isn't heard. A packet that isn't here yet has those 73 ms too. A song stays as far behind as it began, but for the two clocks, which drift apart by about 0.1 s in an hour (counted). After some hours without a pause it may run dry. Right after an iPhone joined the hotspot it may too, since a burst came up to 0.52 s late there (measured). Then it's silent until the next packet comes and for 80 ms more, and stays so much later. Within a song some bursts come up to 78 ms later than others (measured), and without that wait each of them could halt it again. Only after a second without a packet does a song begin anew and wait 0.45 s again (chosen). It's also more behind when the car was slow to open its stream. The next pause or skip makes up for it: it throws away what's held, at once. The car's stream stays open for a second without music, silent, since the Lexus takes half a second to open a new one, and a skip would have to wait for that.

**A button in the car that ends a song** ends it here, at once. The iPhone sends on for a while: Spotify plays for another quarter of a second and then fades out (measured), and all of that would be heard half a second later still. So after next, previous or pause, what the iPhone played before it did it isn't heard, and the next song is, from where it gets loud again. An app that does nothing on such a press is silent for about 1.1 s. Two things are lost or heard that shouldn't be: without a dip in between, which Spotify makes, up to 0.7 s of what begins right behind the press are missing, and where the old song falls almost silent for a moment as it goes, its last quarter of a second can come through. A press on the touchpad may be anything, so there the song only ends once the iPhone has sent the first silent packet, and what's before that isn't heard. In a podcast, a press right at a silent moment takes up to 0.45 s of speech with it.

**Directions, messages and ringing** are Opus, and begin after 0.15 s, since they come packet by packet. A direction goes to the car's second stream for sound, which plays over the first, and all else shares the first with the music: the newest has it. Opus gives any rate by itself, so each gets the iPhone's own where the car has that for it, and the car's best where not. The iPhone closes such a stream once it has sent the last packet. What still waits here then goes to the car to its end, or the car would never get a sound that's shorter than the half second it takes to open its stream. Only a newer sound for the same stream of the car's cuts it off. When the iPhone gives the sound away together with it, the car's stream closes right behind the last packet, and whether the Lexus still plays that is for the car to show. A song that stays open under a ring isn't kept meanwhile, and comes back where it is by then.

**A talk,** which is a call or Siri, is such a sound of the iPhone's with the car's microphone beside it. The car is asked for both ways at once, at the iPhone's own rate where it has that for both, and the best that it has where not. What the microphone hears comes unpacked at the car's own rate, and goes on to the iPhone as Opus, 20 ms a packet, as soon as there's enough for one. Opus takes any rate of the car's, so nothing is converted. It uses its part for music, at 64 kbit/s and the least effort. Of a voice at 24 kHz, that kept more than all of Opus's own choices for speech: the strength of its frequencies was off by 0.7 dB in place of 1.3, on the PC with two computer voices. It takes 3% of the processor in place of 21. It ends when the iPhone closes its stream, or gets a newer sound that isn't a talk. No more than the newest 0.16 s of a talk wait here, since it would otherwise stay behind by as long as the car took to open its stream, or as we were halted. Whoever calls is heard 0.2 s later, as measured on the PC, and the Lexus says that it takes 0.08 s itself. While a car takes 11 s to open its stream, what's said is lost, but neither the rest nor the session.

**Buttons, touchpad and vibration** pass through as they come, but for a finger on our settings page, and so does whether it's night. The iPhone is told that the touchpad can vibrate, and its commands for that go to the car.

**The car's position** goes to the iPhone, and **the song, artist and album** go to the car, as by wire. Both are messages of the accessory protocol, which go on byte for byte: the car's wish to hear about calls and the song, and its position, one way, and what the iPhone has to say to that the other. Each end only hears of those that the other one lists. The car says what it wants once, usually before an iPhone is there, so its wishes are kept for each one that comes. An album's cover doesn't go on, since the display behind the wheel shows none by wire either.

**The car's limits** for while it drives go to the iPhone too, unless the owner has switched on full access on the settings page. Then the iPhone is told that the car limits nothing, and the car's word that it does from now on ends here. Either way the iPhone never hears the car's speed and gear: they could only come in lines beside its position, and of those it hears of the position's alone, so it never asks for the others.

## The settings page

It's on the car's screen, inside CarPlay, and nowhere else. Our icon, named Dongle, is where the iPhone shows the car's own, and a press on it opens the page. A car without the Lexus's touchpad keeps its own icon, since nothing else moves the page yet.

- **For the iPhone** the car takes the screen, as it would for its own menu, and gives it back at the end. **For the car** our page is the iPhone's picture, and it never hears of the change. The page goes on in the same stream, with the same settings as the iPhone's pictures. With a stream of its own it came 0.36 seconds after the press, and in between the Lexus showed its own menu for a moment (measured in the car). When an iPhone has other settings, there's a new stream after all.
- **The iPhone can still have the screen** while the page is open. When it only borrows it, as for Siri, the page comes back after that. When it keeps it, as for a call, the page is gone.
- **What it can do:** show the car's own menu, since our icon has that one's place, forget the iPhone, tell the iPhone that the car limits nothing, switch updates off and on, forget the home Wi-Fi, and restart the dongle. It shows which version runs, whether that's the newest one the dongle has seen, when it looked last, and how long the start took. A home Wi-Fi can't be typed in there. That goes over the PC.
- **Off for a new owner** are full access, and updates for as long as there's no home Wi-Fi.
- **Pictures** go to the car only when something on the page changes. They're H.264 in the form that an iPhone's settings ask for, but without most of its packing: a block of 16 by 16 pixels stays as it was, repeats the edge of the one beside it or above it, which both take a few bits, or is stored as it is. The first picture has nothing but the page's background, and a page comes in parts of 115 KB at most, about as much as the largest that an iPhone sent in four hours. It takes no library for packing video. The loop that also carries the sound does it, one step in each turn: drawing the page is one, and each part of it another. It begins as soon as our icon is pressed, while the iPhone still gives up its screen. A whole page is ready 0.10 s after that, and what a finger or a press changes after 0.04 (measured on the dongle).
- **Letters and symbols** are drawn ahead on the PC by `page/`, each as how much it covers of every pixel. So the dongle needs no font, and the page picks the colors. A name keeps the letters of Western and Central Europe, and any other letter is left out.

**Its look** was picked from mockups on 2026-12-24: at a glance the iPhone, the dongle and the car, with how each one is, and below them one row of round buttons. The sizes, the round corners and the colors are measured from an iPhone's own CarPlay on a screen of this size, which stayed as dark when the car said that it's day. So the page is always dark. All of them are in `page/look.rs`. The letters are Inter's, since Apple's own may not be passed on. Nothing slides or blurs, as each picture in between would change most of the page.

## Until the iPhone is there

Nothing of ours shows. The car's own menu, radio and maps stay until the iPhone's picture arrives.

- **Pairing is open** when no iPhone is paired, and once the paired one says that it doesn't know the dongle anymore, as after "Forget This Device". The dongle keeps the old pairing until another one takes its place, so a start in which nobody pairs begins with a call to the old iPhone again. It never opens because the paired iPhone is away. The settings page can have the dongle forget its iPhone, and so can the PC over USB recovery (`tools/recovery/forget.py`). Then the next one may pair.
- **Only the paired iPhone is called.** Ottocast's software calls whatever connected last, and once that was a laptop.
- **Other devices may join the hotspot,** as one did in each start in the car. The iPhone is the one that has the keys from pairing.

## When something goes wrong

| What | Then |
| :- | :- |
| The iPhone ends Bluetooth during CarPlay | CarPlay goes on. The accessory messages move into the Wi-Fi session, so the car's position still reaches the iPhone |
| Our program crashes | `init` starts it again. It first goes back to being an iPhone on a cable, then calls the iPhone |
| Our program or Linux hangs | The watchdog restarts the dongle |
| The car hangs up, goes away, or never comes back after the swap | The dongle goes back to being an iPhone on a cable, so the car can start over |
| The driver ends CarPlay | The same, and the iPhone isn't called until the car asks to swap (`0x51`) |
| The car has been gone for 5 minutes and the power is still on | The radio goes off until a car asks, or for an update on. Not built yet |
| The iPhone leaves the hotspot, as when its Wi-Fi goes off | CarPlay ends a second later (chosen), and the iPhone is called over Bluetooth. One that only joins anew is back after 0.02 s (measured), and CarPlay goes on |
| The iPhone falls silent, as when it's out of reach | CarPlay ends after 10 s (chosen), and the iPhone is called over Bluetooth |
| The iPhone isn't there, refuses the call, or is locked and doesn't hear it | Call again half a second after the last call is reported over. An iPhone in use hears every call in about a second. One that nobody touches hears them at some times and not at others, and a locked one may hear none for 12 minutes (measured at the desk), so a longer rest only loses time |
| The iPhone was told where our CarPlay is, and it hasn't signed in there within 10 s (chosen) | Hang up, and call it again after half a second |
| The storage takes no more | CarPlay goes on with the new value until the power goes, and the log says so |
| The storage has lost what the dongle makes itself, or the pairing | The dongle makes it again, and the iPhone has to pair again |
| The storage has lost the country | `carplay` ends at every start, since the radio may not send without one, and the dongle ends up in USB recovery. There the PC can write it again |

The light is on while lines of the log still have to be saved, and off once they are. So while CarPlay runs it comes on for 5 seconds when something is said.

Every wait for the car, the iPhone, a driver or a program has a limit, but for a few. A car that's there and never asks for CarPlay may be asking its driver first. An iPhone that has signed in, over Bluetooth or to our CarPlay, gets as long as it likes to ask for the next thing, and to say who has the screen. And `hostapd` and `wpa_supplicant` get as long as they take to end, with only the watchdog behind that. The limits are all in one list at the top of the file they belong to, each with where its number comes from.

## An update

The dongle looks for one after a minute in which no car has asked for CarPlay (chosen), once after each start and after each car, if it knows the home Wi-Fi and updates aren't switched off. Otherwise it never does, and the hotspot stays open. Which moments those are in real life gets settled once the car has shown how long its port stays powered.

1. `carplay` closes the hotspot and joins the home Wi-Fi. That takes half a minute at most (chosen), or the hotspot comes back.
2. It reads the first 4,096 bytes of the newest version. Only one goes on that's signed with the publisher's key, for this model, and above both copies' versions and the highest one ever tried. None goes on while the spare copy is the only one that CarPlay ran on.
3. A record marks the spare copy as empty, before anything in it changes. An empty copy has a size of 0 for the loader, so one that was cut never starts, whichever part was missing.
4. Block by block, what the spare copy has is compared with the hash of what it should have. Only a block that differs is fetched, checked, written and read back. So a cut update carries on where it was, with nothing kept about how far it got, and a version with the same Linux doesn't fetch that again.
5. The last record marks the copy as whole, and the dongle restarts into it. That's no failed start.

At the desk, a version that differed in all of its 5.8 MB took 41 seconds from the first look to the last record, 6 of them to join the Wi-Fi and read what it is. One that differed in two blocks took 10.

When a car asks, the update ends where it is and the hotspot comes back. One that was just done then starts with the next start. An iPhone nearby changes nothing.

**The file** is `update.bin`, which `tools/update.py` makes. In front it has the model, the version, Linux's size and checksum, how many blocks the files take, the SHA-256 of each block of 64 KB, and an Ed25519 signature of all that. Then come the blocks.

**The publisher** is two lines in the file `carplay/publisher`: the address of the newest version, and the key that it's signed with. Someone who builds their own software puts in their own.

**The signature alone decides what goes in.** The connection is encrypted, but whose certificate the server shows isn't checked, on purpose: that would need the right time and a list of certificate makers, and the dongle has neither. Someone in between can hold an update back or send junk, which is refused.

## What the PC can ask

- **At the install,** over USB recovery, the setup tool writes the country into the storage, and another one when the first was wrong. `tools/recovery/home.py` tells it the home Wi-Fi, or has it forget that one, and nothing is fetched from then on. What the dongle keeps of the password is the Wi-Fi's own key, made from it on the PC.
- **While the dongle is a USB device,** it can ask for USB recovery (`tools/recovery/ask.py`), which no car asks for and an iPhone refuses.

## The flash

16 MB, erased in blocks of 64 KB. Sizes in KB.

| From | Size | What |
| -: | -: | :- |
| 0 | 384 | Ottocast's startup stages. Never written |
| 384 | 256 | Ottocast's start settings. Never written |
| 640 | 64 | The small loader. Written once |
| 704 | 2,432 | Linux, copy A |
| 3,136 | 2,432 | Linux, copy B |
| 5,568 | 4,096 | Drivers, firmware and programs, copy A |
| 9,664 | 4,096 | Drivers, firmware and programs, copy B |
| 13,760 | 128 | Which copy goes first |
| 13,888 | 832 | Spare |
| 14,720 | 64 | Ottocast's `private`. Never written |
| 14,784 | 1,472 | The log of starts |
| 16,256 | 128 | The settings and the pairing |

**Which copy goes first** is a list of 64-byte records in two blocks. `loader/main.rs` says what the loader reads from them. The eight numbers it leaves to us hold, for each copy, its version, how often it was started in a row without reaching CarPlay, and whether CarPlay ever ran on it, and for the dongle the highest version it has tried.

`init` writes a new record as its first act, with one more failed start for its own copy, and one more for the other copy when START says that one never got this far. A copy's count goes back to 0 when CarPlay runs, which also proves the copy, or when a proven copy is ready and no iPhone or no car has come within a minute (chosen). A start that the PC ends with its request for USB recovery stays counted as failed, which at most changes whose turn it is.

The next start goes to the newer copy that's under its limit: 5 failed starts, or 3 for a proven one. With both at their limit, the proven one gets it, and its count starts over. If both or neither are proven, both counts start over, and the newer one gets it. An update only goes over a proven copy when the running one is proven too.

A new version that gets five starts without a car goes behind the old one, and only the version after it is fetched. That stays, since to our software a broken USB port looks the same as no car.

**The storage** holds the settings, the pairing, the hotspot's name and key, and the home Wi-Fi's. It has no file system. Everything in it is a record like the loader's: a name, a rising number, a size, the data and a checksum, one behind the other. The newest good one with a name counts, and one without any data says that its name is forgotten. A cut while writing leaves a bad record at the end, and the one before still counts. Two blocks take turns: when one is full, the other is erased and gets all that counts, and the first stays whole until then. What's forgotten can still be read in the flash until its block is erased, so before a dongle changes hands, `tools/recovery/home.py` and `forget.py` write both blocks anew. What only has to be random, such as the hotspot's key, `carplay` makes itself at its first start, so none of it goes through the PC. A version that needs a setting in a new form saves it under a new name and leaves the old one alone, so going back works.

**The install** writes all of it over USB recovery (`tools/recovery/install.py`). First Ottocast's U-Boot starts the loader 20 times from memory, with a copy that lies where only Ottocast's update mode looks. Then the loader goes in, then everything else, and the record last. At the first install, a loss of power before the loader leaves Ottocast's software, and one after it leads back to USB recovery. On a dongle that has our software already, both lead there. Only the half second while the loader is written has nothing to fall back on, and the one in which going back to Ottocast's software writes the start of that.

**The log of starts** has 23 blocks, written one behind the other in a ring, and the oldest is erased for the next one. That holds up all other reading from the flash, so it's done ahead of time, once the dongle is ready. Only a start that fills all of that block too does it once more, in the middle of CarPlay, as one with more than about an hour of that can. Each begins with its number, its first start, and a checksum of both.

## The log of starts

The last starts: at least 890 without a car, or 43 with half an hour of CarPlay in which a lot goes on (counted from 1.5 KB for one and 8 for the other, both measured, and 46 KB more an hour for what comes once a minute, slow moments and two steps a minute on the touchpad, counted from the lines' length). It's what our programs print anyway, and Linux's own errors, so one line in the code serves the tests and the car. Nothing in it says who was called, what was played or where the car was.

- A line is `<start> <milliseconds since Linux started> <what> <more>`, such as `212 1685 hotspot open`.
- The first line of a start has our version and which copy that is, how many starts in a row failed before it, how far the chip's clock was when the loader began, and how the last start ended: the power went, a crash, or a planned restart. After a crash, the end of Linux's kept log follows.
- Then comes a line when each step in "The order of a start" is reached, and one with why each session ended. What the car or the iPhone says and nobody here knows is there by its number and size, never with what was in it.
- The iPhone tells its time when it connects. The log has that each time, in seconds since 1970 and how many its clock is ahead there, so that a drive can be found by its day and hour.
- When the dongle is ready, when CarPlay runs, once a minute behind the next line, and when CarPlay ends, `init` adds how busy the processor was until then, what memory is left, and how hot the processor is, in 0.001 °C.
- While a car or an iPhone is there, a line a minute has how long things took, in milliseconds. After each name comes how often it came up, then its middle, what 99 of a hundred stayed within, and the longest:

  | Name | From when to when |
  | :- | :- |
  | `Wi-Fi` | One question about the iPhone's clock, there and back |
  | `car answers`, `car closes`, `car opens screen`, `car opens sound` | A request to the car, until its answer |
  | `iPhone answers` | What the car says, from when it goes on to the iPhone until the iPhone's answer |
  | `KB left for car` | No time but kilobytes: how much of the earlier pictures the car hasn't confirmed when the next one goes out |
  | `music late`, `speech late` | How far a packet is behind the even pace of the earliest ones. From about a second on it counts as a pause, and one shorter than that can stay in all that follows |
  | `pass` | One pass of the main loop, for which everything else has to wait |
  | `picture late` | How far a picture is behind the time that the iPhone gave it, when it goes on to the car. Below zero it's ahead |
  | `picture over Wi-Fi` | From a picture's first byte to its last |
  | `press` | A press while the screen stands still, until the next picture goes out, unless that takes more than 2 seconds |
  | `sound to car late` | How far a packet of sound goes out behind the earliest that it could. The car waits 73 ms for each |
  | `swipe` | A step of the finger on the touchpad, until the next picture goes out behind the vibration that answers it, unless that takes more than 2 seconds. Only one with a vibration counts, since the others lead nowhere, and only while the screen stands still at that vibration |
  | `vibration` | The newest step until the next vibration, unless that takes more than 2 seconds, also while the screen moves |

- What can be felt and took 100 ms or more, so all of these but `KB left for car`, `music late`, `pass`, `sound to car late` and `speech late`, gets a line of its own at once, such as `slow: swipe 212`, unless one since the last timings was as slow. So the lines around it show what held it up.
- Behind the timings is how well the iPhone is heard, and how fast packets go each way.
- A pass of more than 30 ms gets a line of its own, unless one since the last timings was longer. So does each step or press on the touchpad, each vibration, each button for songs, an answer to one of these that comes more than 2 seconds later, such as `late or something else: swipe 2310`, each time that a sound begins, ends right after a press, goes on after a button, or runs dry, as speech does at its end too, and each time that the car misses some of it.
- `init` takes out every hardware address.
- Lines are written while CarPlay comes up, the last one with the first picture. While it runs, the car may take the power without a session's end, so a line waits in memory for 5 seconds at most, and no more than the newest 16 KB of them do (both chosen).
- The PC prints it over USB recovery (`tools/recovery/log.py`).

## Limits

The tests fail when Linux, or the one file with everything else, doesn't fit its place in the flash. A limit is a ceiling with room above what was measured, and it only moves with a reason written here.

### Flash, one copy

| What | KB at most | Now |
| :- | -: | :- |
| Linux with `init`, on its own 2,432 | 2,432 | 2,109, measured. Its place was 2,176, so an update could have added 77 at most, and it got 256 from the rest, which has more to spare. Packed so that it unpacks 0.4 s sooner, it would take 3,000 |
| Drivers, firmware, country rules, `hostapd` | 1,600 | 1,444, measured, packed |
| `wpa_supplicant` | 500 | 452, measured, packed |
| `carplay` | 1,600 | 1,436, measured, packed as the flash has it. The secure download takes more than was estimated, so 200 of the limit are from the drivers, which don't need them |
| Letters and pictures of the settings page | 200 | 72, measured, packed |
| **All but Linux, on 4,096** | **3,900** | 3,396, measured, packed into one file |

### Memory

| What | KB at most | Now |
| :- | -: | :- |
| Drivers, `hostapd`, `init` | 10,000 | 7,600, measured with the hotspot open, the drivers inside Linux and all files in memory |
| `carplay`: pictures on their way | 8,000 | counted, three of the largest ones that are taken, with 2,048 each, and Linux's own room for connections |
| `carplay`: everything else | 8,000 | estimated. Music takes 500, measured in the emulator |
| `wpa_supplicant`, in place of `hostapd` | 4,000 | estimated |
| **All, on 58,032** | **30,000** | |

At least 20,000 stay free while CarPlay runs (chosen), since Linux keeps the files it reads there.

### Processor

With music and a moving map at 10 Mbit/s (chosen). A call takes the music's place.

| What | % at most | Now |
| :- | -: | :- |
| Wi-Fi | 30 | 26, counted from 61 to 67 at 25 Mbit/s |
| USB to the car | 10 | 8, counted from 14 to 16 at 10 Mbit/s both ways |
| Encryption, opened once and closed once | 10 | 9, measured: 3.6 for the iPhone's and 5.6 for the car's |
| A call, packed and unpacked | 10 | 6, measured at 24 kHz, which is the Lexus's best: 3.1 and 2.9 |
| Music, unpacked | 5 | 3, measured |
| Everything else in `carplay` | 10 | estimated |
| **All, with a call** | **70** | |

What Wi-Fi, USB, encryption and sound really take together has to stay under half, and the chip under 80 °C over ten minutes at the desk. Added up, the first four rows are 49, and ten minutes with the processor full ended at 64 °C.

All of it together took 52 and 61 in two runs of eleven minutes at the desk, with a real iPhone's song and pictures at 3.7 and 4.5 Mbit/s (`tests/carplay/iphone_picture.py`). A call takes 3 more than a song. A film of 9 Mbit/s would go over the 70, but no iPhone has sent that much for this long. If one does, the first thing to save is in the main loop: it asks each of its files by itself whether something came, which is up to a third of the time that it spends in Linux.

### Time

| What | At most | Now |
| :- | -: | :- |
| From Linux's start to the open hotspot, the middle one of ten starts | 2.0 s | 1.72 s, measured in ten starts from the flash, which were all within 0.02 of each other. A hundred took 1.71 to 1.87 |
| The same, against the last version | 0.1 s slower | the least that ten starts can show |
| The log's share of a start | 0.1 s | not measured |
| The settings page's share | 0.1 s | not measured |
| One step of the settings page, in which the loop does nothing else | 73 ms, the sound that the car has ahead | 33 ms, measured |
| The updater's share | 0.1 s | none, since it only begins a minute later. Five starts with a saved home Wi-Fi took 1.72 to 1.74 |
| A picture, from its last byte in to its last byte out | 17 ms | one picture at 60 a second |
| Any picture late, or Wi-Fi silent | 0.5 s | 0.36 s of silence at most in an hour at 25 Mbit/s, measured |
| A pause or a skip on the iPhone, until it's heard | 0.58 s (chosen, since music has to wait for 0.45) | 0.14 and 0.48, counted |
| A button in the car that ends a song, until that's silent | 0.23 s (chosen) | 0.13 with a made-up iPhone and 0.15 with a real one, measured |
| From a crash of `carplay` back to a picture | 10 s (chosen) | 0.8 to 1.0 until the dongle is ready again, measured. The rest isn't. The car's half alone took Ottocast's 4.7 |

Each share is the upper end of the measured difference's 90% range, over ten starts with the feature and ten without.
