# Voice: dictation and read-aloud

Optional. Speech runs entirely on your machine: nothing is sent anywhere, and recordings are deleted right after
they are transcribed. Audio is off until you install the engines and enable it.

## Set up

```sh
english-agent audio install       # about 1 GB: Python 3.13 environment, Whisper small.en and Kokoro (needs `uv`)
english-agent audio devices       # microphones and outputs; copy a name into the config if the default is wrong
$EDITOR ~/.config/english-agent/config.toml   # [audio] enabled = true
english-agent doctor              # the audio lines must be [ ok ]
```

You need PipeWire with its command line tools (`pw-record`, `pw-play`, `pactl`); most current desktops have them.
All engines live under `~/.local/share/english-agent/audio/`. The install is repeatable and verifies the Kokoro
files against fixed SHA-256 values.

## In the TUI

| Key | Action |
|---|---|
| `F5` or `Ctrl+R` | Start recording. Press again to stop and transcribe. |
| Hold `Right Ctrl` | Push-to-talk: record while held, transcribe on release (see Limits) |
| `Esc` or `Ctrl+C` | Cancel the recording or the transcription (or stop speech) |
| `F6` | Read the last tutor reply aloud; press again to stop |
| `F7` | Switch voice mode: speak-to-text or speak-to-speech |

The transcript is placed in the input box. Fix it if needed and press Enter to send. The footer shows the
recording time; a recording stops by itself after `audio.max_record_seconds`. Starting a recording stops any
speech so the microphone never hears the tutor. Set `speak_replies = true` to read every reply aloud.

Voice modes (header shows the current one; start with `audio.voice_mode`, `"text"` by default):

- **speak-to-text**: you dictate, review the transcript and press Enter yourself.
- **speak-to-speech**: the transcript is sent as soon as it is ready, with no review, and the tutor's reply is read
  aloud. If the tutor is still answering, the transcript stays in the input instead.

Both texts are kept: the message you send is stored as written, and the literal recognizer output is stored next
to it (`english-agent session show <id>` prints both when they differ).

## Command line

```sh
english-agent audio transcribe                 # record until Enter, print the text
english-agent audio transcribe --file talk.wav # transcribe a file
english-agent audio say "How was your day?"    # speak with the configured voice
english-agent audio say "Hello" --out hello.wav
```

## Limits

- Transcription gives text, not pronunciation. The tutor never judges how you sound, only what was recognized,
  and the recognizer may fix or mangle what you said. That is why you review the transcript before sending.
- A reply is synthesized completely before playback starts (about 3 s for a 50-word answer on this machine's CPU).
- The speech worker uses about 2.2 GB of RAM while both models are loaded. It starts on first use and ends with
  the app. Model files take about 1 GB on disk.
- Voice activity detection is not implemented; recording ends when you stop it.
- Push-to-talk needs a terminal that reports key releases (kitty keyboard protocol: kitty, Ghostty, foot, recent
  Alacritty, WezTerm). Elsewhere `F5` only toggles. The key is `audio.push_to_talk_key`: `right_ctrl` (default) or `f5`. `Right Ctrl`
  needs the full protocol mode, which can disturb accented characters in some layouts: if typing misbehaves, set
  `f5`. `Ctrl+R` always toggles. A tap shorter than 0.4 s keeps recording, so toggle works in every terminal.
- English only (`small.en` and the Kokoro English voices).
- Voice choice: any Kokoro voice name in `audio.tts_voice`; `af_heart` is the default.

## Licenses of the speech stack

Not part of the Rust dependency audit; see [THIRD-PARTY-LICENSES.md](../THIRD-PARTY-LICENSES.md). The engines are
installed on your machine by `audio install` and run as a separate program; this repository does not contain or
redistribute them. Two components are GPL: the `phonemizer` package and the espeak-ng library that Kokoro uses to
turn text into phonemes. Using them locally carries no obligation; redistributing a bundle that includes them would.
Model weights have their own licenses (Kokoro: Apache-2.0; Whisper: MIT).
