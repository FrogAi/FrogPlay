# Borrowed parts

Everything in our builds that we didn't write, at the newest stable version on the day it was added. Each license lets us share it, as long as its text and copyright lines come with what we share.

## Built in

| Part | Version | License | In | Why |
| :- | :- | :- | :- | :- |
| Linux | 6.18.69 | GPL-2.0 WITH Linux-syscall-note | Our Linux | The newest long-term version on 2026-12-19; `linux/build.sh` checks it against kernel.org's signed list |
| musl | 1.2.5, as Rust 1.100.1 ships it | MIT | The launcher, the recorder, and our programs in our Linux | The C library Rust builds into each program for the dongle |
| Rust's standard library | 1.100.1 | MIT OR Apache-2.0 | Every Rust program | The language's own library. It builds in addr2line 0.27.1, gimli 0.34.0, miniz_oxide 0.9.1 and rustc-demangle 0.1.28 (MIT OR Apache-2.0, miniz_oxide also Zlib), to say where a program failed |
| LLVM's libunwind, crtbegin and crtend, and compiler-rt's builtins | As Rust 1.100.1 ships them, from LLVM 23.1.5 | Apache-2.0 WITH LLVM-exception | The launcher, the recorder, and our programs in our Linux | What Rust builds into each program for the dongle for unwinding, a program's start and end, and arithmetic the processor lacks |
| ed25519-dalek | 3.0.0 | BSD-3-Clause | The launcher, `key` and `sign` | Ed25519 signatures. Writing our own would be a security risk |
| curve25519-dalek | 5.1.0 | BSD-3-Clause | The same | Used by ed25519-dalek |
| subtle | 2.6.1 | BSD-3-Clause | The same | Used by curve25519-dalek, for comparisons that take the same time whatever the values |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | The same | SHA-512, which Ed25519 is built on |
| block-buffer, crypto-common, digest, hybrid-array, typenum | 0.12.3, 0.2.2, 0.11.3, 0.4.16, 1.20.1 | MIT OR Apache-2.0 | The same | The hashing interface sha2 and curve25519-dalek share |
| ed25519, signature | 3.0.0, 3.0.0 | Apache-2.0 OR MIT | The same | The signature types ed25519-dalek uses |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | The same | Used by curve25519-dalek and sha2 to pick code for each processor |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | `key` and `sign` | Lets curve25519-dalek and sha2 use the PC's faster instructions |
| libc | 0.2.192 | MIT OR Apache-2.0 | The recorder | Rust's names for the Linux calls its library leaves out, such as poll, inotify and packet sockets |

`tools/launcher/Cargo.lock` and `dongle/recorder/Cargo.lock` pin every version.

## Used only while building

These run while the launcher's programs are built and aren't in them: rustc_version 0.4.1 and semver 1.0.28 (both MIT OR Apache-2.0). For `key` and `sign` only, since curve25519-dalek uses it only on the PC's processor, so do curve25519-dalek-derive 0.1.1, proc-macro2 1.0.107, quote 1.0.47, syn 2.0.119 (all MIT OR Apache-2.0), and unicode-ident 1.0.27 ((MIT OR Apache-2.0) AND Unicode-3.0).

## Used only for testing

`tools/launcher/fuzz` and `dongle/recorder/fuzz` feed random input to the launcher's check and to what the recorder reads, with cargo-fuzz, on the PC only. They add libfuzzer-sys 0.4.13 ((MIT OR Apache-2.0) AND NCSA), which builds LLVM's libFuzzer into the fuzzing program, and arbitrary 1.5.0, cc 1.15.0, find-msvc-tools 0.1.18, jobserver 0.1.36, libc 0.2.192 and shlex 2.0.1 (all MIT OR Apache-2.0). `tools/launcher/fuzz/Cargo.lock` and `dongle/recorder/fuzz/Cargo.lock` pin them, beside crates that only other systems build (`cargo tree`, 2026-12-21).
