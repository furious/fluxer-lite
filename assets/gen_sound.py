"""Generates assets/message.wav: two short, soft notes, like a marimba."""
import array
import math
import pathlib
import wave

RATE = 22050
LENGTH = 0.75
# (start in seconds, frequency, volume): G and C, a fourth above.
NOTES = [(0.0, 783.99, 0.8), (0.11, 1046.5, 1.0)]
# (frequency multiple, volume, decay speed)
PARTIALS = [(1, 1.0, 8), (2, 0.18, 14), (4, 0.10, 30)]
PEAK = 0.35


def sample(t):
    total = 0.0
    for start, freq, volume in NOTES:
        u = t - start
        if u >= 0:
            attack = min(u / 0.006, 1.0)
            tone = sum(a * math.exp(-d * u) * math.sin(2 * math.pi * freq * m * u) for m, a, d in PARTIALS)
            total += volume * attack * tone
    # Ends in silence, without a click.
    return total * min((LENGTH - t) / 0.15, 1.0)


data = [sample(i / RATE) for i in range(int(RATE * LENGTH))]
scale = PEAK * 32767 / max(map(abs, data))
with wave.open(str(pathlib.Path(__file__).with_name("message.wav")), "wb") as out:
    out.setnchannels(1)
    out.setsampwidth(2)
    out.setframerate(RATE)
    out.writeframes(array.array("h", (round(v * scale) for v in data)).tobytes())
