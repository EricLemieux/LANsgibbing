# Synthesises the game's sound effects into client/sounds/NAME.wav (16-bit mono, RATE Hz).
# Run with `just sounds [NAME...]`; with no names it writes them all. Each sound has its own
# seeded random generator, so a rebuild writes the same bytes and only a changed recipe shows
# up in git. Needs numpy.
import sys, wave, zlib
from pathlib import Path
import numpy as np

RATE = 44100
OUT = Path(__file__).resolve().parent.parent / "sounds"


def t(seconds):
    return np.arange(int(seconds * RATE)) / RATE


def noise(rng, seconds):
    return rng.uniform(-1, 1, int(seconds * RATE))


def decay(seconds, tau, attack=0.002):
    # Exponential fall with time constant `tau`, after a short linear rise so it doesn't click.
    x = t(seconds)
    return np.minimum(x / attack, 1) * np.exp(-x / tau)


def lowpass(x, cutoff):
    # One-pole lowpass; `cutoff` in Hz, a number or an array as long as x (a sweeping filter).
    c = np.broadcast_to(np.asarray(cutoff, float), x.shape)
    a = 1 - np.exp(-2 * np.pi * c / RATE)
    y = np.empty_like(x)
    acc = 0.0
    for i in range(len(x)):
        acc += a[i] * (x[i] - acc)
        y[i] = acc
    return y


def highpass(x, cutoff):
    return x - lowpass(x, cutoff)


def bandpass(x, low, high):
    return lowpass(highpass(x, low), high)


def sweep(f0, f1, seconds, curve=1.0):
    # A sine whose pitch glides from f0 to f1 Hz; curve > 1 drops fast then settles.
    x = t(seconds) / seconds
    f = f1 + (f0 - f1) * (1 - x) ** curve
    return np.sin(2 * np.pi * np.cumsum(f) / RATE)


def tone(freq, seconds, shape="sine"):
    x = t(seconds)
    phase = freq * x % 1
    if shape == "square":
        return np.sign(np.sin(2 * np.pi * freq * x)) * 0.6
    if shape == "saw":
        return 2 * phase - 1
    if shape == "triangle":
        return 4 * np.abs(phase - 0.5) - 1
    return np.sin(2 * np.pi * freq * x)


def note(freq, seconds, shape="triangle", tau=None, attack=0.005):
    # A tone with a soft attack and a release that ends at zero.
    env = decay(seconds, tau if tau else seconds / 3, attack)
    fade = min(int(0.02 * RATE), len(env))
    env[-fade:] *= np.linspace(1, 0, fade)
    return tone(freq, seconds, shape) * env


def mix(length, *parts):
    # Sums (start seconds, samples) pairs into one buffer `length` seconds long.
    out = np.zeros(int(length * RATE))
    for start, x in parts:
        i = int(start * RATE)
        n = min(len(x), len(out) - i)
        out[i:i + n] += x[:n]
    return out


def echo(x, delay, gain, count, cutoff=3000):
    # Repeats that come back quieter and duller, like a shot off far walls.
    out = np.concatenate([x, np.zeros(int(delay * count * RATE))])
    tap = x
    for k in range(1, count + 1):
        tap = lowpass(tap, cutoff) * gain
        i = int(delay * k * RATE)
        out[i:i + len(tap)] += tap
    return out


def finish(x, peak=0.9):
    # Removes DC, fades the last 10 ms and scales to `peak`.
    x = x - np.mean(x)
    fade = min(int(0.01 * RATE), len(x))
    x[-fade:] *= np.linspace(1, 0, fade)
    return x / np.max(np.abs(x)) * peak


# Guns. Each is a crack (bright noise), a body (band-limited noise) and a thump (a falling sine).

def gunshot(rng, length, crack, body_band, body_tau, thump_hz, thump_tau, tail_tau, tail_cut):
    n = noise(rng, length)
    return (highpass(n, 3000) * decay(length, crack) * 0.8
            + bandpass(n, *body_band) * decay(length, body_tau) * 1.6
            + sweep(thump_hz, thump_hz / 3, length, 3) * decay(length, thump_tau) * 0.9
            + lowpass(noise(rng, length), tail_cut) * decay(length, tail_tau, 0.01) * 0.5)


def pistol(rng):
    return finish(echo(gunshot(rng, 0.35, 0.008, (500, 4000), 0.03, 220, 0.04, 0.09, 1500), 0.11, 0.25, 2))


def rifle(rng):
    # Fires every 7 ticks (0.11 s), so the body is short to keep a burst from smearing.
    return finish(gunshot(rng, 0.28, 0.006, (700, 5000), 0.025, 180, 0.03, 0.06, 2200))


def sniper(rng):
    shot = gunshot(rng, 0.9, 0.012, (300, 3500), 0.07, 120, 0.12, 0.3, 900)
    return finish(echo(shot, 0.23, 0.35, 3, 1200))


def shotgun(rng):
    shot = gunshot(rng, 0.6, 0.01, (150, 2500), 0.08, 90, 0.1, 0.2, 800)
    # The pump: back then forward, before the next shell (40 ticks, 0.62 s).
    return finish(mix(0.9, (0, shot), (0.38, clack(rng, 2200, 0.02) * 0.25), (0.5, clack(rng, 1600, 0.025) * 0.3)))


def clack(rng, centre, tau):
    # A short knock of metal on metal.
    n = noise(rng, tau * 6)
    return (bandpass(n, centre * 0.6, centre * 1.6) * decay(tau * 6, tau, 0.0005)
            + note(centre * 0.37, tau * 6, "sine", tau) * 0.5)


def reload(rng):
    # The magazine out.
    return finish(mix(0.4, (0, clack(rng, 1800, 0.015)), (0.12, clack(rng, 900, 0.03) * 0.7)), 0.6)


def reload_done(rng):
    # The magazine in, then the bolt.
    return finish(mix(0.45, (0, clack(rng, 1200, 0.02)), (0.16, clack(rng, 2600, 0.012) * 0.8),
                      (0.22, clack(rng, 1500, 0.02) * 0.9)), 0.6)


def throw(rng):
    # The pin, then a swish.
    length = 0.4
    swish = bandpass(noise(rng, length), 400, np.linspace(800, 3000, int(length * RATE)))
    env = np.sin(np.pi * np.clip(t(length) / length, 0, 1)) ** 2
    return finish(mix(0.5, (0, clack(rng, 3500, 0.006) * 0.6), (0.08, swish * env)), 0.5)


def rocket(rng):
    # A thump and a hiss that rises as the motor lights, then fades as it leaves.
    length = 1.2
    x = t(length)
    hiss = bandpass(noise(rng, length), 300, 600 + 3000 * np.minimum(x / 0.15, 1))
    env = np.minimum(x / 0.04, 1) * np.exp(-x / 0.45)
    thump = sweep(160, 50, length, 2) * decay(length, 0.08)
    return finish(hiss * env * 1.4 + thump + highpass(noise(rng, length), 2500) * decay(length, 0.01) * 0.5)


# Explosions: a crack, a boom, and rumble whose filter closes as it dies down.

def blast(rng, length, boom_hz, rumble_tau, cut_from, cut_to):
    x = t(length)
    cut = cut_to + (cut_from - cut_to) * np.exp(-x / (rumble_tau * 0.5))
    rumble = lowpass(lowpass(noise(rng, length), cut), cut) * decay(length, rumble_tau, 0.005) * 3
    boom = sweep(boom_hz, boom_hz / 4, length, 2) * decay(length, rumble_tau * 0.5, 0.003) * 1.2
    crack = highpass(noise(rng, length), 1500) * decay(length, 0.02) * 0.7
    return rumble + boom + crack


def debris(rng, length, count):
    # Bits landing: short knocks scattered over the tail.
    out = np.zeros(int(length * RATE))
    for _ in range(count):
        start = rng.uniform(0.15, length * 0.7)
        knock = clack(rng, rng.uniform(600, 2500), rng.uniform(0.005, 0.015))
        i = int(start * RATE)
        n = min(len(knock), len(out) - i)
        out[i:i + n] += knock[:n] * rng.uniform(0.05, 0.2) * np.exp(-start / length * 2)
    return out


def explosion(rng):
    return finish(blast(rng, 1.8, 120, 0.35, 4000, 150))


def explosion_big(rng):
    length = 3.2
    return finish(blast(rng, length, 80, 0.7, 3000, 90) + debris(rng, length, 30)
                  + mix(length, (0.06, blast(rng, 2.0, 60, 0.4, 1500, 80) * 0.5)))


# The player's own hits and hurts, played without position.

def hit(rng):
    return finish(note(1700, 0.06, "sine", 0.015, 0.001) + note(3400, 0.06, "sine", 0.01, 0.001) * 0.3, 0.5)


def headshot(rng):
    ring = sum(note(f, 0.35, "sine", 0.08 / k, 0.001) / k for k, f in enumerate([2400, 3610, 5280], 1))
    return finish(mix(0.35, (0, ring), (0, hit(rng) * 0.6)), 0.55)


def kill(rng):
    return finish(mix(0.4, (0, note(1320, 0.12, "triangle", 0.05)), (0.08, note(1980, 0.3, "triangle", 0.1))), 0.55)


def hurt(rng):
    length = 0.3
    thud = sweep(110, 50, length, 2) * decay(length, 0.06)
    grit = bandpass(noise(rng, length), 200, 1200) * decay(length, 0.04)
    return finish(thud + grit * 0.6, 0.7)


def death(rng):
    length = 1.2
    fall = sweep(300, 60, length, 1.5) * decay(length, 0.4, 0.01)
    return finish(fall + mix(length, (0, hurt(rng))) * 0.8, 0.7)


def heal(rng):
    notes = [784, 988, 1175, 1568]
    return finish(mix(0.6, *[(i * 0.06, note(f, 0.3, "sine", 0.1)) for i, f in enumerate(notes)]), 0.45)


def pickup(rng):
    return finish(mix(0.3, (0, clack(rng, 2000, 0.01)), (0.05, note(1100, 0.2, "triangle", 0.06) * 0.5)), 0.5)


# Announcements for the whole map: the round and the objectives.

def chord(freqs, seconds, shape="saw", tau=None, cutoff=2500):
    return lowpass(sum(note(f, seconds, shape, tau, 0.02) for f in freqs), cutoff)


def beep(rng):
    return finish(note(880, 0.15, "square", 0.08, 0.003), 0.4)


def go(rng):
    return finish(lowpass(note(1320, 0.5, "square", 0.25, 0.003) + note(660, 0.5, "square", 0.25, 0.003), 4000), 0.5)


def round_end(rng):
    # A horn: a held chord with a little vibrato.
    length = 1.8
    x = t(length)
    wobble = 1 + 0.004 * np.sin(2 * np.pi * 5 * x)
    horn = sum(np.sin(2 * np.pi * np.cumsum(f * wobble) / RATE) * k for f, k in [(220, 1), (277, 0.7), (330, 0.7), (440, 0.4)])
    env = np.minimum(x / 0.08, 1) * np.minimum((length - x) / 0.5, 1)
    return finish(lowpass(np.tanh(horn * 1.5) * env, 2000), 0.6)


def fanfare(notes, step, last):
    # Notes `step` apart, the last held for `last` seconds.
    parts = [(i * step, chord([f, f * 1.5], step * 1.3, "saw", step, 3000)) for i, f in enumerate(notes[:-1])]
    parts.append(((len(notes) - 1) * step, chord([notes[-1], notes[-1] * 1.25, notes[-1] * 1.5], last, "saw", last / 2, 3000)))
    return mix((len(notes) - 1) * step + last, *parts)


def score_good(rng):
    return finish(fanfare([523, 659, 784, 1047], 0.11, 0.9), 0.6)


def score_bad(rng):
    return finish(fanfare([392, 370, 311], 0.18, 0.9), 0.6)


def flag_taken(rng):
    # Two tones back and forth, like an alarm.
    return finish(mix(1.0, *[(i * 0.16, note(880 if i % 2 == 0 else 660, 0.16, "square", 0.1, 0.003)) for i in range(6)]), 0.45)


def flag_dropped(rng):
    return finish(mix(0.5, (0, note(784, 0.2, "triangle", 0.08)), (0.15, note(523, 0.35, "triangle", 0.12))), 0.5)


def flag_returned(rng):
    return finish(mix(0.5, (0, note(523, 0.2, "triangle", 0.08)), (0.15, note(784, 0.35, "triangle", 0.12))), 0.5)


def turkey(rng):
    # A gobble: a buzzy voice whose pitch wobbles fast, through two formants.
    length = 0.8
    x = t(length)
    pitch = 300 + 120 * np.sin(2 * np.pi * 14 * x) * np.exp(-x / 0.5) + 80 * (1 - x / length)
    voice = np.sign(np.sin(2 * np.pi * np.cumsum(pitch) / RATE))
    shaped = bandpass(voice, 500, 900) + bandpass(voice, 1800, 2600) * 0.5
    gates = (np.sin(2 * np.pi * 14 * x) > -0.4).astype(float)
    env = lowpass(gates, 200) * np.minimum(x / 0.02, 1) * np.minimum((length - x) / 0.15, 1)
    return finish(shaped * env, 0.5)


SOUNDS = {f.__name__: f for f in [
    pistol, rifle, sniper, shotgun, reload, reload_done, throw, rocket, explosion, explosion_big,
    hit, headshot, kill, hurt, death, heal, pickup, beep, go, round_end, score_good, score_bad,
    flag_taken, flag_dropped, flag_returned, turkey,
]}


def write(name, samples):
    data = (np.clip(samples, -1, 1) * 32767).astype("<i2").tobytes()
    with wave.open(str(OUT / f"{name}.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(data)
    # Godot's importer would turn the file into its own resource; the client reads it raw.
    imp = OUT / f"{name}.wav.import"
    if not imp.exists():
        imp.write_text('[remap]\n\nimporter="keep"\n')


def main():
    names = sys.argv[1:] or list(SOUNDS)
    unknown = [n for n in names if n not in SOUNDS]
    if unknown:
        sys.exit(f"no such sound: {', '.join(unknown)} (have: {', '.join(SOUNDS)})")
    OUT.mkdir(exist_ok=True)
    for name in names:
        write(name, SOUNDS[name](np.random.default_rng(zlib.crc32(name.encode()))))
        print(f"client/sounds/{name}.wav")


if __name__ == "__main__":
    main()
