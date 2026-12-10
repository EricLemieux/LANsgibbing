# Synthesises the game's sound effects into client/sounds/NAME.ogg. Run with `just sounds [NAME...]`;
# with no names it writes them all. Needs numpy, scipy and ffmpeg (with libvorbis).
#
# Every sound is built from a few base effects: a burst of noise (an attack, a decay, and a band
# to keep), a thud (a low burst), a click, a plain tone for signals, and a train of pulses for
# engines. A sound is two or three of those, one after another. Nothing rings: a pitched layer
# in an effect comes across as a ding, so only the signals (countdown, flags, round, score) are
# tones.
#
# A sound with takes is written as NAME_1.ogg, NAME_2.ogg, ... and the client picks one at random
# each time, so a burst of fire doesn't repeat itself. Gunshots and explosions also have a NAME_far
# version, which the client plays instead past a distance: duller and longer. Loops (engines,
# wind) are cross-faded end into start so they repeat without a seam.
#
# Each sound seeds its own random generator from its name, and ffmpeg runs bit-exact, so a rebuild
# writes the same bytes and git only shows the sounds whose recipe changed.
import subprocess, sys, zlib
from pathlib import Path
import numpy as np
from scipy import signal

RATE = 44100
OUT = Path(__file__).resolve().parent.parent / "sounds"
# Vorbis quality, -1 to 10.
QUALITY = 6


def n(sec):
    return int(round(sec * RATE))


def t(sec):
    return np.arange(n(sec)) / RATE


def band(x, lo=None, hi=None):
    # Keeps what's between `lo` and `hi` Hz; either can be left open.
    if lo and hi:
        sos = signal.butter(2, [lo, min(hi, RATE * 0.45)], "bandpass", fs=RATE, output="sos")
    elif lo:
        sos = signal.butter(2, lo, "highpass", fs=RATE, output="sos")
    elif hi:
        sos = signal.butter(2, min(hi, RATE * 0.45), "lowpass", fs=RATE, output="sos")
    else:
        return x
    return signal.sosfilt(sos, x)


def norm(x):
    m = np.max(np.abs(x))
    return x / m if m > 0 else x


def mix(*parts):
    # Sums (start, samples) or (start, samples, gain) into one buffer, long enough for all of them.
    out = np.zeros(max(n(p[0]) + len(p[1]) for p in parts))
    for p in parts:
        i = n(p[0])
        out[i:i + len(p[1])] += p[1] * (p[2] if len(p) > 2 else 1.0)
    return out


# The base effects.

def burst(rng, decay, lo=None, hi=None, attack=0.0005):
    # Noise that rises over `attack` and dies with time constant `decay`, kept between `lo` and `hi`.
    sec = attack + decay * 7
    x = t(sec)
    shape = np.clip(x / attack, 0, 1) * np.exp(-np.maximum(x - attack, 0) / decay)
    return norm(band(rng.standard_normal(len(x)), lo, hi) * shape)


def thud(rng, decay, hi=200):
    return burst(rng, decay, hi=hi, attack=0.001)


def click(rng):
    return burst(rng, 0.001, lo=2000, attack=0.0001)


def tone(freq, sec):
    # A plain sine with soft ends. Only for signals.
    x = t(sec)
    return np.sin(2 * np.pi * freq * x) * np.clip(x / 0.005, 0, 1) * np.clip((sec - x) / 0.03, 0, 1)


def loud(x, drive=2.0):
    # Rounds the peaks off so the rest comes up: louder for the same peak.
    return np.tanh(norm(x) * drive)


# Guns: the blast (all of the noise, gone at once), the body (the noise under `body` Hz, a little
# longer) and the thud, then the action's click. Far off, only a dull, longer version reaches.

GUNS = {
    #           blast   body Hz  body s  thud s
    "pistol": (0.004, 2500, 0.015, 0.03),
    "rifle": (0.005, 2000, 0.02, 0.04),
    "sniper": (0.008, 1500, 0.04, 0.08),
    "shotgun": (0.008, 1200, 0.045, 0.09),
}


def gunshot(rng, name):
    blast, body_hz, body, low = GUNS[name]
    shot = loud(mix((0, burst(rng, blast)), (0, burst(rng, body, hi=body_hz), 0.8), (0, thud(rng, low), 0.9)), 3)
    parts = [(0, shot), (0.01, click(rng), 0.1)]
    if name == "sniper":
        parts += bolt(rng, 0.55)
    elif name == "shotgun":
        parts += pump(rng, 0.33)
    return mix(*parts)


def gunshot_far(rng, name):
    _, _, body, low = GUNS[name]
    return mix((0, burst(rng, body * 4, hi=800, attack=0.003)), (0, thud(rng, low * 3, 120), 0.8))


def knock(rng, hz, gain=1.0):
    # A hard part seating: a click and a short knock of noise around `hz`.
    return mix((0, click(rng), 0.5), (0, burst(rng, 0.008, hz * 0.5, hz * 1.5))) * gain


def slide(rng, sec, gain=1.0):
    # Something sliding: noise that swells and fades.
    return burst(rng, sec / 4, 1500, 5000, attack=sec / 2) * gain


def bolt(rng, at):
    return [(at, knock(rng, 2400), 0.2), (at + 0.1, slide(rng, 0.07), 0.1), (at + 0.17, knock(rng, 1700), 0.3),
            (at + 0.3, knock(rng, 2000), 0.3)]


def pump(rng, at):
    return [(at, slide(rng, 0.08), 0.15), (at + 0.08, knock(rng, 1500), 0.35), (at + 0.2, knock(rng, 1200), 0.4)]


def rocket(rng):
    # A thud and a rush of air that rises and fades as it leaves.
    return mix((0, thud(rng, 0.08), 1.2), (0, burst(rng, 0.01)), (0, burst(rng, 0.35, 300, 4000, attack=0.05), 0.8))


def rocket_far(rng):
    return mix((0, thud(rng, 0.15, 120)), (0, burst(rng, 0.4, 200, 800, attack=0.05), 0.6))


# Explosions: a crack, a long low rumble and the blast between.

def explosion(rng):
    return loud(mix((0, burst(rng, 0.01), 0.8), (0, burst(rng, 0.15, hi=2500)), (0, thud(rng, 0.5, 150), 1.2)))


def explosion_far(rng):
    return mix((0, burst(rng, 0.3, hi=500, attack=0.01)), (0, thud(rng, 0.8, 100), 1.2))


def explosion_big(rng):
    return loud(mix((0, burst(rng, 0.015), 0.8), (0, burst(rng, 0.25, hi=2000)), (0, thud(rng, 0.9, 120), 1.3),
                    (0.3, burst(rng, 0.1, hi=1500), 0.4)))


# Bullets going past and landing.

def flyby(rng):
    return mix((0, click(rng)), (0, burst(rng, 0.06, 1000, 6000, attack=0.02), 0.5))


def impact(rng):
    return mix((0, click(rng), 0.6), (0, burst(rng, 0.02, 800, 6000)), (0, thud(rng, 0.015, 400), 0.6))


def impact_body(rng):
    return mix((0, thud(rng, 0.025, 350)), (0, burst(rng, 0.004, 800, 3000), 0.3))


# Footsteps: heel, then toe, and a scuff.

def footstep(rng):
    return mix((0, thud(rng, 0.02, 700)), (rng.uniform(0.055, 0.085), thud(rng, 0.015, 700), 0.5),
               (0.01, burst(rng, 0.03, 1500, 6000, attack=0.01), 0.1))


def land(rng):
    return mix((0, thud(rng, 0.04, 500)), (0.012, thud(rng, 0.03, 700), 0.8), (0.01, burst(rng, 0.05, hi=2500, attack=0.02), 0.15))


# Handling the gun: clicks, knocks and slides.

def reload(rng):
    return mix((0, knock(rng, 3500), 0.5), (0.04, slide(rng, 0.12), 0.3), (0.16, knock(rng, 900)))


def reload_done(rng):
    return mix((0, slide(rng, 0.05), 0.25), (0.05, knock(rng, 1300)), (0.14, knock(rng, 1100), 0.5),
               (0.28, slide(rng, 0.06), 0.2), (0.32, knock(rng, 2200), 0.5), (0.42, knock(rng, 1700)))


def throw(rng):
    return mix((0, click(rng), 0.6), (0.12, click(rng), 0.5), (0.15, burst(rng, 0.06, 300, 3000, attack=0.08), 0.5))


def pickup(rng):
    return mix((0, burst(rng, 0.05, hi=2000, attack=0.03), 0.3), (0.07, knock(rng, 1600)), (0.14, knock(rng, 2800), 0.4))


# What happens to us.

def hurt(rng):
    return loud(mix((0, thud(rng, 0.05, 300)), (0, burst(rng, 0.02, 300, 2000), 0.3)))


def death(rng):
    return mix((0, hurt(rng)), (0, thud(rng, 0.4, 120), 0.8))


def heal(rng):
    return burst(rng, 0.2, 300, 3000, attack=0.3)


# Signals: plain tones.

def beep(rng):
    return tone(1000, 0.12)


def notes(*steps):
    # (Hz, seconds) one after another.
    parts, at = [], 0.0
    for freq, sec in steps:
        parts.append((at, tone(freq, sec)))
        at += sec
    return mix(*parts)


def go(rng):
    return notes((880, 0.12), (1320, 0.35))


def round_end(rng):
    return notes((880, 0.2), (660, 0.2), (440, 0.6))


def score_good(rng):
    return notes((523, 0.12), (659, 0.12), (784, 0.12), (1047, 0.5))


def score_bad(rng):
    return notes((392, 0.2), (330, 0.2), (262, 0.6))


def flag_taken(rng):
    return notes(*[(880, 0.15), (660, 0.15)] * 3)


def flag_dropped(rng):
    return notes((880, 0.15), (587, 0.3))


def flag_returned(rng):
    return notes((587, 0.15), (880, 0.3))


def turkey(rng):
    # A gobble: a buzzy voice whose pitch wobbles fast.
    sec = 0.8
    x = t(sec)
    pitch = 300 + 120 * np.sin(2 * np.pi * 14 * x) * np.exp(-x / 0.5) + 80 * (1 - x / sec)
    voice = band(np.sign(np.sin(2 * np.pi * np.cumsum(pitch) / RATE)), 500, 2600)
    gates = band((np.sin(2 * np.pi * 14 * x) > -0.4).astype(float), hi=200)
    return voice * gates * np.clip(x / 0.02, 0, 1) * np.clip((sec - x) / 0.15, 0, 1)


# Loops, LOOP seconds long. The client turns their pitch up with speed.

LOOP = 2.0
LOOP_FADE = 0.3


def seamless(x):
    # Cross-fades the last LOOP_FADE into the start, so the sound runs on from its end into its start.
    f = n(LOOP_FADE)
    body = x[:len(x) - f].copy()
    w = np.linspace(0, 1, f)
    body[:f] = x[:f] * w + x[len(x) - f:] * (1 - w)
    return body


def pulses(rng, rate, hi, jitter=0.03):
    # An engine: a click of noise `rate` times a second, a little uneven, kept under `hi` Hz.
    sec = LOOP + LOOP_FADE
    out = np.zeros(n(sec))
    at = 0.0
    while at < sec:
        p = burst(rng, 0.004) * rng.uniform(0.8, 1.2)
        i = n(at)
        out[i:i + len(p)] += p[:len(out) - i]
        at += (1 + rng.normal(0, jitter)) / rate
    return norm(band(out, hi=hi))


def rumble(rng, hi):
    return norm(band(rng.standard_normal(n(LOOP + LOOP_FADE)), hi=hi))


def engine_car(rng):
    return seamless(loud(pulses(rng, 45, 600) + rumble(rng, 150) * 0.3))


def engine_tank(rng):
    return seamless(loud(pulses(rng, 30, 400, 0.05) + rumble(rng, 120) * 0.4))


def tracks_tank(rng):
    # Track links knocking over the sprockets.
    return seamless(loud(pulses(rng, 10, 1500, 0.1) + rumble(rng, 120) * 0.5, 1.5))


def engine_plane(rng):
    return seamless(loud(pulses(rng, 70, 900, 0.05) + rumble(rng, 300) * 0.3, 1.5))


def wind(rng):
    return seamless(rumble(rng, 900))


# Every sound: name -> (recipe, takes). A recipe takes a random generator and returns samples.

SOUNDS = {
    **{g: (lambda rng, g=g: gunshot(rng, g), {"pistol": 3, "rifle": 4}.get(g, 2)) for g in GUNS},
    **{f"{g}_far": (lambda rng, g=g: gunshot_far(rng, g), 2) for g in GUNS},
    "rocket": (rocket, 2), "rocket_far": (rocket_far, 1),
    "explosion": (explosion, 3), "explosion_far": (explosion_far, 2), "explosion_big": (explosion_big, 2),
    "flyby": (flyby, 3), "impact": (impact, 4), "impact_body": (impact_body, 3),
    "footstep": (footstep, 6), "land": (land, 2),
    "reload": (reload, 1), "reload_done": (reload_done, 1), "throw": (throw, 1), "pickup": (pickup, 1),
    "hurt": (hurt, 2), "death": (death, 1), "heal": (heal, 1),
    "beep": (beep, 1), "go": (go, 1), "round_end": (round_end, 1), "score_good": (score_good, 1), "score_bad": (score_bad, 1),
    "flag_taken": (flag_taken, 1), "flag_dropped": (flag_dropped, 1), "flag_returned": (flag_returned, 1), "turkey": (turkey, 1),
    "engine_car": (engine_car, 1), "engine_tank": (engine_tank, 1), "tracks_tank": (tracks_tank, 1),
    "engine_plane": (engine_plane, 1), "wind": (wind, 1),
}
LOOPS = {"engine_car", "engine_tank", "tracks_tank", "engine_plane", "wind"}


def finish(x, looped):
    # Removes rumble below hearing, then scales to just under full. A one-shot also loses its
    # silent end and fades out over its last 20 ms.
    if looped:
        # Filtered as a circle, so the end still runs into the start.
        spectrum = np.fft.rfft(x)
        spectrum[np.fft.rfftfreq(len(x), 1 / RATE) < 25] = 0
        x = np.fft.irfft(spectrum, len(x))
    else:
        x = band(x, lo=25)
        quiet = np.nonzero(np.abs(x) > np.max(np.abs(x)) * 10 ** (-50 / 20))[0]
        x = x[:quiet[-1] + n(0.02)] if len(quiet) else x
        f = min(n(0.02), len(x))
        x[-f:] *= np.linspace(1, 0, f)
    return norm(x) * 0.95


def write(path, samples):
    pcm = (np.clip(samples, -1, 1) * 32767).astype("<i2").tobytes()
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(RATE), "-ac", "1", "-i", "-",
                    "-c:a", "libvorbis", "-q:a", str(QUALITY), "-fflags", "+bitexact", "-flags:a", "+bitexact",
                    "-map_metadata", "-1", str(path)], input=pcm, check=True)
    # Godot's importer would turn the file into its own resource; the client reads it raw.
    imp = path.with_name(path.name + ".import")
    if not imp.exists():
        imp.write_text('[remap]\n\nimporter="keep"\n')


def main():
    names = sys.argv[1:] or list(SOUNDS)
    unknown = [s for s in names if s not in SOUNDS]
    if unknown:
        sys.exit(f"no such sound: {', '.join(unknown)} (have: {', '.join(SOUNDS)})")
    OUT.mkdir(exist_ok=True)
    for name in names:
        recipe, count = SOUNDS[name]
        rng = np.random.default_rng(zlib.crc32(name.encode()))
        # Drops takes this recipe no longer makes, and the other naming.
        for old in OUT.glob(f"{name}*.ogg"):
            if old.stem == name or (old.stem[len(name):].lstrip("_").isdigit() and old.stem[len(name)] == "_"):
                old.unlink()
                old.with_name(old.name + ".import").unlink(missing_ok=True)
        for k in range(1, count + 1):
            path = OUT / (f"{name}.ogg" if count == 1 else f"{name}_{k}.ogg")
            write(path, finish(recipe(rng), name in LOOPS))
            print(f"client/sounds/{path.name}")


if __name__ == "__main__":
    main()
