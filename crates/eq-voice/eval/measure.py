"""Scores processed scenes against the known clean voice.

    python -I measure.py SCENES NAME=DIR [NAME=DIR ...] [--json FILE] [--only fan,turns]

DIR holds one wav per scene, aligned with the scene's mix.wav. `NAME=-` scores
the unprocessed microphone signal. Everything below 80 Hz is ignored: it holds
rumble but no voice, and removing it is not an error.

    pesq   PESQ wide band, 1 to 4.6
    sisdr  SI-SDR in dB
    estoi  extended STOI, 0 to 1
    supp   how much quieter time-frequency cells that belong to noise or to the
           other talker became, in dB
    loss   level change of cells that belong to the user, in dB (0 is ideal)
    air    the same above 8 kHz
    rest   level of the output while the user is silent, in dB full scale
    leak   how much quieter the other talker is while talking alone, in dB
    heard  share of the other talker's speech that stays audible: less than 20 dB
           down
    cut    share of the user's speech that is more than 10 dB too quiet
    onset  time until the user is heard after somebody else has spoken, in ms.
           2000 for a turn that is never heard
"""

import argparse
import collections
import glob
import json
import os
from multiprocessing import Pool

import numpy as np
import soundfile as sf
import soxr
from pesq import NoUtterancesError, pesq
from pystoi import stoi
from scipy.signal import butter, sosfiltfilt

SR = 48_000
FRAME = 960
UNHEARD = 2000.0
RUMBLE = butter(4, 80, "highpass", fs=SR, output="sos")


def db(x):
    return 10 * np.log10(np.asarray(x) + 1e-12)


def level(x):
    f = x[: len(x) // FRAME * FRAME].reshape(-1, FRAME)
    return db((f**2).mean(1))


def si_sdr(ref, est):
    ref, est = ref - ref.mean(), est - est.mean()
    s = (est @ ref) / (ref @ ref) * ref
    return float(db((s @ s) / ((est - s) @ (est - s) + 1e-12)))


def spectrum(x, n=1024):
    w = np.hanning(n)
    i = np.arange(0, len(x) - n, n // 2)[:, None] + np.arange(n)
    return np.abs(np.fft.rfft(x[i] * w)) ** 2


def read(path, n=None):
    if not os.path.exists(path):
        return np.zeros(n, np.float32)
    x = sosfiltfilt(RUMBLE, sf.read(path, dtype="float64")[0]).astype(np.float32)
    return x if n is None else np.pad(x, (0, max(0, n - len(x))))[:n]


def score(job):
    scene, out = job
    info = json.load(open(f"{scene}/scene.json"))
    mix = read(f"{scene}/mix.wav")
    n = len(mix)
    target = read(f"{scene}/target.wav")
    other = read(f"{scene}/other.wav", n)
    y = mix if out is None else read(out, n)
    r = {}

    a, b = (soxr.resample(v, SR, 16_000) for v in (target, y))
    try:
        r["pesq"] = pesq(16_000, a, b, "wb")
    except NoUtterancesError:
        pass
    r["sisdr"] = si_sdr(target, y)
    r["estoi"] = stoi(a, b, 16_000, extended=True)

    t, yy, xx = spectrum(target), spectrum(y), spectrum(mix)
    rest = spectrum(mix - target)
    floor = 1e-9 * t.max() + 1e-7
    mine = (t > 10 * rest) & (t > floor)
    theirs = (rest > 10 * t) & (rest > floor)
    if theirs.any():
        r["supp"] = float(db(xx[theirs].sum()) - db(yy[theirs].sum()))
    r["loss"] = float(db(yy[mine].sum()) - db(t[mine].sum()))
    air = mine.copy()
    air[:, : int(8000 / SR * 1024)] = False
    if air.any():
        r["air"] = float(db(yy[air].sum()) - db(t[air].sum()))

    lt, ly, lx, lo = (level(v) for v in (target, y, mix, other))
    speaking = lt > np.percentile(lt, 95) - 18
    silent = lt < np.percentile(lt, 95) - 40
    if silent.sum() > 5:
        r["rest"] = float(np.mean(np.maximum(ly[silent], -100)))
    r["cut"] = float(np.mean(ly[speaking] < lt[speaking] - 10))

    if "plan" in info:
        alone, onsets, unheard = np.zeros(len(lt), bool), [], 0
        for who, start, end in info["plan"]:
            i, j = int(start * SR / FRAME), int(end * SR / FRAME)
            if who == "other":
                alone[i:j] = True
            else:
                on = i + np.flatnonzero(speaking[i:j])
                # The level has to be right for 3 frames in a row.
                ok = ly[on] > lt[on] - 6
                run = np.flatnonzero(ok[:-2] & ok[1:-1] & ok[2:])
                if start > 1 and len(on):
                    if len(run):
                        onsets.append((on[run[0]] - on[0]) * FRAME / SR * 1000)
                    else:
                        unheard += 1
        loud = alone & (lo > np.percentile(lo[alone], 95) - 25)
        r["leak"] = float(db((10 ** (lx[loud] / 10)).mean()) - db((10 ** (ly[loud] / 10)).mean()))
        r["heard"] = float(np.mean(ly[loud] > lx[loud] - 20))
        onsets += [UNHEARD] * unheard
        if onsets:
            r["onset"] = float(np.mean(onsets))
    r["condition"] = info["condition"]
    r["scene"] = os.path.basename(scene)
    r["info"] = {k: v for k, v in info.items() if k not in ("plan", "condition")}
    return r


ORDER = "clean style excited quiet reverb fan home keyboard music game turns turns_speaker turns_noisy near long overlap overlap_noisy".split()
SHOWN = {
    "denoise": ["pesq", "sisdr", "estoi", "supp", "loss", "air", "rest", "cut"],
    "lock": ["pesq", "sisdr", "estoi", "supp", "loss", "leak", "heard", "cut", "onset"],
}


def table(results):
    """Mean per condition, one row per system."""
    for condition in ORDER:
        columns = SHOWN["lock" if condition.startswith(("turns", "near", "long", "overlap")) else "denoise"]
        rows = [(name, [r for r in rs if r["condition"] == condition]) for name, rs in results.items()]
        if not any(rs for _, rs in rows):
            continue
        print(f"\n{condition:<18}" + "".join(f"{c:>8}" for c in columns))
        for name, rs in rows:
            cells = []
            for c in columns:
                v = [r[c] for r in rs if c in r]
                if not v:
                    cells.append(f"{'':>8}")
                elif c in ("cut", "heard"):
                    cells.append(f"{100 * np.mean(v):>7.1f}%")
                else:
                    cells.append(f"{np.mean(v):>8.{3 if c == 'estoi' else 2 if c == 'pesq' else 1}f}")
            print(f"  {name:<16}" + "".join(cells))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("scenes")
    p.add_argument("systems", nargs="+")
    p.add_argument("--json")
    p.add_argument("--only")
    p.add_argument("--jobs", type=int, default=12)
    a = p.parse_args()
    results = collections.OrderedDict()
    if a.json and os.path.exists(a.json):
        results.update(json.load(open(a.json)))
    scenes = sorted(os.path.dirname(f) for f in glob.glob(f"{a.scenes}/*/scene.json"))
    if a.only:
        scenes = [s for s in scenes if os.path.basename(s).rsplit("_", 1)[0] in a.only.split(",")]
    with Pool(a.jobs) as pool:
        for system in a.systems:
            name, path = system.split("=", 1)
            jobs = [(s, None if path == "-" else f"{path}/{os.path.basename(s)}.wav") for s in scenes]
            missing = [j[1] for j in jobs if j[1] and not os.path.exists(j[1])]
            if missing:
                p.error(f"{name} lacks {len(missing)} of {len(jobs)} scenes, such as {missing[0]}")
            results[name] = pool.map(score, jobs, chunksize=2)
    if a.json:
        json.dump(results, open(a.json, "w"))
    table(results)


if __name__ == "__main__":
    main()
