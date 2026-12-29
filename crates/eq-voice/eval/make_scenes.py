"""Builds the evaluation scenes from public recordings.

    python -I make_scenes.py DATA OUT --split tune|test

DATA is filled by fetch.sh. Every scene is a directory below OUT with

    mix.wav      what the microphone hears, 48 kHz mono
    target.wav   the user alone: direct sound and early reflections
    other.wav    the other talker as heard at the microphone (lock scenes)
    noise.wav    everything else
    scene.json   condition, levels, speakers and who talks when

and enrolment recordings are in OUT/enroll. The tuning and the test split share
no speaker and no noise recording. The same seed gives the same scenes.
"""

import argparse
import csv
import glob
import hashlib
import io
import json
import os

import numpy as np
import pyarrow.parquet as pq
import pyroomacoustics as pra
import soundfile as sf
import soxr
from scipy.signal import butter, fftconvolve, sosfilt

SR = 48_000

EARS = {
    "tune": ["p004", "p009", "p010", "p023", "p006", "p011", "p012", "p028"],
    "test": ["p005", "p007", "p016", "p019", "p038", "p046", "p013", "p024", "p030", "p035", "p041", "p068"],
}
MALE = {"p004", "p009", "p010", "p023", "p005", "p007", "p016", "p019", "p038", "p046"}


def in_split(key, split):
    """Assigns a recording to one of the two splits for good."""
    return (hashlib.sha1(key.encode()).digest()[0] % 2 == 0) == (split == "tune")


def load(source):
    x, sr = sf.read(source, dtype="float32", always_2d=True)
    x = x.mean(1)
    return x if sr == SR else soxr.resample(x, sr, SR)


def frames_db(x, size=960):
    f = x[: len(x) // size * size].reshape(-1, size)
    return 10 * np.log10((f**2).mean(1) + 1e-12)


def active_level(x):
    """Level of the loud parts, which is what a listener would call the level."""
    e = frames_db(x)
    top = np.percentile(e, 95)
    return 10 * np.log10((10 ** (e[e > top - 25] / 10)).mean())


def set_level(x, db):
    return x * 10 ** ((db - active_level(x)) / 20)


class Speech:
    """Dry speech of one split: EARS (English) and Common Voice (Korean)."""

    def __init__(self, data, split, rng):
        self.rng = rng
        self.data = data
        self.speakers = {p: {"lang": "en", "sex": "m" if p in MALE else "f"} for p in EARS[split]}
        self._korean(split)

    def _korean(self, split):
        by = {}
        for part in ("train", "dev", "test", "other"):
            with open(f"{self.data}/cv_ko/{part}.tsv", newline="") as f:
                for r in csv.DictReader(f, delimiter="\t", quoting=csv.QUOTE_NONE):
                    path = f"{self.data}/cv_ko/clips/ko_{part}_0/{r['path']}"
                    if os.path.exists(path):
                        by.setdefault(r["client_id"], []).append((path, r["gender"]))
        want = {"tune": 10, "test": 20}[split]
        found = 0
        for client in sorted(by, key=lambda c: hashlib.sha1(c.encode()).digest()):
            clips = sorted(by[client])
            if len(clips) < 10 or not in_split(client, split):
                continue
            # Crowd sourced: keep speakers whose recordings are clean enough to
            # serve as a reference.
            good = []
            for path, _ in clips[:40]:
                x = load(path)
                e = frames_db(x)
                if len(x) > 2.5 * SR and np.percentile(e, 95) - np.percentile(e, 8) > 38 and np.abs(x).max() < 0.99:
                    good.append(path)
            if len(good) < 8:
                continue
            sex = {"male_masculine": "m", "female_feminine": "f"}.get(clips[0][1], "?")
            self.speakers["ko" + client[:6]] = {"lang": "ko", "sex": sex, "clips": good}
            found += 1
            if found == want:
                break

    def talk(self, who, seconds):
        """Running speech for the scenes."""
        info = self.speakers[who]
        if info["lang"] == "en":
            files = glob.glob(f"{self.data}/ears/{who}/freeform_speech_*.wav")
            files = [f for f in sorted(files) if sf.info(f).duration > seconds + 10]
            f = files[int(self.rng.integers(len(files)))]
            start = int(self.rng.integers(3 * SR, sf.info(f).frames - int((seconds + 2) * SR)))
            x, _ = sf.read(f, start=start, frames=int(seconds * SR), dtype="float32")
            return x
        # The first clips are reserved for the enrolment.
        clips = info["clips"][len(info["clips"]) // 2 :]
        return self._join(self.rng.permutation(clips), seconds)

    def style(self, who, style):
        f = f"{self.data}/ears/{who}/sentences_0{self.rng.integers(1, 3)}_{style}.wav"
        return load(f)

    def excited(self, who, seconds):
        """Calm speech, then two excited passages, then calm speech again. The
        levels are left as they were recorded: who shouts is louder."""
        calm = [f"sentences_{i}_regular" for i in (15, 16, 17, 18)]
        wild = ["sentences_05_loud", "sentences_06_loud", "sentences_11_highpitch", "sentences_09_fast"]
        wild += [f"emo_{e}_sentences" for e in ("anger", "extasy", "amusement", "fear", "distress")]
        calm, wild = self.rng.permutation(calm), self.rng.permutation(wild)
        parts = []
        for name in (calm[0], wild[0], wild[1], calm[1]):
            x = load(f"{self.data}/ears/{who}/{name}.wav")
            e = frames_db(x)
            on = np.flatnonzero(e > np.percentile(e, 95) - 30)
            x = x[max(0, on[0] - 5) * 960 : (on[-1] + 8) * 960][: int(seconds * SR)].copy()
            x[-SR // 50 :] *= np.linspace(1, 0, SR // 50)
            parts += [x, np.zeros(int(0.4 * SR), np.float32)]
        return np.concatenate(parts), [str(w) for w in wild[:2]]

    def enrolment(self, who, seconds):
        info = self.speakers[who]
        if info["lang"] == "en":
            files = sorted(glob.glob(f"{self.data}/ears/{who}/rainbow_*_regular.wav"))
            files += sorted(glob.glob(f"{self.data}/ears/{who}/sentences_*_regular.wav"))
        else:
            files = info["clips"][: len(info["clips"]) // 2]
        return self._join(self.rng.permutation(files), seconds)

    def _join(self, files, seconds):
        out = []
        while sum(map(len, out)) < seconds * SR:
            x = set_level(load(files[len(out) % len(files)]), -28)
            e = frames_db(x)
            on = np.flatnonzero(e > np.percentile(e, 95) - 30)
            out.append(x[max(0, on[0] - 5) * 960 : (on[-1] + 8) * 960])
        return np.concatenate(out)[: int(seconds * SR)]


class Rooms:
    def __init__(self, rng):
        self.rng = rng

    def new(self, rt60):
        r = self.rng
        self.dims = np.array([r.uniform(3, 5.5), r.uniform(2.8, 5), r.uniform(2.3, 2.8)])
        self.absorption, order = pra.inverse_sabine(rt60, self.dims)
        self.order = min(order, 24)
        self.mic = np.array([r.uniform(1.0, self.dims[0] - 1.0), r.uniform(0.5, 1.0), r.uniform(0.8, 1.2)])

    def response(self, distance):
        """Impulse response from a random point at `distance` to the microphone."""
        r = self.rng
        for _ in range(200):
            v = np.array([r.normal(), abs(r.normal()) + 0.2, r.normal() * 0.35])
            p = self.mic + v / np.linalg.norm(v) * distance
            if np.all(p > 0.15) and np.all(p < self.dims - 0.15):
                break
        else:
            p = np.clip(p, 0.15, self.dims - 0.15)
        room = pra.ShoeBox(
            self.dims, fs=SR, materials=pra.Material(self.absorption), max_order=self.order, air_absorption=True
        )
        room.add_source(p)
        room.add_microphone(self.mic)
        room.compute_rir()
        h = room.rir[0][0].astype(np.float32)
        # Keep the direct sound at time zero and full level.
        start = max(0, int(np.argmax(np.abs(h) > 0.3 * np.abs(h).max())) - 40)
        h = h[start:]
        return h / np.abs(h).max()


def early(h):
    """The part of a response that a listener does not perceive as reverb."""
    n = int(0.05 * SR)
    fade = int(0.01 * SR)
    w = np.ones(min(len(h), n + fade), np.float32)
    if len(w) > n:
        w[n:] = np.linspace(1, 0, fade)[: len(w) - n]
    return h[: len(w)] * w


def loudspeaker(x, rng):
    """Small desktop speakers: no deep bass, a few resonances."""
    y = sosfilt(butter(2, [rng.uniform(90, 180), rng.uniform(12_000, 18_000)], "bandpass", fs=SR, output="sos"), x)
    for _ in range(3):
        f = np.exp(rng.uniform(np.log(200), np.log(8000)))
        y = y + rng.uniform(-0.4, 0.5) * sosfilt(butter(1, [f / 1.3, f * 1.3], "bandpass", fs=SR, output="sos"), x)
    return y.astype(np.float32)


class Noises:
    def __init__(self, data, split, rng):
        self.data, self.rng = data, rng
        self.fsd = {}
        with open(f"{data}/fsd50k/pick.txt") as f:
            for line in f:
                group, clip = line.split()
                path = f"{data}/fsd50k/clips/{clip}.wav"
                if in_split(clip, split) and os.path.exists(path):
                    self.fsd.setdefault(group, []).append(path)
        self.esc = {}
        root = f"{data}/esc50/x/ESC-50-master"
        with open(f"{root}/meta/esc50.csv", newline="") as f:
            for r in csv.DictReader(f):
                if in_split(r["src_file"], split):
                    self.esc.setdefault(r["category"], []).append(f"{root}/audio/{r['filename']}")
        self.keys = {}
        for kind in ("blue", "red", "membrane", "pantograph"):
            files = sorted(glob.glob(f"{data}/keyboards/16564409/x/{kind}/*.wav"))
            self.keys[kind] = [f for f in files if in_split(os.path.basename(f), split)]
        self.music = pq.read_table(f"{data}/fma/{'a' if split == 'tune' else 'b'}.parquet", columns=["audio", "instrumental"])
        self.ambience = {}
        for f in sorted(glob.glob(f"{data}/demand/*.parquet")):
            t = pq.read_table(f)
            for name, audio in zip(t["name"].to_pylist(), t["audio"]):
                env, clip = name.split("/")
                # The channels of a session are nearly identical: split by time.
                channel, part = clip.removesuffix(".ogg").split("_")
                if channel == "ch01" and (int(part) < 12) == (split == "tune"):
                    self.ambience.setdefault(env, []).append(audio)

    def pick(self, items):
        return items[int(self.rng.integers(len(items)))]

    def fill(self, make, n):
        """Loops clips from `make` with cross fades until `n` samples are full."""
        out = np.zeros(n, np.float32)
        pos, fade = 0, SR // 10
        while pos < n:
            x = make()
            if len(x) < SR:
                x = np.tile(x, SR // len(x) + 1)
            x = x / (np.sqrt((x**2).mean()) + 1e-9)
            x = x.copy()
            ramp = np.linspace(0, 1, fade, dtype=np.float32)
            if pos:
                x[:fade] *= ramp
            x[-fade:] *= ramp[::-1]
            m = min(len(x), n - pos)
            out[pos : pos + m] += x[:m]
            pos += len(x) - fade
        return out

    def fan(self, n):
        r = self.rng
        kind = r.integers(4)
        if kind == 0:
            return self.fill(lambda: load(self.pick(self.fsd["fan"])), n)
        if kind == 1:
            return self.fill(lambda: load(self.pick(self.esc["vacuum_cleaner"])), n)
        if kind == 2:
            env = self.pick(["OOFFICE_48k", "DWASHING_48k", "OHALLWAY_48k"])
            return self.fill(lambda: load(io.BytesIO(self.pick(self.ambience[env]).as_py())), n)
        # A computer fan: shaped noise plus blade tones and mains hum.
        spectrum = np.fft.rfft(r.standard_normal(n))
        f = np.fft.rfftfreq(n, 1 / SR)
        spectrum *= (np.maximum(f, 30) / 1000) ** -r.uniform(0.4, 1.0)
        x = np.fft.irfft(spectrum, n)
        x /= np.sqrt((x**2).mean())
        t = np.arange(n) / SR
        base = r.uniform(90, 400)
        for k in range(1, 5):
            x += r.uniform(0.05, 0.4) / k * np.sin(2 * np.pi * base * k * t + r.uniform(0, 6))
        x += 0.3 * np.sin(2 * np.pi * r.choice([50, 60]) * 2 * t)
        return x.astype(np.float32)

    def keyboard(self, n):
        """Typing and mouse clicks, either recorded or sequenced from single keys."""
        r = self.rng
        kind = r.integers(4)
        if kind == 0:
            return self.fill(lambda: load(self.pick(self.fsd["keyboard"])), n)
        if kind == 1:
            return self.fill(lambda: load(self.pick(self.esc["keyboard_typing"])), n)
        out = np.zeros(n + SR, np.float32)
        switch = self.pick(["blue", "red", "membrane", "pantograph"])
        keys = [load(self.pick(self.keys[switch])) for _ in range(12)]
        keys = [k / (np.abs(k).max() + 1e-9) for k in keys]
        # Games hold a few keys with uneven rhythm, chat is a steady stream.
        typical = r.choice([0.09, 0.14, 0.25])
        pos = int(r.uniform(0, 0.5) * SR)
        while pos < n:
            for _ in range(int(r.integers(4, 30))):
                k = self.pick(keys) * 10 ** (r.normal(0, 3) / 20)
                if pos + len(k) >= len(out):
                    break
                out[pos : pos + len(k)] += k
                pos += int(typical * np.exp(r.normal(0, 0.45)) * SR)
            pos += int(r.uniform(0.1, 1.2) * SR)
        for _ in range(int(r.integers(0, n // SR))):
            x = load(self.pick(self.esc["mouse_click"]))
            at = int(r.integers(0, n))
            x = x[: SR // 2] / (np.abs(x).max() + 1e-9)
            out[at : at + len(x)] += x[: len(out) - at] * r.uniform(0.3, 1)
        return out[:n]

    def song(self, n, instrumental=None):
        for _ in range(100):
            i = int(self.rng.integers(self.music.num_rows))
            if instrumental is None or bool(self.music["instrumental"][i].as_py()) == instrumental:
                x = load(io.BytesIO(self.music["audio"][i].as_py()["bytes"]))
                e = frames_db(x)
                if len(x) > n and np.percentile(e, 95) > -40:
                    start = int(self.rng.integers(0, len(x) - n))
                    return x[start : start + n]
        raise RuntimeError("no music found")

    def game(self, n):
        """Shots, explosions and steps over quiet music."""
        r = self.rng
        out = set_level(self.song(n), -48).astype(np.float32)
        for group, rate, level in (("gun", 0.8, -26), ("boom", 0.25, -26), ("steps", 0.3, -36), ("whoosh", 0.3, -32), ("door", 0.2, -34)):
            for _ in range(r.poisson(rate * n / SR)):
                x = load(self.pick(self.fsd[group]))[: 3 * SR]
                if np.abs(x).max() < 1e-3 or len(x) < 960:
                    continue
                x = set_level(x, level + r.normal(0, 3))
                at = int(r.integers(0, n))
                m = min(len(x), n - at)
                out[at : at + m] += x[:m]
        return out

    def home(self, n):
        env = self.pick(["DKITCHEN_48k", "DLIVING_48k"])
        return self.fill(lambda: load(io.BytesIO(self.pick(self.ambience[env]).as_py())), n)

    def people(self, n):
        """Many voices at once, as in a voice chat party or a cafe."""
        return self.fill(lambda: load(io.BytesIO(self.pick(self.ambience["OMEETING_48k"]).as_py())), n)


class Builder:
    def __init__(self, data, out, split, seed):
        self.rng = np.random.default_rng([seed, 1 if split == "tune" else 2])
        self.out = out
        self.speech = Speech(data, split, self.rng)
        self.rooms = Rooms(self.rng)
        self.noises = Noises(data, split, self.rng)
        self.count = 0
        os.makedirs(f"{out}/enroll", exist_ok=True)
        for who in self.speech.speakers:
            self.enrol(who)

    def names(self, lang=None):
        return [s for s, i in self.speech.speakers.items() if lang is None or i["lang"] == lang]

    def enrol(self, who):
        """Another recording at another place: own room, colour and noise floor."""
        r = self.rng
        x = self.speech.enrolment(who, 20)
        self.rooms.new(r.uniform(0.2, 0.4))
        x = fftconvolve(x, self.rooms.response(r.uniform(0.2, 0.5)))[: len(x)]
        x = set_level(x, r.uniform(-32, -22))
        noise = self.noises.fan(len(x))
        x = x + set_level(noise, active_level(x) - r.uniform(28, 40))
        sf.write(f"{self.out}/enroll/{who}.wav", np.clip(x, -1, 1), SR, subtype="FLOAT")

    def partner(self, who):
        """Another speaker, every second time of the same sex."""
        me = self.speech.speakers[who]
        same = self.rng.random() < 0.5
        options = [s for s, i in self.speech.speakers.items() if s != who and i["lang"] == me["lang"]]
        fitting = [s for s in options if (self.speech.speakers[s]["sex"] == me["sex"]) == same]
        return self.noises.pick(fitting or options)

    def write(self, condition, target, noise, other, info, reverb=None):
        n = len(target)
        zero = np.zeros(n, np.float32)
        noise = zero if noise is None else noise[:n]
        if condition not in ("clean", "style"):
            # The microphone's own noise, so that pauses are not digital silence.
            noise = noise + self.rng.standard_normal(n).astype(np.float32) * 10 ** (self.rng.uniform(-78, -68) / 20)
        other = zero if other is None else other[:n]
        mix = (target if reverb is None else reverb) + noise + other
        gain = min(1, 0.95 / (np.abs(mix).max() + 1e-9))
        d = f"{self.out}/{condition}_{self.count:03d}"
        self.count += 1
        os.makedirs(d, exist_ok=True)
        parts = {"mix": mix, "target": target}
        if noise.any():
            parts["noise"] = noise
        if other.any():
            parts["other"] = other
        for name, x in parts.items():
            sf.write(f"{d}/{name}.wav", (x * gain).astype(np.float32), SR, subtype="FLOAT")
        with open(f"{d}/scene.json", "w") as f:
            json.dump({"condition": condition, **info}, f, indent=1)

    def place(self, dry, distance, level):
        """Puts a talker into the current room: (with reverb, early part only)."""
        h = self.rooms.response(distance)
        wet = fftconvolve(dry, h)[: len(dry)].astype(np.float32)
        ref = fftconvolve(dry, early(h))[: len(dry)].astype(np.float32)
        gain = 10 ** ((level - active_level(ref)) / 20)
        return wet * gain, ref * gain

    def noisy(self, condition, make, snrs, seconds=10, rt60=(0.2, 0.4), distance=(0.2, 0.5)):
        r = self.rng
        for i, who in enumerate(self.names()):
            self.rooms.new(r.uniform(*rt60))
            wet, ref = self.place(self.speech.talk(who, seconds), r.uniform(*distance), r.uniform(-32, -20))
            noise, snr = None, None
            if make:
                snr = snrs[i % len(snrs)]
                noise = make(len(ref))
                if condition in ("music", "game"):
                    noise = loudspeaker(noise, r)
                if condition not in ("fan", "home", "people"):
                    h = self.rooms.response(r.uniform(0.3, 1.2))
                    noise = fftconvolve(noise, h)[: len(ref)].astype(np.float32)
                noise = set_level(noise, active_level(ref) - snr)
            self.write(condition, ref, noise, None, {"speaker": who, "snr": snr}, reverb=wet)

    def clean(self):
        for who in self.names("en"):
            x = set_level(self.speech.talk(who, 10), self.rng.uniform(-32, -20))
            self.write("clean", x, None, None, {"speaker": who})
        for who in self.names("en"):
            for style in ("loud", "highpitch", "lowpitch", "fast"):
                if self.rng.random() < 0.5:
                    x = set_level(self.speech.style(who, style), self.rng.uniform(-32, -20))
                    self.write("style", x, None, None, {"speaker": who, "style": style})

    def turns(self, condition, noisy, speaker=False):
        """The user and somebody else take turns without overlap."""
        r = self.rng
        for who in self.names():
            other = self.partner(who)
            self.rooms.new(r.uniform(0.2, 0.5))
            n = 24 * SR
            mine, theirs = np.zeros(n, np.float32), np.zeros(n, np.float32)
            plan = []
            t = 0.5
            order = [(who, 5.0), (other, 5.0), (who, 5.0), (other, 5.0)]
            if r.random() < 0.5:
                order = order[1:] + order[:1]
            for name, length in order:
                x = self.speech.talk(name, length).copy()
                x[-SR // 50 :] *= np.linspace(1, 0, SR // 50)
                a = int(t * SR)
                (mine if name == who else theirs)[a : a + len(x)] = x
                plan.append(["target" if name == who else "other", t, t + length])
                t += length + r.uniform(0.4, 0.8)
            level = r.uniform(-30, -20)
            wet, ref = self.place(mine, r.uniform(0.2, 0.5), level)
            if speaker:
                theirs = loudspeaker(theirs, r)
            sir = r.choice([0, 5, 10, 15])
            far, _ = self.place(theirs, r.uniform(1.2, 3.0), level - sir)
            info = {"speaker": who, "other": other, "sir": int(sir), "plan": plan}
            noise = None
            if noisy:
                make = self.noises.pick([self.noises.fan, self.noises.keyboard, self.noises.game])
                info["noise"], info["snr"] = make.__name__, int(r.choice([5, 10, 15]))
                noise = set_level(make(n), level - info["snr"])
            self.write(condition, ref, noise, far, info, reverb=wet)

    def overlap(self, condition, noisy, speaker=False):
        """Both talk all the time."""
        r = self.rng
        for i, who in enumerate(self.names()):
            other = self.partner(who)
            self.rooms.new(r.uniform(0.2, 0.5))
            level = r.uniform(-30, -20)
            wet, ref = self.place(self.speech.talk(who, 12), r.uniform(0.2, 0.5), level)
            theirs = self.speech.talk(other, 12)
            if speaker:
                theirs = loudspeaker(theirs, r)
            sir = [0, 5, 10, 15][i % 4]
            far, _ = self.place(theirs, r.uniform(1.2, 3.0), level - sir)
            info = {"speaker": who, "other": other, "sir": sir}
            noise = None
            if noisy:
                make = self.noises.pick([self.noises.fan, self.noises.keyboard, self.noises.game])
                info["noise"], info["snr"] = make.__name__, int(r.choice([5, 10, 15]))
                noise = set_level(make(len(ref)), level - info["snr"])
            n = min(len(ref), len(far))
            self.write(condition, ref[:n], noise, far[:n], info, reverb=wet[:n])

    def near(self, condition, lengths):
        """Somebody sits right beside the user and does most of the talking. The
        lengths are those of the turns, the other person begins."""
        r = self.rng
        for who in self.names():
            other = self.partner(who)
            self.rooms.new(r.uniform(0.2, 0.5))
            n = int((sum(lengths) + len(lengths) * 0.75) * SR)
            mine, theirs = np.zeros(n, np.float32), np.zeros(n, np.float32)
            plan, t = [], 0.5
            for i, length in enumerate(lengths):
                name = who if i % 2 else other
                x = self.speech.talk(name, length).copy()
                x[-SR // 50 :] *= np.linspace(1, 0, SR // 50)
                a = int(t * SR)
                (mine if name == who else theirs)[a : a + len(x)] = x
                plan.append(["target" if name == who else "other", t, t + length])
                t += length + r.uniform(0.3, 0.7)
            level = r.uniform(-30, -20)
            wet, ref = self.place(mine, r.uniform(0.2, 0.5), level)
            sir = int(r.choice([0, 3, 6]))
            far, _ = self.place(theirs, r.uniform(0.5, 0.9), level - sir)
            self.write(condition, ref, None, far, {"speaker": who, "other": other, "sir": sir, "plan": plan}, reverb=wet)

    def excited(self):
        r = self.rng
        for who in self.names("en"):
            for _ in range(2):
                self.rooms.new(r.uniform(0.2, 0.4))
                x, styles = self.speech.excited(who, 5)
                h = self.rooms.response(r.uniform(0.1, 0.3))
                gain = 10 ** ((r.uniform(-34, -28) - active_level(x[: 4 * SR])) / 20)
                wet, ref = (fftconvolve(x, k)[: len(x)].astype(np.float32) * gain for k in (h, early(h)))
                self.write("excited", ref, None, None, {"speaker": who, "styles": styles}, reverb=wet)

    def build(self):
        z = self.noises
        self.clean()
        self.noisy("quiet", None, None)
        self.noisy("fan", z.fan, [0, 5, 10, 15])
        self.noisy("keyboard", z.keyboard, [-5, 0, 5, 10])
        self.noisy("music", z.song, [0, 5, 10])
        self.noisy("game", z.game, [0, 5, 10])
        self.noisy("home", z.home, [0, 5, 10])
        self.noisy("reverb", None, None, rt60=(0.5, 0.9), distance=(0.8, 1.6))
        self.turns("turns", False)
        self.turns("turns_speaker", False, speaker=True)
        self.turns("turns_noisy", True)
        self.overlap("overlap", False)
        self.overlap("overlap_noisy", True)
        self.near("near", [9, 4, 6, 4])
        self.excited()
        self.near("long", [8, 3, 5, 5, 6, 2, 8, 4, 5, 4, 7, 3])


def main():
    p = argparse.ArgumentParser()
    p.add_argument("data")
    p.add_argument("out")
    p.add_argument("--split", choices=["tune", "test"], required=True)
    p.add_argument("--seed", type=int, default=20)
    a = p.parse_args()
    b = Builder(a.data, a.out, a.split, a.seed)
    print({s: (i["lang"], i["sex"]) for s, i in b.speech.speakers.items()})
    b.build()
    print(b.count, "scenes")


if __name__ == "__main__":
    main()
