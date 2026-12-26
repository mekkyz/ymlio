#!/usr/bin/env python3
"""Records the session for the start page of the website. Usage: python3 packaging/record-view.py CONFQ SESSION.cast"""

import codecs
import fcntl
import json
import os
import pty
import select
import struct
import sys
import tempfile
import termios
import time

FILE = """\
# The shop
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment:
      TZ: Europe/Berlin
      DEBUG: no

  # the nightly backup needs this name
  db:
    image: 'postgres:17'
    volumes:
      - data:/var/lib/postgresql/data

volumes:
  data: {}
"""
DOWN, ENTER, BACKSPACE = "\x1b[B", "\r", "\x7f"
# seconds to wait, and what is typed then
KEYS = [(0.6, "c"), *((0.06, letter) for letter in "onfq compose.yml"), (0.6, ENTER)]
KEYS += [(2, DOWN), (0.7, DOWN), (1.3, ENTER), (1.2, BACKSPACE), (0.4, "9"), (1, ENTER)]
KEYS += [(2.2, "s"), (3.2, ENTER), (2, "q"), (1.2, "")]

WIDTH, HEIGHT = 80, 20
LETTERS, BACKGROUND = "d8dad8", "1d1f21"
SIXTEEN = "2a2c2e ff9b93 7ed387 f2cc60 8ab4f8 d7a6f0 7fd1c9 d8dad8 85898c ff9b93 7ed387 f2cc60 8ab4f8 d7a6f0 7fd1c9 ffffff"
THEME = {"fg": f"#{LETTERS}", "bg": f"#{BACKGROUND}", "palette": ":".join(f"#{colour}" for colour in SIXTEEN.split())}


def record(program, folder):
    """Types the keys into a shell in a terminal, and returns what came out and when."""
    child, terminal = pty.fork()
    if child == 0:
        os.chdir(folder)
        path = f"{os.path.dirname(program)}:/usr/bin:/bin"
        settings = {"PATH": path, "HOME": folder, "PS1": "$ ", "TERM": "xterm-256color", "COLORTERM": "truecolor", "LANG": "C.UTF-8"}
        os.execve("/bin/bash", ["bash", "--norc", "--noprofile"], settings)
    fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("4H", HEIGHT, WIDTH, 0, 0))
    decode = codecs.getincrementaldecoder("utf-8")().decode
    start, events = time.monotonic(), []
    end = start
    for pause, keys in KEYS:
        end += pause
        while select.select([terminal], [], [], max(0, end - time.monotonic()))[0]:
            piece = os.read(terminal, 65536)
            events.append([round(time.monotonic() - start, 3), "o", decode(piece)])
            if b"\x1b]11;?" in piece:
                # confq asks each terminal for its colours
                answers = [f"\x1b]{number};rgb:{colour[:2]}/{colour[2:4]}/{colour[4:]}\x07" for number, colour in ((10, LETTERS), (11, BACKGROUND))]
                os.write(terminal, "".join([*answers, "\x1b[?62c"]).encode())
        os.write(terminal, keys.encode())
    os.close(terminal)
    os.waitpid(child, 0)
    return events


def main():
    program, session = map(os.path.abspath, sys.argv[1:])
    with tempfile.TemporaryDirectory() as folder:
        compose = os.path.join(folder, "compose.yml")
        with open(compose, "w") as file:
            file.write(FILE)
        events = record(program, folder)
        with open(compose) as file:
            if file.read() != FILE.replace("1.27", "1.29"):
                sys.exit("the change was not saved, so this recording is not good")
    header = {"version": 2, "width": WIDTH, "height": HEIGHT, "theme": THEME}
    with open(session, "w") as file:
        file.writelines(json.dumps(line) + "\n" for line in [header, *events])


main()
