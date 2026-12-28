"""Records the default microphone and transcribes it with Whisper on this PC.

Commands on stdin: start, finish, cancel. State goes out as JSON lines.
Recording stops by itself after a pause. Audio stays in memory and is never saved.
"""
import json
import queue
import sys
import threading
import time

import numpy as np

RATE = 16000
SILENCE = 1.6      # seconds of quiet that end a recording
NO_SPEECH = 8.0    # give up when nobody speaks
LONGEST = 90.0

commands: "queue.Queue[str]" = queue.Queue()


def emit(**state):
    print(json.dumps(state), flush=True)


def read_commands():
    for line in sys.stdin:
        commands.put(line.strip())
    commands.put("quit")


def record():
    """Returns samples, or None when cancelled or silent."""
    import sounddevice as sd

    chunks, blocks = [], queue.Queue()
    with sd.InputStream(samplerate=RATE, channels=1, dtype="float32", blocksize=800,
                        callback=lambda data, *_: blocks.put(data[:, 0].copy())):
        begun, floor, spoke_at, loud, shown = time.time(), None, None, 0, 0.0
        while True:
            try:
                command = commands.get_nowait()
                if command == "finish":
                    break
                if command in ("cancel", "quit"):
                    if command == "quit":
                        commands.put("quit")
                    return None
            except queue.Empty:
                pass
            try:
                block = blocks.get(timeout=2)
            except queue.Empty:
                raise RuntimeError("the microphone sent no sound")
            chunks.append(block)
            now, rms = time.time(), float(np.sqrt(np.mean(block ** 2)))
            floor = rms if floor is None else min(rms, floor * 1.02 + 1e-6)
            loud = loud + 1 if rms > max(floor * 3, 0.006) else 0
            if loud >= 3:
                spoke_at = now
            if now - shown > 0.08:
                shown = now
                emit(phase="listening", level=min(1.0, rms * 12))
            if spoke_at and now - spoke_at > SILENCE:
                break
            if not spoke_at and now - begun > NO_SPEECH:
                return None
            if now - begun > LONGEST:
                break
    return np.concatenate(chunks) if chunks else None


def transcribe(model, audio):
    segments, _ = model.transcribe(audio, beam_size=3, vad_filter=True,
                                   initial_prompt="Claude, Antigravity, Gemini, Opus, Sonnet, Haiku, iCUE.")
    return " ".join(s.text.strip() for s in segments).strip()


def main():
    threading.Thread(target=read_commands, daemon=True).start()
    model = None

    def load():
        from faster_whisper import WhisperModel
        return WhisperModel("base.en", device="cpu", compute_type="int8", download_root=sys.argv[1], local_files_only=True)

    if len(sys.argv) > 2:  # voice.py <models> <file.wav>: transcribe a file, for testing
        import wave
        with wave.open(sys.argv[2]) as clip:  # 16-bit mono
            rate, raw = clip.getframerate(), np.frombuffer(clip.readframes(clip.getnframes()), "<i2") / 32768
        audio = np.interp(np.arange(0, len(raw), rate / RATE), np.arange(len(raw)), raw).astype(np.float32)
        print(transcribe(load(), audio))
        return

    while True:
        command = commands.get()
        if command == "quit":
            return
        if command != "start":
            continue
        try:
            audio = record()
            if audio is None:
                emit(phase="idle", error="I didn't hear anything. Check your microphone and try again.")
                continue
            emit(phase="transcribing", level=0)
            model = model or load()
            text = transcribe(model, audio)
            if text:
                emit(phase="idle", text=text)
            else:
                emit(phase="idle", error="I couldn't make out any words. Try again a little closer to the microphone.")
        except Exception as error:  # keep the service alive and tell the widget
            emit(phase="idle", error=f"Voice input failed: {error}"[:300])


main()
