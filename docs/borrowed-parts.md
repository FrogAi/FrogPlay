# Borrowed parts

Everything in our builds that we didn't write, at the newest stable version on the day it was added, or, for what Rust brings with it, the version in the newest stable Rust. Each license lets us share it, as long as its text and copyright lines come with what we share. The MPL-2.0 also has us say where its parts' source is: crates.io has it, unchanged. Linux asks for more: a build we share also needs its complete source, which is the Linux below with our changes, options and build script.

## Built in

| Part | Version | License | In | Why |
| :- | :- | :- | :- | :- |
| Linux | 6.18.70 | GPL-2.0 WITH Linux-syscall-note | Our Linux | The newest long-term version on 2026-12-22; `linux/build.sh` checks it against the checksum in kernel.org's signed list, copied into the script |
| Four fixes to Linux's USB driver, by Elvira Khabirova and Bobek Brzeczyszczykiewicz | Linux's commits a21aced0fc77 and 0a3f238ecbc5, and 15022196 and 15022197 on Linux's patchwork | As Linux | Our Linux | `linux/changes.patch` says what each is for, and when it can go |
| Four fixes to Linux's Wi-Fi driver, by Alastair D'Silva and Luka Gejak | Linux's commits 2fc87b00daf2 and a468dc94161a, which the driver's maintainer has taken but no Linux has yet, the second in a short form of our own, and 0bc4a591d152 and ff4d3699bf38 | As Linux | Our Linux | `linux/changes.patch` says what each is for, what it leaves out, and when it can go |
| hostapd | 2.12.2 | BSD-3-Clause | The radio's parts | Opens the dongle's hotspot. `radio/build.sh` builds it with its own encryption code and only what this hotspot needs |
| wpa_supplicant | 2.12.2 | BSD-3-Clause | The radio's parts | Joins the home Wi-Fi for an update, built the same way. It comes from hostapd's project and shares most of its code |
| libnl-tiny, by the OpenWrt project | Commit 40493a655d8c, the newest on 2026-12-22. It has no releases | LGPL-2.1 | hostapd and wpa_supplicant | How both talk to Linux's Wi-Fi. A build we share needs its source and `radio/build.sh`, so that anyone can build both with a changed one |
| Realtek's firmware for the RTL8821CS | 24.11.0 for Wi-Fi and 0x75b8f098 for Bluetooth, from linux-firmware 20261124 | Its own, in linux-firmware's `LICENCE.rtlwifi_firmware.txt`: it can be shared unchanged, with that text | The radio's parts | Runs in the radio itself, which keeps none of its own |
| wireless-regdb | 2026.09.03 | ISC | The radio's parts | Each country's Wi-Fi rules. Without them Linux allows no hotspot on the fast channels |
| musl | 1.2.5, as Rust 1.100.1 and Zig 0.17.1 ship it | MIT | The launcher, our programs in our Linux, hostapd, and wpa_supplicant | The C library Rust and Zig build into each program for the dongle |
| Rust's standard library | 1.100.1 | MIT OR Apache-2.0 | Every Rust program | The language's own library. It builds in addr2line 0.27.1, gimli 0.34.0, hashbrown 0.17.1, miniz_oxide 0.9.1, object 0.39.1 and rustc-demangle 0.1.28 (MIT OR Apache-2.0, miniz_oxide also Zlib), for its hash maps and to say where a program failed |
| LLVM's libunwind, crtbegin and crtend, and compiler-rt's builtins | As Rust 1.100.1 ships them, from LLVM 23.1.5 | Apache-2.0 WITH LLVM-exception | The launcher, and our programs in our Linux | What Rust builds into each program for the dongle for unwinding, a program's start and end, and arithmetic the processor lacks |
| Zig's compiler-rt | 0.17.1 | MIT | hostapd and wpa_supplicant | The same arithmetic, for what Zig builds |
| Inter, by Rasmus Andersson | 4.001, in Google Fonts' commit dbfdcd6cf817 | OFL-1.1 | The settings page | Its letters, drawn ahead by `page/`. The font itself isn't in there |
| aws-lc-rs, aws-lc-sys | 1.20.0, 0.48.0 | ISC AND (Apache-2.0 OR ISC), and for the second also Apache-2.0, MIT and BSD-3-Clause parts, all in its `LICENSE` | `carplay` | All encryption, hashes, signatures and random numbers of the CarPlay connections, and all encryption of an update's download and the check of its signature, by Amazon's AWS-LC, which has fast code for this processor |
| crypto-bigint | 0.7.12 | Apache-2.0 OR MIT | `carplay` | The large numbers of the pairing's password step |
| cmov, cpubits, ctutils, num-traits, zeroize | 0.5.4, 0.1.1, 0.4.9, 0.2.19, 1.9.2 | Apache-2.0 OR MIT | `carplay` | Used by crypto-bigint, num-traits also by num-complex, and zeroize by aws-lc-rs and rustls |
| rustls | 0.23.49 | Apache-2.0 OR ISC OR MIT | `carplay` | The encrypted connection that an update comes over |
| httpdate | 1.0.4 | MIT OR Apache-2.0 | `carplay` | Reads the time that a web server says, for when the dongle looked for an update last |
| once_cell, rustls-pki-types | 1.21.4, 1.16.0 | MIT OR Apache-2.0 | `carplay` | Used by rustls |
| rustls-webpki, untrusted | 0.103.17, 0.9.0 | ISC | `carplay` | Used by rustls |
| opusic-sys, with Opus inside | 0.7.9, 1.6.1 | BSD-3-Clause, both | `carplay` | Unpacks directions, messages, ringing, calls and Siri, which are Opus, and packs what the car's microphone hears. Its Opus is Xiph's own, byte for byte, but for the file that CMake reads (compared on 2026-12-23) |
| symphonia-codec-aac, symphonia-core | 0.6.1 | MPL-2.0 | `carplay` | Unpack the iPhone's music, which is AAC. Half a megabyte of memory, where the library that Android has takes 11 |
| symphonia-common, symphonia-metadata | 0.6.1 | MPL-2.0 | `carplay` | Used by those two |
| bitflags, bytemuck, lazy_static, log, num-complex, regex-lite, smallvec | 2.13.2, 1.25.2, 1.5.1, 0.4.35, 0.4.6, 0.1.9, 1.16.7 | MIT OR Apache-2.0, bytemuck also Zlib | `carplay` | Used by symphonia's parts |
| ed25519-dalek | 3.0.0 | BSD-3-Clause | The launcher, `key` and `sign` | Ed25519 signatures. Writing our own would be a security risk |
| curve25519-dalek | 5.1.0 | BSD-3-Clause | The same | Used by ed25519-dalek |
| subtle | 2.6.1 | BSD-3-Clause | The same, and `carplay` | Used by curve25519-dalek and rustls, for comparisons that take the same time whatever the values |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | The same | SHA-512, which Ed25519 is built on |
| block-buffer, crypto-common, digest, hybrid-array, typenum | 0.12.3, 0.2.2, 0.11.3, 0.4.16, 1.20.1 | MIT OR Apache-2.0 | The same | The hashing interface sha2 and curve25519-dalek share |
| ed25519, signature | 3.0.0, 3.0.0 | Apache-2.0 OR MIT | The same | The signature types ed25519-dalek uses |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | The same | Used by curve25519-dalek and sha2 to pick code for each processor |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | `key` and `sign` | Lets curve25519-dalek and sha2 use the PC's faster instructions |

`carplay/Cargo.lock`, `page/Cargo.lock` and `tools/launcher/Cargo.lock` pin every version, beside crates that only other systems build.

## Used only while building

These run while the launcher's programs are built and aren't in them: rustc_version 0.4.1 and semver 1.0.28 (both MIT OR Apache-2.0). For `key` and `sign` only, since curve25519-dalek uses it only on the PC's processor, so do curve25519-dalek-derive 0.1.1, proc-macro2 1.0.107, quote 1.0.47, syn 2.0.119 (all MIT OR Apache-2.0), and unicode-ident 1.0.27 ((MIT OR Apache-2.0) AND Unicode-3.0). syn is held at 2 by curve25519-dalek-derive 0.1.1.

For `carplay`, autocfg 1.5.2 (Apache-2.0 OR MIT) builds num-traits, and these build AWS-LC, cmake and pkg-config Opus too: cc 1.15.0, cmake 0.1.58, find-msvc-tools 0.1.18, jobserver 0.1.36, libc 0.2.192, pkg-config 0.3.34 and shlex 2.0.1 (all MIT OR Apache-2.0), and dunce 1.0.5 (CC0-1.0 OR MIT-0 OR Apache-2.0).

`page/` draws the settings page's letters, symbols and icon with resvg, on the PC only, and only its pictures get into the dongle. It and what it uses, by license (`cargo tree`, 2026-12-24):

- **MIT OR Apache-2.0:** arrayvec 0.7.9, base64 0.23.1, bitflags 2.13.2, cfg-if 1.0.5, crc32fast 1.5.6, data-url 0.3.2, fdeflate 0.3.7, fearless_simd 1.4.0, filtra 0.1.1, filtra_core 0.1.1, filtra_kernels 0.1.1, filtra_types 0.1.1, flate2 1.1.11, font-types 0.12.7, gif 0.14.2, image-webp 0.2.5, kurbo 0.13.2, libc 0.2.192, log 0.4.35, memmap2 0.9.12, once_cell 1.21.4, png 0.18.1, polycool 0.4.0, proc-macro2 1.0.107, quick-error 2.0.1, quote 1.0.47, read-fonts 0.47.0, resvg 0.51.0, roxmltree 0.21.3, simplecss 0.2.2, siphasher 1.0.6, skrifa 0.50.0, smallvec 1.16.7, stable_deref_trait 1.2.1, svgtypes 0.16.2, syn 3.0.10, unicode-bidi 0.3.18, unicode-script 0.5.9, unicode-vo 0.1.0, usvg 0.51.0, version_check 0.9.5 and weezl 0.1.12
- **MIT:** color_quant 1.1.0, float-cmp 0.9.0, fontconfig-parser 0.5.9, fontdb 0.24.0, harfrust 0.16.2, imagesize 0.15.0, pico-args 0.5.0, rgb 0.8.53, simd-adler32 0.3.10, strict-num 0.1.1, synstructure 0.14.0 and xmlwriter 0.1.0
- **Apache-2.0 OR MIT OR Zlib:** bytemuck 1.25.2, bytemuck_derive 1.12.1, miniz_oxide 0.8.9 and 0.9.1, tinyvec 1.13.3, zune-core 0.5.6 and zune-jpeg 0.5.19
- **Unicode-3.0:** yoke 0.8.4, yoke-derive 0.8.4, zerofrom 0.1.8 and zerofrom-derive 0.1.8
- **MIT OR Unlicense:** byteorder-lite 0.1.0 and memchr 2.8.4
- **Zlib:** foldhash 0.2.0 and slotmap 1.1.1
- **BSD-3-Clause:** tiny-skia 0.12.0 and tiny-skia-path 0.12.0
- **0BSD OR Apache-2.0 OR MIT:** adler2 2.0.1
- **BSD-2-Clause:** arrayref 0.3.9
- **(MIT OR Apache-2.0) AND Unicode-3.0:** unicode-ident 1.0.27

## Used only for testing

`carplay/fuzz` and `tools/launcher/fuzz` feed random input to the code that reads bytes from an iPhone, a network or a web server, and to the launcher's check, with cargo-fuzz, on the PC only. They add libfuzzer-sys 0.4.13 ((MIT OR Apache-2.0) AND NCSA), which builds LLVM's libFuzzer into the fuzzing program, and arbitrary 1.5.0, cc 1.15.0, find-msvc-tools 0.1.18, jobserver 0.1.36, libc 0.2.192 and shlex 2.0.1 (all MIT OR Apache-2.0). Their `Cargo.lock` files pin them, beside crates that only other systems build (`cargo tree`, 2026-12-21).

## Tools

xfel 1.4.0 (MIT) talks to the dongle over USB recovery, and its program that sets up the memory runs on the dongle, from the owner's own copy.

These build and test our Linux and our programs, and aren't in them: for Linux, kernel.org's GCC 16.2.0 with binutils 2.47.20260726, which `linux/build.sh` checks as it does Linux itself, for hostapd, wpa_supplicant, AWS-LC and Opus Zig 0.17.1, and for the rest, binutils 2.42 and GCC 13.3.0 for ARM, CMake 3.28.3 for Opus, dtc 1.7.0, kmod 31, OpenSSL 3.0.13 and squashfs-tools 4.6.1, all Ubuntu's, and QEMU 11.2.0. Python's cryptography 41.0.7, Ubuntu's too, signs an update. squashfs-tools 4.7 to 4.7.5 have a fault in duplicate checking that 4.7.6 fixes.
