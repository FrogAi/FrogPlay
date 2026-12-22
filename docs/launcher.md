# The launcher

A page on the dongle's own web server that runs a program the PC sends, but only one signed with a key the PC keeps. It lets the PC run the recorder and other checks beside Ottocast's software, from the dongle's memory, without writing the flash each time. It goes into the customer slot once, with the recovery helper, and an unplug ends everything it started.

## On the dongle

Three files go into the customer slot:

- `launcher/key`: the public half of the PC's key, 32 bytes.
- `launcher/launch`: the program that checks and runs what the PC sends.
- `ota/www/cgi-bin/launch`: the page, which writes the answer's header and runs `launcher/launch` with the key and `/tmp`, its errors going into the answer, since the web server drops them. Ottocast's `lyUpdate.sh` copies it into the folder its web server serves, so it answers at `http://192.168.1.101/cgi-bin/launch`.

`launch KEY FOLDER` answers one request, from the variables the web server sets and the body on its input. `FOLDER` is a full path.

- **GET** makes a new nonce of 32 random bytes, keeps it in `FOLDER/launch-nonce` in place of any earlier one, and answers it in hex on one line.
- **POST** takes a body made of a program followed by its signature: 64 bytes of Ed25519, by the PC's key, over the nonce followed by the program. It takes the nonce out of `FOLDER` before anything else, so each nonce is good for one POST, accepted or not. It runs the program only when:
  - a whole nonce was there,
  - `CONTENT_LENGTH` gives the body's size, at most 64 bytes plus 4 MiB (chosen: several times the size of a program of ours),
  - that many bytes arrive,
  - and the signature passes `verify_strict`.

  It then writes the program to `FOLDER/launch-` followed by the first 8 bytes of the nonce in hex, readable and runnable by its owner only. It runs it from `FOLDER`, with no input and with both its output and its errors going into the answer, deletes the file when it ends, and adds one last line saying how it ended, in Rust's words: `exit status: 0`, for one. If the program's own last line has no line break, this follows straight on from it.
- **Any other method is refused.**

Every answer is plain text with status 200. A refusal, or a program the dongle can't start, ends the answer with one line, `Error: ` and the reason, in Rust's words. A POST with no nonce waiting shows as `No such file or directory`. Nothing runs then. No file is left behind either, apart from two cases: a request for a nonce while the folder is full leaves an empty nonce file, and a refused method leaves the nonce that was waiting.

A program can be anything the dongle's Linux runs from a file, a shell script included. It runs as root, like Ottocast's own programs, and from `FOLDER`, which is in memory. It mustn't delete its own file, or the answer ends with an error in place of how it ended. A program that leaves something running after it ends has to close its output first, or the answer stays open. A program meant to run on after the PC has gone has to close its output too. Its output is the answer, and once the web server gives up on the PC, the next write ends a shell script (SIGPIPE). A Rust program gets an error from that write instead, which ends it unless it ignores the error.

Anyone on the dongle's Wi-Fi can ask for a nonce, which throws away the one before it. That can only make a launch fail, since nothing runs without the PC's key. A POST that never finishes its body does more: the web server never gives up on it, so its launcher holds memory for the size it gave, up to 4 MiB, for as long as the connection stays open. Each such connection holds its own, so about eight at once would use up the dongle's free memory.

## On the PC

The functions in `tools/launcher/build.py` build the three programs, with no folder of this PC in them: `launcher()` gives the launcher, and `tools()` the folder that holds `key` and `sign`. `cargo()` gives other crates of ours the same build, as `dongle/recorder/build.py` does for the recorder.

- `key PRIVATE PUBLIC` makes a key: 32 random bytes in `PRIVATE`, readable by its owner only, and its public half in `PUBLIC`. It refuses to replace a file. The private key stays outside every repository.
- `sign PRIVATE NONCE` reads a program on its input and writes the body to send for it, given the nonce in hex as the page answered it.
- `python3 -m tools.launcher.send SIGN PRIVATE ADDRESS PROGRAM` asks the page at `ADDRESS` for a nonce, signs `PROGRAM` with `SIGN`, sends it, and prints the answer. It ends with an error unless the answer's last line is `exit status: 0`.
