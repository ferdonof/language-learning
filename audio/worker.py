#!/usr/bin/env python3
"""Speech worker for English Learning Agent.

Runs as a child process of the Rust binary and speaks JSON lines over stdin/stdout:

  {"op": "ping"}
  {"op": "stt", "wav": "<path>", "language": "en"}
  {"op": "tts", "text": "...", "voice": "af_heart", "speed": 1.0, "out": "<path>"}

Every reply is one JSON object: {"ok": true, ...} or {"ok": false, "error": "<code>", "message": "..."}.
Models load lazily on first use and only from the local models directory (no network at run time).
Everything printed by libraries goes to stderr; stdout is reserved for the protocol.

  worker.py serve --models DIR --stt-model NAME
  worker.py fetch-models --models DIR --stt-model NAME     (the only mode that downloads)
"""
import argparse, hashlib, json, os, re, sys, urllib.request

PROTOCOL = sys.stdout
sys.stdout = sys.stderr

KOKORO_BASE = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/"
KOKORO_FILES = {
    "kokoro-v1.0.onnx": "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5",
    "voices-v1.0.bin": "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d",
}
MIN_SPEECH_SECONDS = 0.3
MAX_CHUNK_CHARS = 400


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def fetch_models(models, stt_model):
    os.makedirs(models, exist_ok=True)
    for name, digest in KOKORO_FILES.items():
        target = os.path.join(models, name)
        if os.path.exists(target) and sha256(target) == digest:
            print(f"ok      {name}")
            continue
        print(f"fetch   {name}")
        part = target + ".part"
        urllib.request.urlretrieve(KOKORO_BASE + name, part)
        if sha256(part) != digest:
            os.remove(part)
            sys.exit(f"checksum mismatch for {name}; nothing was installed")
        os.replace(part, target)
    from faster_whisper.utils import download_model

    print(f"fetch   whisper {stt_model}")
    download_model(stt_model, cache_dir=os.path.join(models, "whisper"))
    print("done")


class Engines:
    def __init__(self, models, stt_model):
        self.models, self.stt_name = models, stt_model
        self._stt = self._tts = None

    def stt(self):
        if self._stt is None:
            from faster_whisper import WhisperModel

            self._stt = WhisperModel(self.stt_name, device="cpu", compute_type="int8",
                                     download_root=os.path.join(self.models, "whisper"), local_files_only=True)
        return self._stt

    def tts(self):
        if self._tts is None:
            from kokoro_onnx import Kokoro

            self._tts = Kokoro(os.path.join(self.models, "kokoro-v1.0.onnx"), os.path.join(self.models, "voices-v1.0.bin"))
        return self._tts

    def transcribe(self, wav, language):
        if not os.path.exists(wav):
            return err("invalid_audio", f"audio file not found: {wav}")
        try:
            segments, info = self.stt().transcribe(wav, language=language, vad_filter=True)
            segments = list(segments)
        except Exception as e:  # unreadable or corrupt audio
            return err("invalid_audio", f"cannot read audio: {e}")
        text = " ".join(s.text.strip() for s in segments).strip()
        if info.duration < MIN_SPEECH_SECONDS:
            return err("empty_audio", "The recording is too short.")
        if not text:
            return err("no_speech", "No speech was detected.")
        return {"ok": True, "text": text, "language": info.language, "duration": info.duration,
                "segments": [{"start": s.start, "end": s.end, "text": s.text.strip()} for s in segments]}

    def synthesize(self, text, voice, speed, out):
        import numpy as np
        import soundfile as sf

        chunks = split_text(text)
        if not chunks:
            return err("empty_text", "There is nothing to say.")
        tts = self.tts()
        if voice not in tts.get_voices():
            return err("unknown_voice", f"voice '{voice}' is not available")
        audio, rate = [], 24000
        for chunk in chunks:
            samples, rate = tts.create(chunk, voice=voice, speed=speed, lang="en-us")
            audio.append(samples)
        samples = np.concatenate(audio)
        sf.write(out, samples, rate)
        return {"ok": True, "path": out, "seconds": len(samples) / rate}


def split_text(text):
    out = []
    for sentence in re.split(r"(?<=[.!?])\s+", text.strip()):
        sentence = sentence.strip()
        while len(sentence) > MAX_CHUNK_CHARS:
            cut = sentence.rfind(" ", 0, MAX_CHUNK_CHARS) or MAX_CHUNK_CHARS
            out.append(sentence[:cut].strip())
            sentence = sentence[cut:].strip()
        if sentence:
            out.append(sentence)
    return out


def err(code, message):
    return {"ok": False, "error": code, "message": message}


def reply(obj):
    PROTOCOL.write(json.dumps(obj) + "\n")
    PROTOCOL.flush()


def serve(models, stt_model):
    engines = Engines(models, stt_model)
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            op = req.get("op")
            if op == "ping":
                reply({"ok": True, "stt_model": stt_model})
            elif op == "stt":
                reply(engines.transcribe(req["wav"], req.get("language", "en")))
            elif op == "tts":
                reply(engines.synthesize(req["text"], req.get("voice", "af_heart"), float(req.get("speed", 1.0)), req["out"]))
            else:
                reply(err("bad_request", f"unknown op: {op}"))
        except (FileNotFoundError, OSError) as e:
            reply(err("engine_unavailable", f"{e}. Run `english-agent audio install`."))
        except Exception as e:
            reply(err("internal", f"{type(e).__name__}: {e}"))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["serve", "fetch-models"])
    ap.add_argument("--models", required=True)
    ap.add_argument("--stt-model", default="small.en")
    a = ap.parse_args()
    (serve if a.mode == "serve" else fetch_models)(a.models, a.stt_model)
