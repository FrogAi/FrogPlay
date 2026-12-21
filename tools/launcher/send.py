# Has the dongle's launcher run a program, and prints its answer. Ends with an error unless the program ended with exit
# status 0. Runs as: python3 -m tools.launcher.send SIGN PRIVATE ADDRESS PROGRAM
import subprocess
import sys
import urllib.request

from pathlib import Path


def send(sign, private, address, program):
    page = f"http://{address}/cgi-bin/launch"
    with urllib.request.urlopen(page) as answer:
        nonce = answer.read().decode().strip()

    body = subprocess.run([sign, private, nonce], check=True, input=program, stdout=subprocess.PIPE).stdout
    with urllib.request.urlopen(page, body) as answer:
        return answer.read()


if __name__ == "__main__":
    sign, private, address, program = sys.argv[1:]
    answer = send(sign, private, address, Path(program).read_bytes())
    sys.stdout.buffer.write(answer)
    if not answer.endswith(b"exit status: 0\n"):
        sys.exit("The program didn't end with exit status 0")
