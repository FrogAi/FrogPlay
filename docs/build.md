# Build FrogPlay yourself

You only need this if you want to change the software.

1. A dongle gets its updates from the address in the file `carplay/publisher`, and checks them with the key in there. To have yours take your own builds, put your own address and key into that file first. The top of `tools/update.py` says how to make a key.
2. In a WSL window, which [the install guide](install.md#get-the-pc-ready) explains, install the programs that build it. They need about 4 GB of room:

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

4. Install it as [the install guide](install.md#install) describes, with `my-software` in place of `software`.
5. If you put in your own address, dongles with your software look there for newer builds. The top of `tools/update.py` says how to make the file that your address has to offer.
