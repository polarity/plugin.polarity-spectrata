"""Minimal Windows CLAP host for deterministic Spectrata README captures."""

import ctypes as c
import math
import os
import random
import sys
import tempfile
import time
import tkinter as tk
from pathlib import Path

from PIL import ImageGrab

if not __debug__:
    raise RuntimeError("CLAP capture requires Python assertions")
profile = tempfile.TemporaryDirectory()
os.environ["SPECTRATA_CAPTURE_PROFILE"] = profile.name
c.windll.user32.SetProcessDPIAware()
ptr = c.c_void_p
s = c.c_char_p
u = c.c_uint32
f = c.CFUNCTYPE
b = c.c_bool
d = c.c_double
i = c.c_int32
pp = c.POINTER(ptr)


def tab(x):
    return c.cast(x, pp)


def cb(sig, fn):
    x = sig(fn)
    refs.append(x)
    return c.cast(x, ptr)


refs = []


class Host(c.Structure):
    _fields_ = [
        ("api", u * 3),
        ("ctx", ptr),
        ("name", s),
        ("vendor", s),
        ("url", s),
        ("version", s),
        ("ext", ptr),
        ("restart", ptr),
        ("request", ptr),
        ("callback", ptr),
    ]


noop = cb(f(None, ptr), lambda x: None)
host = Host(
    (u * 3)(1, 2, 0),
    None,
    b"Test",
    b"Local",
    b"",
    b"1",
    cb(f(ptr, ptr, s), lambda h, n: None),
    noop,
    noop,
    noop,
)
path = Path("target/release/polarity_spectrata.dll").resolve()
lib = c.CDLL(str(path))


class Entry(c.Structure):
    _fields_ = [
        ("api", u * 3),
        ("init", f(b, s)),
        ("deinit", f(None)),
        ("get", f(ptr, s)),
    ]


e = Entry.in_dll(lib, "clap_entry")
assert e.init(os.fsencode(path))
fac = e.get(b"clap.plugin-factory")
p = f(ptr, ptr, ptr, s)(tab(fac)[2])(fac, c.byref(host), b"de.polarity-music.spectrata")


def call(n, res, *arg):
    return f(res, ptr, *arg)(tab(p)[n])


assert call(2, b)(p)


def ext(name):
    return tab(call(10, ptr, s)(p, name))


N = 1024
assert call(4, b, d, u, u)(p, 48000.0, 1, N)
assert call(6, b)(p)


class Audio(c.Structure):
    _fields_ = [
        ("a", pp),
        ("a64", ptr),
        ("channels", u),
        ("latency", u),
        ("constant", c.c_uint64),
    ]


class Process(c.Structure):
    _fields_ = [
        ("time", c.c_int64),
        ("n", u),
        ("transport", ptr),
        ("inputs", ptr),
        ("outputs", ptr),
        ("ni", u),
        ("no", u),
        ("events", ptr),
        ("out", ptr),
    ]


class Event(c.Structure):
    _fields_ = [
        ("size", u),
        ("time", u),
        ("space", c.c_uint16),
        ("type", c.c_uint16),
        ("flags", u),
        ("id", u),
        ("cookie", ptr),
        ("note", i),
        ("port", c.c_int16),
        ("channel", c.c_int16),
        ("key", c.c_int16),
        ("value", d),
    ]


params = ext(b"clap.params")
ids = {}
for j in range(f(u, ptr)(params[0])(p)):
    info = c.create_string_buffer(1800)
    assert f(b, ptr, u, ptr)(params[1])(p, j, info)
    ids[info.raw[16:].split(b"\0")[0].decode()] = u.from_buffer(info).value

events = []


def param(name, value):
    events.append(
        Event(c.sizeof(Event), 0, 0, 5, 0, ids[name], None, -1, -1, -1, -1, value)
    )


ins = (ptr * 3)(
    None,
    cb(f(u, ptr), lambda x: len(events)),
    cb(f(ptr, ptr, u), lambda x, j: c.addressof(events[j])),
)
outs = (ptr * 2)(None, cb(f(b, ptr, ptr), lambda x, y: True))


def addr(x):
    return c.addressof(x)


samples = [(c.c_float * N)() for _ in range(6)]
inputs = (Audio * 2)(
    *[
        Audio((ptr * 2)(addr(samples[k]), addr(samples[k + 1])), None, 2, 0, 0)
        for k in (0, 2)
    ]
)
outputs = Audio((ptr * 2)(addr(samples[4]), addr(samples[5])), None, 2, 0, 0)
block = Process(0, N, None, addr(inputs), addr(outputs), 2, 1, addr(ins), addr(outs))
process = call(9, i, ptr)


def run():
    assert process(p, addr(block)) > 0
    events.clear()
    block.time += N
    assert all(map(math.isfinite, samples[4]))
    return max(map(abs, samples[4]))


def set_text(name, text):
    value = d()
    assert f(b, ptr, u, s, ptr)(params[4])(
        p, ids[name], text.encode(), c.byref(value)
    ), name
    param(name, value.value)


set_text("Downwards Ratio", "3.00:1")
set_text("Upwards Ratio", "1.35:1")
set_text("Global Threshold", "-22")
set_text("Threshold Curve", "-0.18")
param("Smoothing", 0.17)
root = tk.Tk()
root.overrideredirect(True)
root.attributes("-topmost", True)
root.geometry("1360x736+0+0")
root.update()
gui = ext(b"clap.gui")
assert f(b, ptr, s, b)(gui[2])(p, b"win32", False)


class Window(c.Structure):
    _fields_ = [("api", s), ("handle", ptr)]


window = Window(b"win32", root.winfo_id())
assert f(b, ptr, ptr)(gui[10])(p, c.byref(window))


def pump(duration):
    deadline = time.monotonic() + duration
    while time.monotonic() < deadline:
        root.update()
        call(11, None)(p)
        time.sleep(0.005)


pump(0.35)
# Four seconds of harmonics and pinkish seeded noise at 48 kHz, stereo.
rng = random.Random(44)
noise = 0
tones = [
    (82, 0.19),
    (123, 0.09),
    (164, 0.08),
    (246, 0.06),
    (330, 0.045),
    (493, 0.025),
    (740, 0.029),
    (988, 0.017),
    (1480, 0.014),
    (2960, 0.009),
    (5920, 0.006),
]
for k in range(192):
    for j in range(N):
        t = (block.time + j) / 48000
        noise = 0.93 * noise + rng.uniform(-0.026, 0.026)
        x = (
            sum(a * math.sin(math.tau * hz * t) for hz, a in tones)
            + noise
            + rng.uniform(-0.018, 0.018)
        )
        samples[0][j] = x
        samples[1][j] = x
    peak = run()
    if k % 8 == 0:
        call(11, None)(p)
assert 0.01 < peak < 1 and abs(peak - max(map(abs, samples[0]))) > 0.005

width, height = u(), u()
assert f(b, ptr, ptr, ptr)(gui[5])(p, c.byref(width), c.byref(height))
assert (width.value, height.value) == (1360, 736), (width.value, height.value)


# Synchronize to the same point in the real meter release on every run.
# The editor decays its LEDs by wall time, independently of the audio clock.
def lit_segments(image, y):
    for index in range(32):
        if image.getpixel((626 + 8 * index, y))[1] < 100:
            return index
    return 32


deadline = time.monotonic() + 1
while time.monotonic() < deadline:
    pump(0.005)
    image = ImageGrab.grab(bbox=(0, 0, width.value, height.value))
    if (lit_segments(image, 35), lit_segments(image, 51)) == (13, 13):
        break
else:
    sys.exit(8)  # A slow desktop can skip a frame. Retry in a fresh host.
assert image.size == (1360, 736)
assert image.getpixel((0, 0)) == image.getpixel((1359, 0))
assert len(image.getcolors(maxcolors=100000) or []) > 200
image.save(sys.argv[1])
f(None, ptr)(gui[3])(p)
root.destroy()
call(7, None)(p)
call(5, None)(p)
call(3, None)(p)
e.deinit()
profile.cleanup()
