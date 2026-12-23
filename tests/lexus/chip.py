# The car's sign-in chip: right in its lengths and made up in its bytes

import hashlib
import os

from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

CERTIFICATE_LENGTH = 908  # AA01 is 918 bytes long (3:613). For the newer chip it's a guess

# What each asks to be given to sign, and gives back. The Lexus has the older one (3:620, 3:633)
CHIPS = {
    "newer": (32, 64),
    "older": (20, 128),
}


class Chip:
    def __init__(self, kind):
        self.signs, self.signature_length = CHIPS[kind]

        self.certificate = os.urandom(CERTIFICATE_LENGTH)

    # From catplay, which was tried with real iPhones, and xcertplay does the same
    def answer_auth_setup(self, request):
        if len(request) != 33 or request[0] != 1:
            raise ValueError(f"/auth-setup holds {len(request)} bytes, the first {request[0]}")

        key = X25519PrivateKey.generate()
        shared = key.exchange(X25519PublicKey.from_public_bytes(request[1:]))

        cipher = Cipher(algorithms.AES(hashlib.sha1(b"AES-KEY" + shared).digest()[:16]),
                        modes.CTR(hashlib.sha1(b"AES-IV" + shared).digest()[:16])).encryptor()
        signature = cipher.update(os.urandom(self.signature_length))

        # The same cipher goes on to read the ekey of SETUP
        return (key.public_key().public_bytes_raw() + len(self.certificate).to_bytes(4) + self.certificate +
                len(signature).to_bytes(4) + signature), cipher

    def sign(self, challenge):
        if len(challenge) != self.signs:
            raise ValueError(f"The chip signs {self.signs} bytes, not {len(challenge)}")

        return os.urandom(self.signature_length)
