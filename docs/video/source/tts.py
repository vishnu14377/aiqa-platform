# Usage: python tts.py narration.json audio af_heart   (model files in $KOKORO_DIR, default ./voices)
import os, sys, json, soundfile as sf, numpy as np
from kokoro_onnx import Kokoro
D = os.environ.get("KOKORO_DIR", "voices")
k = Kokoro(os.path.join(D, "kokoro-v1.0.onnx"), os.path.join(D, "voices-v1.0.bin"))
segs = json.load(open(sys.argv[1])); out = sys.argv[2]; voice = sys.argv[3]
durs = {}
for name, text in segs.items():
    ph = k.tokenizer.phonemize(text, "en-us")
    ph = ph.replace("ˈeɪkə", "ˌeɪˌaɪkjˌuːˈeɪ").replace("kˈɑː dˈɑːt", "kjˌuːˈeɪ dˈɑːt")
    s, sr = k.create(ph, voice=voice, speed=0.97, lang="en-us", is_phonemes=True)
    s = np.concatenate([np.zeros(int(0.15*sr), dtype=s.dtype), s, np.zeros(int(0.4*sr), dtype=s.dtype)])
    sf.write(f"{out}/{name}.wav", s, sr); durs[name] = round(len(s)/sr, 3)
    print(name, durs[name], ph[:80])
json.dump(durs, open(f"{out}/durations.json","w"), indent=1); print(sum(durs.values()))
