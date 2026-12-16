# VoiceText/NeoSpeech in Rust

## What is this?

A native Rust reimplementation of the VoiceText (NeoSpeech) text-to-speech engine. It turns text into speech with the original voice banks, and its output is bit-identical to what the original engine DLLs produce from the same text.

The [animeshahilya fork](#changes-from-the-animeshahilya-fork) adds the March 2009 Julie voice, Android build steps, and faster loading and speech with less memory.

Supported voices:

| Voice | Language | Engine builds reproduced |
|---|---|---|
| Paul, Kate, Julie, James | English (US) | VoiceText 3.11 (2014), 32-bit `vt_eng.dll` and the 64-bit voice DLLs |
| Violeta | Spanish | 2013 build |
| Paul, Julie (older installs) | English (US) | 2009 builds (the March 2009 Julie runs on the 2009 Paul build; see below) |
| Paul (oldest install) | English (US) | 2004 build |
| Violeta (older install) | Spanish | 2009 build |

The engine build is picked from the voice data, so an older install works with the same command line.

The March 2009 Julie, a larger voice bank whose install has no `tppdict_eng` dictionary, loads and speaks, but there is no original engine DLL to compare it with, so its output is not verified as bit-identical ([details](reveng/OLD_PAUL.md#the-march-2009-julie-bank)).

No voice data or engine code is included. You need your own VoiceText voice install.

## How to use

See the built-in help:

```sh
./vtpaul --help
```

Some examples:

```sh
./vtpaul "Hello world."                       # plays it
./vtpaul --voice kate --rate 3 "Hello world." hello.wav
./vtpaul --voice julie --rate 120 -f story.txt -o story.wav
./vtpaul --voice violeta --data "/path/to/Violeta" "Hola a todos."
```

Note the binary is **called** `vtpaul`, but it can be used to generate speech for any of the supported voices. The voice is selected using the `--voice` option (`paul`, `kate`, `julie`, `james` or `violeta`; default `paul`).

The voice data is looked up in this order: the `--data` folder, the `VTPAUL_DATA` environment variable, then the first of these that holds the voice: the folder holding the binary, and the platform's default folders (`vtpaul --help` lists them for your machine):

| Platform | Default folders |
|---|---|
| Windows | `%ProgramFiles(x86)%\NWSPaulNumber2`, `%ProgramFiles%\NWSPaulNumber2` |
| Linux | `$XDG_DATA_HOME/vtpaul` (else `~/.local/share/vtpaul`), `/usr/local/share/vtpaul`, `/usr/share/vtpaul` |
| macOS | `~/Library/Application Support/vtpaul`, `/Library/Application Support/vtpaul` |

The folder must contain `data-<voice>` and `data-common`, as a VoiceText install does; on Linux and macOS, copy those two folders from a Windows install into one of the default folders, or point `--data` at them.

Without an output file (`-o`, or a last word ending in `.wav`) the audio is played, on Windows, macOS (`afplay`) and Linux (`pw-play`, `paplay` or `aplay`). `--format` writes WAV (default), 8-bit WAV, A-law/µ-law WAV, AU, raw PCM, A-law, µ-law or Dialogic ADPCM. `--rate` and `--pitch` take -10 to 10 (0 normal, rate 10 three times as fast), the scales every ttsbuild engine's CLI shares, or the original engine's own ranges (rate 50 to 400, pitch 50 to 200, 100 normal); `--volume`, pauses and emphasis have the original's ranges and defaults. VTML tags in the text are supported.

## The GUI

`gui/` is a desktop app, VTNS (Tauri, with the same engine inside; its output is byte-identical to the CLI's):

- a text box, Speak / Pause / Stop, and Save to File in any of the CLI's formats;
- a voice picker covering every install it finds, and sliders for rate, pitch, volume, sentence pause, comma pause and emphasis;
- menus that wrap the selection in VTML tags (pauses, breaks, rate/pitch/volume, say-as, alias, part of speech). For the 2004 voice they insert its older `<vt_…>` tags;
- a **Phoneme Builder** for `<vtml_phoneme alphabet="x-cmu">`: click CMU phones, see a respelling, preview, insert. It warns before speaking about any phoneme tag the engine would ignore.

No voices are bundled. The app looks in a folder you pick with **Voices…** (remembered; an install folder holding `data-common`, or a folder of installs up to two levels down), then in `VTPAUL_DATA`, the app's own folder and the platform's default folders above (each may also hold several installs).

| Platform | Installers |
|---|---|
| Windows 10/11 x64 | NSIS setup `.exe`, `.msi`, standalone `_x64-portable.exe` |
| Windows 10/11 x86 (32-bit) | NSIS setup `.exe`, `.msi`, standalone `_x86-portable.exe` |
| macOS 11+ (universal) | `.dmg`, signed and notarized |
| Linux x64, glibc 2.35+ (Ubuntu 22.04+, Debian 12+) | `.deb`, `.AppImage` |
| Linux arm64 (Raspberry Pi 4/5, 64-bit OS) | `.deb`, `.AppImage` |

## Updates

`vtpaul --version` prints the release this binary is. `vtpaul --check-update`
says whether a newer one is out, and `vtpaul --update` downloads it, checks it
against the release's `SHA256SUMS` and puts it in place of the running binary.
It needs curl, which Windows 10 and later, macOS and Linux all have. Nothing
checks on its own; a binary in a folder you cannot write to needs `--update`
run with the rights to write there.

VTNS has an **Updates…** button beside **Defaults**: it shows the version
and checks on request, and the app looks once a day at launch unless its
checkbox is off. An installed copy (the setup .exe, the .msi, the macOS app, an
AppImage) asks, then downloads, verifies and installs the new release itself;
a voiceless one stays voiceless. A .deb install or the portable .exe offers the
release's page instead. How releases are numbered and checked:
[ttsbuild's calver/SPEC.md](https://github.com/wagwan-piffting-blud/ttsbuild/blob/main/calver/SPEC.md).

## System voices

`vtpaul` and the VTNS app both answer `--ttsvoice`, the contract in [`ttsbuild/ttsvoice/PROTOCOL.md`](ttsbuild/ttsvoice/PROTOCOL.md) through which the shared front ends make every voice found a Windows SAPI 5 voice, a macOS system voice and a speech-dispatcher voice:

```sh
./vtpaul --ttsvoice voices --voices ~/voices
echo "Hello world." | ./vtpaul --ttsvoice speak --voice kate-2014 --wav > hello.wav
```

`voices` lists every install found in the `--voices` folders and then in the places above, each searched two folders down, as the GUI searches them. Ids are the voice and its engine build (`paul-2014`, `julie-2009`, `paul-2004`); a second install of the same voice and build has a hash of its folder added (`james-2014-1e495cee`), so an id stays with its folder. `--voice` takes these ids too. Every voice is 16 kHz. Rate −10..10 becomes the engine's speed 100 × 3^(rate/10) (clamped to 50..400), pitch −10..10 becomes 100 × 2^(pitch/20); volume 0..100 scales the samples. Text is converted from UTF-8 to Windows-1252, and VTML tags in it are honored.

What each package registers, from the voices the app finds when it is installed:

- **Windows setup `.exe` and `.msi`** register every voice as a SAPI 5 voice (`<install dir>\sapi\`), for 64- and 32-bit programs from the x64 installers, for 32-bit programs from the x86 ones; uninstalling removes them. The voices are the ones in `%ProgramFiles(x86)%\NWSPaulNumber2`, `%ProgramFiles%\NWSPaulNumber2` or the app's own folder. After adding voices, run the installer again, or as admin `regsvr32 "C:\Program Files\VTNS\sapi\ttsvoice-sapi-x64.dll"` (and `…-x86.dll`). The portable `.exe` registers nothing.
- **Linux `.deb`** adds a speech-dispatcher module, `vtpaul-generic`, for every user (`/etc/speech-dispatcher/modules/vtpaul-generic.conf`), and removes it with the package: `spd-say -o vtpaul-generic -y kate-2014 "Hello."`. It needs `python3`. After adding voices, `sudo python3 /usr/lib/VTNS/ttsvoice-speechd.py install --system /usr/bin/vtns-gui`. For the `.AppImage` or the CLI, register per user with [`ttsbuild/ttsvoice/speechd/ttsvoice-speechd.py`](ttsbuild/ttsvoice/speechd/README.md):

  ```sh
  python3 ttsvoice-speechd.py install --user ~/Applications/VTNS_1.0.0_amd64.AppImage
  python3 ttsvoice-speechd.py install --user ~/bin/vtpaul-linux-amd64
  ```

- **macOS app** carries a speech extension that makes every voice a system voice (System Settings, Accessibility, Spoken Content) once the app has been opened. It runs in a sandbox, so it reads voices only from `~/Library/Application Support/vtpaul` and `/Library/Application Support/vtpaul`. macOS loads it only from a notarized app, which the release `.dmg` is; a local or pull-request build (`NO_SIGN=1`, ad-hoc signed) has the extension but shows no voices.

## Builds

Prebuilt binaries for Windows (amd64, x86), Linux (amd64, x86, arm64, armv6, armv7) and macOS (one universal binary for Apple silicon and Intel, signed and notarized) are on the releases page. To build from source:

```sh
cargo build --release
```

`build_targets.ps1` builds every target from Windows into `dist/`: Windows and Linux locally (static CRT, static musl via `rust-lld`, no cross toolchain), macOS by running `build_macos.sh` over ssh on the Mac. Both scripts hold only what is vtpaul's own; the steps every engine shares come from `../../ttsbuild/`, which has to sit two levels above this checkout. `-NoMac` skips macOS, `-Only <target>` builds one. `-Check` renders every voice, every engine generation (2014, 2009, 2004), `--x64`, prosody and the encoders through every binary (Linux under WSL and `qemu-user`, both macOS slices on the Mac) and demands each output's SHA256 equal `windows-amd64`'s; it reads the voices from `../all_voices`. `-NoBuild -Check` checks what is already in `dist/`.

Android has no release binary and is not a `build_targets.ps1` target, but the library and the command line build for it with the Android NDK and [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk). Run this inside the checkout, so that the targets are added to the toolchain `rust-toolchain.toml` pins:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo ndk -t arm64-v8a -t armeabi-v7a build --release
```

On a device, pass `--data` (or set `VTPAUL_DATA`) and `-o`: the default folders are the Linux ones, and none of the Linux players is part of Android.

`gui/build_targets.ps1` builds every GUI installer into `gui/dist/`: Windows locally, Linux in Docker (x64 on Docker Desktop, arm64 on a Pi over ssh), macOS by running `gui/build_macos.sh` on the Mac over ssh. `-Only <target>` builds one. The GUI cannot be cross-built: each platform links its own webview. For a development build, `cd gui && cargo build`; a debug build also looks for voices in `../all_voices`.

## Changes from the animeshahilya fork

What [animeshahilya/vtns-rs](https://github.com/animeshahilya/vtns-rs) adds to the original [wagwan-piffting-blud/vtns-rs](https://github.com/wagwan-piffting-blud/vtns-rs), starting from commit `324ce54` (December 2026, [pull request 8](https://github.com/wagwan-piffting-blud/vtns-rs/pull/8)):

- **One more voice bank.** The March 2009 Julie loads and speaks. The original stopped with an error because the install has no `tppdict_eng` dictionary.
- **Android.** The build steps are documented [above](#builds), and `vtpaul bench` and `bench-text` report peak memory on Android too.
- **Faster loading and speech, less memory**, for the English voices. Voice tables are built and searched more cheaply, audio decoding is faster, and working memory is reused from one request to the next and reset before each.
- **Smaller Linux and Android binaries**: release builds leave out debug symbols.
- **Documentation**: the March 2009 Julie bank, the files of the 2004 engine, and corrections to the dictionary file names and the engine detection steps.

Speed on the 2004 Paul, `vtpaul bench-text` with 3,344 texts on one Windows x64 PC, median of five runs:

| | Original | Fork |
|---|---|---|
| Voice load | 0.095 s | 0.034 s |
| Speaking all the texts | 11.96 s | 7.66 s |
| Peak memory | 45.6 MB | 32.4 MB |

The audio is meant to stay the same. 3,344 texts in three settings gave identical output before and after the speed work for the 2014 Julie, the 2004 Paul and the March 2009 Julie; the other voices were not available to check. Details: [`reveng/EXPERIMENTS.md`](reveng/EXPERIMENTS.md#speed-and-memory-2026-12-16).

## How it works

[`reveng/README.md`](reveng/README.md) describes the engine stage by stage (text front end, linguistic analysis, prosody, unit selection, waveform generation) and how each stage is verified against the original DLLs.

## License

GPL-3.0-only. See [LICENSE](LICENSE).

## GenAI Disclosure Notice: Portions of this repository have been generated using Generative AI tools (Claude, Claude Code).
