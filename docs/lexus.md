# What the Lexus does

How a 2019 Lexus ES with the 12.3-inch screen behaves when an iPhone, or a dongle that acts as one, is plugged in. The pretend Lexus for the tests gets built from this page.

**Where it comes from.** Three starts in the car on 2026-12-22, each logged by the dongle's original software. `2:1119` is line 1119 of the second start's log. `/info` is the car's own description of itself, which each start's log file carries whole. The logs aren't published, since they hold IDs. Times are seconds on the dongle's clock, in the order start 1 / 2 / 3.

**What it can't show.** The logs hold the phone's side as the original software played it, so what the car does is certain and what an iPhone would have done isn't. Bytes are given only where a log prints them. What isn't in the logs at all is listed at the end, with where it will come from.

## 1. USB: the iPhone's turn as a device

| What the car does | Start 1 | Start 2 | Start 3 |
| :- | :- | :- | :- |
| Finds the device | 5.580 (`1:140`) | 5.581 (`2:127`) | 5.579 (`3:147`) |
| Picks **configuration 2** | 5.697 (`1:156`) | 5.693 (`2:143`) | 5.693 (`3:163`) |
| Asks `C0 53`, 4 bytes, three times | 5.812, 6.040, 7.073 (`1:176`, `1:178`, `1:188`) | 5.809, 5.987, 6.807 (`2:163`, `2:165`, `2:175`) | 5.800, 6.069, 7.301 (`3:183`, `3:185`, `3:195`) |
| Sends `40 51`, value 1, no data: **swap roles** | 7.073 (`1:191`) | 6.809 (`2:178`) | 7.302 (`3:198`) |

- Before it picks, it reads the device's description, all four configurations, and the names 0 to 3 (`3:148` to `3:160`). It picks before it reads the names 5 and 6 (`3:161`, `3:176` to `3:180`).
- It also asks for a name 0xEE, 1,024 bytes long. A refusal doesn't bother it (`3:181`, `3:182`).
- Right before the last `C0 53` and before the swap it asks which configuration is active, and reads the names 1 to 3 again (`3:187` to `3:197`).
- The logs show its question `C0 53`, and not what it was told. The public projects answer `01 00 00 00`, and the car swapped after it had its answer three times.
- It never asks for the description of the iAP2 interface's reports. No such question is in any log.
- 3.8 ms after the swap request the bus goes quiet (`3:199`, `3:204`).

## 2. USB: the car's turn as a device

| What appears | Start 1 | Start 2 | Start 3 |
| :- | :- | :- | :- |
| A hub, `0424:4504`, one port, no names | 7.481 (`1:254`) | 7.211 (`2:240`) | 7.701 (`3:260`) |
| Behind it the car, `04DA:3210`, "Lexus Multimedia", "LEXUS ES", with a serial number | 7.802 (`1:261`) | 7.532 (`2:247`) | 8.023 (`3:267`) |
| The network link says "connected" | 8.058 (`1:293`) | 7.786 (`2:279`) | 8.274 (`3:299`) |

So the car itself is there 0.72 to 0.73 s after its swap request, and its network link 0.97 to 0.99 s after it.

- **Interface 0** carries iAP2 (`3:273`).
- **Interface 1** is a network link by USB's NCM standard. Its limits: 65,536 bytes each way, parts at multiples of 4, no limit on packets in one transfer (`3:279`). It answers the standard's questions 0x80, 0x8A, 0x84, 0x86 and 0x43 (`3:274` to `3:285`, `3:303`), so it takes a checksum setting, the 16-bit form, and a limit of 12,288 bytes for what it sends.
- Its status endpoint is number 6, takes up to 16 bytes, and is asked every 32 ms (`3:286`). It tells, one after another: its speed of 425 Mbit/s, "disconnected", its speed again, "connected" (`3:294` to `3:299`).

## 3. iAP2: greeting

- The car sends the 6-byte greeting (`1:537`, `2:536`, `3:539`), 0.77 to 0.78 s after its swap request. In all three logs it's there before the answer goes out (`3:540`).
- Its start packet is 26 bytes long (`3:541`) and offers (`3:547` to `3:558`, the second number of each pair):

| Setting | The car's |
| :- | :- |
| Version | 1 |
| Packets on the way at once | 5 |
| Longest packet | 65,535 bytes |
| Sends again after | 2,000 ms, twice at most |
| Acknowledges after | 22 ms or 3 packets |
| Session 1 | control, version 2 |
| Session 2 | files, version 2 |

- The packet numbers start anywhere: 227, 34 and 115 (`1:539`, `2:538`, `3:541`).

## 4. iAP2: who it is, and the sign-in

The phone's side asks, the car answers. The same messages in the same order in all three logs.

| Message | From | Length | Start 3 | What it is |
| :- | :- | :- | :- | :- |
| `1D00` | phone | 6 | `3:573` | Who are you? |
| `1D01` | car | 336 | `3:574` | What it can do, below |
| `1D02` | phone | 6 | `3:611` | Accepted |
| `AA00` | phone | 6 | `3:612` | Your certificate? |
| `AA01` | car | 918 | `3:613`, `3:619` | The certificate, 908 bytes behind its part's 4 |
| `AA02` | phone | 30 | `3:620` | Sign this: 20 bytes, by its length |
| `AA03` | car | 138 | `3:633` | The signature: 128 bytes, by its length. It takes 0.26 s |
| `AA05` | phone | 6 | `3:646` | Signed in |
| `4E0C` | phone | 47 | `3:647` | The phone's ID. Sent since the car lists it |

- The lengths are those of the messages. A packet adds 10 bytes to each.
- 20 bytes to sign and a signature of 128 fit the older kind of Apple chip, an RSA key of 1,024 bits.
- **The car asks for** (`3:589` to `3:595`): `4155` call state, `4E0C` the phone's ID, `5001` now playing, `6801` reports for its controls, `AE01` power, `FFFA` and `FFFC` start and stop location.
- **The car may send** (`3:578` to `3:588`): `4154` and `4156` start and stop call state, `5000` and `5002` start and stop now playing, `6800`, `6802` and `6803` start, report and stop a control, `AE00`, `AE02` and `AE03` start, stop and tell about power, `FFFB` location.
- **Route guidance isn't in either list.** So it never asks a phone for directions.
- Its language is `en` (`3:596`).

## 5. iAP2: what the car sends by itself

| Message | Length | When | Lines |
| :- | :- | :- | :- |
| `AE03`, its power for the phone | 17 | Right after `AA05`, without waiting for `4E0C` | `1:646`, `2:645`, `3:648` |
| `6800`, a control starts | 75 | After `4E0C`, up to 20 ms behind `AE03` | `1:655`, `2:653`, `3:654` |
| `AE00`, tell me about your power | 26 | Right behind it | `1:657`, `2:662`, `3:655` |
| `5000`, tell me what's playing | 186 | 0.02 to 0.04 s after its CarPlay request (section 6) | `1:751`, `2:751`, `3:752` |
| `4154`, tell me about calls | 42 | Up to 20 ms before the answer to `RECORD` (section 7) is logged | `1:1076`, `2:1076`, `3:1077` |

- `4154` asks for the values 0 to 4 and 7 to 10 (`3:1081` to `3:1089`). Its length is just right for those nine as empty parts, and `AE00`'s for five.
- `5000` asks for 17 values about the song and the player (`3:759`, a number with one bit for each, in the original software's own count).
- The control that `6800` starts has the ID 1 (`3:664`) and the parts 0, 1, 2 and 4 (`3:659` to `3:662`). Part 4 describes its report (`3:665` to `3:667`):

  ```
  05 0c 09 01 a1 01 15 00 25 01 75 01 95 04 09 b0 09 b1 09 b5 09 b6 81 02 75 01 95 04 81 03
  75 01 95 02 09 b9 09 bc 81 02 75 01 95 06 81 03 c0
  ```

  So a report has 2 bytes. In the first, bit 0 is play, 1 pause, 2 next, 3 previous. In the second, bit 0 is shuffle, 1 repeat. That's another order than `MediaButtons` has in CarPlay (section 8).
- What the phone's side answers: `AE01` with 11 bytes (`3:701`), `5001` with 218 and 33 (`3:761`, `3:762`), `4155` with 11 (`3:1091`). Later, with the iPhone there, `5001` has 214, 105 and 15 (`2:2359` to `2:2375`).
- It acknowledges what it's sent within about 10 ms, whether or not it has something to say (`3:570`, `3:622`, `3:705`, `3:766`).

## 6. Network

- **It offers itself** as `_airplay._tcp` on port 7000, 0.30 to 0.32 s after the sign-in: 8.46 / 8.18 / 8.68 (`1:731`, `2:729`, `3:730`). The addresses on the link are IPv6 link-local ones (`3:770`).
- The text with it is 152 bytes long (`3:710`): `deviceid`, `features=0x44540380,0x61`, `fv=21.03.02`, `flags=0x4`, `model`, `pi`, `srcvers=280.33.12.1` (`3:710` to `3:720`).
- **It asks for CarPlay by itself,** 1.11 to 1.12 s after that: 9.57 / 9.30 / 9.78 (`1:741`, `2:739`, `3:742`). It finds the phone's `_carplay-ctrl._tcp` service and sends this to it (`3:743` to `3:746`):

  ```
  GET /ctrl-int/1/connect HTTP/1.1
  Host: None.local.
  User-Agent: AirPlay/280.33.12.1
  AirPlay-Receiver-Device-ID: <deviceid as a decimal number>
  ```

  After a `200` (`3:749`) the phone's side opens the connection to port 7000 (`3:770`, `3:771`).

## 7. CarPlay: the start

The phone's side asks on its connection to port 7000. Every answer is `200`.

| Request | Answered at | Lines |
| :- | :- | :- |
| `/auth-setup` | 10.31 / 9.94 / 10.43, 0.5 to 0.6 s after the connection opened | `1:775`, `2:775`, `3:776` |
| `SETUP`, no streams | 10.32 / 9.95 / 10.44 | `1:799`, `2:799`, `3:800` |
| `/info` | 10.34 / 9.97 / 10.46 | `1:809`, `2:809`, `3:810` |
| `RECORD` | 10.42 / 10.07 / 10.55 | `1:1095`, `2:1098`, `3:1096` |
| `modesChanged` | 0.11 s after `RECORD` | `1:1102`, `2:1103`, `3:1104` |
| `disableBluetooth` | 10.53 / 10.18 / 10.66 | `1:1103`, `2:1104`, `3:1105` |

- **There's no pairing:** no `/pair-setup` or `/pair-verify` is in any log.
- That `SETUP` holds `deviceID`, `eiv`, `ekey`, `et` 16, `features`, `macAddress`, `model`, `name`, `osBuildVersion`, `sessionUUID`, `sourceVersion` and `timingPort` (`3:777` to `3:797`). `features` offers `uiContext`, `viewAreas`, `cornerMasks` and `focusTransfer`.
- The car's answer has `eventPort` and `timingPort` only (`3:801` to `3:804`). It agrees to none of the four, and names none of its own.
- The phone's side opens a second connection right away, to the car's `eventPort` (`1:806`, `2:806`, `3:807`).

## 8. CarPlay: what the car says about itself

All from `/info`, 23,250 bytes as a binary property list (`3:811`).

- **Screen:** one, 1280 x 480 pixels, 292 x 110 mm, up to 60 pictures a second, `features` 16, `primaryInputDevice` 2, an empty `edid`.
- **Version:** `sourceVersion` 280.33.12.1, `features` 0x6144540380, `statusFlags` 4, `extendedFeatures` `enhancedRequestCarUI` and `vocoderInfo`.
- **Its icon:** `oemIcon`, three `oemIcons` of 120, 180 and 256 pixels, the label `LEXUS`, `oemIconVisible` 1.
- **Its limits while driving:** `limitedUI` is off. `limitedUIElements` lists `softKeyboard`, `nonMusicLists`, `musicLists` and `softPhoneKeypad`.
- **Others:** `firmwareRevision` 21.03.02, `hardwareRevision` 1.0.0, `hidLanguages` en, de and fr, `keepAliveLowPower` and `keepAliveSendStatsAsBody` on, `manufacturer` `Lexus Multimedia`, `name` `CarPlay`, `rightHandDrive` 0 as text, and `model` and one entry in `bluetoothIDs`, which are left out here.
- **What changes from start to start:** `macAddress`, `nightMode` (off, off, on), `pi`, and the `uuid` of the screen and of each control. `deviceID` stays.

**Sound.** All of it uncompressed, 16 bits a sample.

| `type` | `audioType` | To the car | From its microphone |
| :- | :- | :- | :- |
| 100 | `alert` | 44.1 and 48 kHz stereo | |
| 100 | `compatibility` | 8, 16 and 24 kHz mono, 44.1 and 48 kHz stereo | 8, 16 and 24 kHz mono |
| 100 | `default` | 16 and 24 kHz mono | 16 and 24 kHz mono |
| 100 | `media` | 44.1 and 48 kHz stereo | |
| 100 | `speechRecognition` | 24 kHz mono | 24 kHz mono |
| 100 | `telephony` | 8, 16 and 24 kHz mono | 8, 16 and 24 kHz mono |
| 101 | `compatibility`, `default` | 44.1 and 48 kHz mono | |

By `audioLatencies`, sound takes 35 ms until it's heard, 80 ms for `telephony`, and 35 ms from the microphone.

**Controls.** Four, all belonging to the one screen (`displayUUID`), all with `hidCountryCode` 0, `hidProductID` 12816 and `hidVendorID` 1242:

| `name` | Its report |
| :- | :- |
| `SingleTouch Touchpad` | 5 bytes: bit 0 is touched, then across and down, each 0 to 255 in 16 bits, the low byte first |
| `Touchpad Button` | 1 byte: bit 0 pressed, bit 1 back |
| `MediaButtons` | 1 byte: bit 0 next, 1 previous, 2 play, 3 pause |
| `PhoneDescriptor` | 1 byte: bit 0, USB's "flash" key for telephones |

Their `hidDescriptor`s, in the same order. The touchpad says that it's 55 mm across and 52 down:

```
05 0d 09 05 a1 01 05 0d 09 22 a1 02 05 0d 09 33 15 00 25 01 75 01 95 01 81 02 75 07 95 01 81 01
05 01 09 30 15 00 26 ff 00 35 00 46 37 00 55 0f 65 11 75 10 95 01 81 02 09 31 15 00 26 ff 00 35
00 46 34 00 55 0f 65 11 75 10 95 01 81 02 c0 c0

05 0c 09 01 a1 01 05 09 09 01 15 00 25 01 75 01 95 01 81 02 05 0c 0a 24 02 75 01 95 01 81 02 75
01 95 06 81 01 c0

05 0c 09 01 a1 01 05 0c 09 b5 09 b6 09 b0 09 b1 15 00 25 01 75 01 95 04 81 02 75 04 95 01 81 01
c0

05 0b 09 01 a1 01 05 0b 09 21 15 00 25 01 75 01 95 01 81 02 75 07 95 01 81 01 c0
```

The touchpad can vibrate: under `vehicleInformation`, `userPreferences`, `touchpadSettings`, by the touchpad's `uuid`, stand `supportedHapticFeedbackTypes` 1 and `touchpadSensitivity` 0.3.

## 9. CarPlay: who has the screen and the speakers

What the numbers mean comes from public projects, not from the logs, and so does reading the two numbers that the log gives for the car's message as `transferType`: 1 takes, 2 gives back what was taken, 3 borrows, 4 gives back what was borrowed.

- **At the start the car has both.** `/info` says it borrows the screen (`transferType` 3, `transferPriority` 500, `unborrowConstraint` 1000) and takes the main sound (`transferType` 1, `transferPriority`, `borrowConstraint` and `takeConstraint` 100). No speech, no call, no directions (`3:981` to `3:1009`).
- **Then it says once what it wants,** 0.24 to 1.27 s after `RECORD`. The log calls the message "HUChangeMode", which public projects know as `changeModes`. It gives no reason, says nothing about speech, a call or directions, and gets back who has what from then on (`3:1120` to `3:1130`). It comes in one of two ways:
  - Starts 1 and 3: it takes the screen (`transferType` 1) and leaves the sound as it is, at 11.57 and 11.82 (`1:1121`, `3:1122`). CarPlay's picture has to wait for `requestUI`.
  - Start 2: it gives the screen back (`transferType` 4) and borrows the main sound (`transferType` 3), at 10.31 (`2:1120`). `requestUI` comes at once.
- **`requestUI`, without an address, asks for CarPlay's picture:** at 26.06 / 10.32 / 20.78 (`1:1246`, `2:1135`, `3:1431`).
- **The phone's side says who has what before it opens anything.** A `modesChanged` goes out first: with the screen on the phone before each of the 5 pictures (`1:1258`, `2:1147`, `2:2270`, `3:1443`, `3:1984`), and with the main sound on the phone before each of the 15 sounds, for Siri with speech on too (`2:2430`, `2:2579`). Four of the sounds follow the last one's `TEARDOWN` without a new message, since the sound is still the phone's (`2:2719`, `2:3030`, `2:3325`, `2:3633`). In the log's numbers, 1 is the phone and 2 the car.
- When a picture ends, `TEARDOWN` goes first and the `modesChanged` that gives the screen to the car right behind it (`2:2159`, `2:2170`).
- The car answers each `modesChanged` with `200`, 89 of them in start 2.
- That `changeModes` and `requestUI` come over the connection to `eventPort` is from public projects too. The logs don't say.

## 10. CarPlay: picture

- The phone's side opens it right after `requestUI` and the `modesChanged` for the screen, with a `SETUP` for a stream of `type` 110 with `latencyMs` 25, the screen's `uuid` and a `streamConnectionID` (`3:1446` to `3:1457`).
- The car answers with a `dataPort` within 20 ms (`1:1277`, `2:1165`, `3:1462`) and takes a TCP connection there (`3:1465`, `3:1467`).
- It plays H.264, High profile. The original software's own waiting picture was level 3.1 (`3:1472`), the iPhone's level 3.2 (`2:2335`).
- `TEARDOWN` with that stream's `uuid` and `type` ends it, and the session goes on (`2:2159` to `2:2168`, `3:1834` to `3:1843`). A new `SETUP` 0.4 to 1.3 s later gets a new `dataPort`, and the car takes the new picture with its new settings (`2:2307` to `2:2335`, `3:2029`).

## 11. CarPlay: sound

All from start 2.

- **Music:** `SETUP` with `type` 100, `audioType` `media`, `audioFormat` 32768 (48 kHz stereo) and `audioLatencyMs` 32 (`2:2446` to `2:2456`). The car answers after **0.49 s** with `dataPort` and `streamConnectionID` (`2:2477` to `2:2489`).
- **Siri:** the same with `speechRecognition`, `audioFormat` 64 (24 kHz mono), `input` on and the phone's own `dataPort` for the microphone (`2:2595` to `2:2608`). 14 times, answered after 0.12 to 0.28 s.
- **Microphone:** mostly 384 bytes at a time, so 8 ms (`2:2648`), and three times 768 (`2:3859`, `2:4480`, `2:4602`). The log prints only one about every second, so when the first one comes isn't known. Each sample has its high byte first: the original software turns them around before it prints them, as its program shows.
- **The speed it plays at:** every 2 s while a sound plays, the phone's side hears it from the car. 48,000 for music (`2:2500` to `2:2507`), 24,000 for Siri, once 24,000.0098 (`2:2650`, `2:3394`). The 2 s run on through the whole session and don't start again with each sound. Twice it came late, right behind the answer to a `SETUP` that took long (`2:4131` and `2:4150`, `2:4457` and `2:4476`). So it's most likely the car's answer to a question that the phone's side asks every 2 s (a guess, the log doesn't name one).
- **End:** `TEARDOWN` with `type` 100 (`2:2545` to `2:2553`).

## Not understood

- What the logs show as a packet right behind `AA01` (`1:612`, `2:611`, `3:614`). Most likely it's no message: its numbers are the same each time, and the original software seems to read the certificate's middle as a new packet.
- What `AE03` and `AE00` say, and the parts 1 and 2 of `6800`. The logs give only their lengths and part numbers.
- **Session 2, the files.** In starts 2 and 3, once the iPhone is there, the phone's side sends two packets of 22 bytes on it. The car only acknowledges the first. It answers the second with 2 bytes that no log prints (`2:2349` to `2:2383`, `3:1969`, `3:2012` to `3:2017`). Most likely the iPhone offers the picture of a song.
- What is in `1D01` beside its two lists and the language: names, versions, the controls and the power it offers.
- "START_VEHICLE_STATUS_UPDATES to HU" (`1:644`, `2:642`, `3:645`). No packet of that kind follows it.
- What the bit of the screen's `features` 16 means, and what the car does with the name 0xEE. That's the place where Microsoft's additions to USB put their mark.

## Not in the logs

Until our own recording of the second visit has them, the pretend Lexus does these as Apple's public pages and `/info` say, and marks each as a guess.

| What | Where it will come from |
| :- | :- |
| The bytes of the greeting, of `1D01`, `AE00`, `AE03`, `4154` and `5000`, and the parts 1 and 2 of `6800` | The USB half of our own recording |
| What the car needs to hear to `C0 53` | The same. Our own software gives the public projects' answer |
| What the car does with a cable that's pulled, when it's switched off, and when it ends the session itself | The same visit |
| The reports its touchpad and buttons send, and how often | The network half of our own recording |
| Calls, alerts, directions, and the second sound beside the music (`type` 101) | The same visit, one after the other |
| How the car asks for the time, how often it says that it's still there, and which question gets its playing speed | The network half of our own recording |
