//! `--ttsvoice voices|speak|serve`: how the system speech front ends (SAPI 5,
//! macOS, speech-dispatcher) drive the engine, as ttsbuild/ttsvoice/PROTOCOL.md
//! lays it down. The CLI's and the GUI's `main` call `run_if_asked` first.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use crate::engine::Engine;
use crate::engine_spa::EngineSpa;
use crate::lang::Lang;
use crate::voices::{self, Voice};
use crate::{cp1252, SAMPLE_RATE};

const ENGINE: &str = "vtpaul";
const PRODUCT: &str = "VTNS";
const VENDOR: &str = "wagwan-piffting-blud";
/// The most PCM bytes in one `A` frame: the engine renders a whole request at once.
const FRAME: usize = 65536;

const USAGE: &str = "usage: vtpaul --ttsvoice voices [--voices DIR]...
       vtpaul --ttsvoice speak --voice ID [--rate R] [--pitch P] [--volume V] [--wav] [--voices DIR]...
       vtpaul --ttsvoice serve [--voices DIR]...
  rate and pitch -10..10 (0 normal), volume 0..100 (default 100); speak reads UTF-8 text from stdin";

static VERSION: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// The release the executable is (ttsbuild/calver), reported by `voices`;
/// set at start, as a library reading it at compile time would compile again
/// on every release.
pub fn set_version(v: &'static str) {
    let _ = VERSION.set(v);
}

fn version() -> &'static str {
    VERSION.get().copied().unwrap_or("dev")
}

/// Answers `<exe> --ttsvoice ...` and returns its exit code, or `None`, having
/// touched nothing, when the first argument is something else.
pub fn run_if_asked() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new("--ttsvoice")) {
        return None;
    }
    Some(run(args.collect()))
}

#[derive(Clone, Copy)]
struct Prosody {
    rate: f64,
    pitch: f64,
    volume: f64,
}

impl Default for Prosody {
    fn default() -> Self {
        Prosody { rate: 0.0, pitch: 0.0, volume: 100.0 }
    }
}

impl Prosody {
    /// The engine's speed, 50..400 with 100 normal: 3^(rate/10) of normal.
    fn speed(&self) -> i32 {
        (100.0 * 3f64.powf(self.rate.clamp(-10.0, 10.0) / 10.0)).round().clamp(50.0, 400.0) as i32
    }

    /// The engine's pitch, 50..200 with 100 normal: 2^(pitch/20) of normal.
    fn engine_pitch(&self) -> i32 {
        (100.0 * 2f64.powf(self.pitch.clamp(-10.0, 10.0) / 20.0)).round().clamp(50.0, 200.0) as i32
    }

    fn gain(&self) -> f64 {
        self.volume.clamp(0.0, 100.0) / 100.0
    }
}

#[derive(Default)]
struct Opts {
    dirs: Vec<PathBuf>,
    voice: Option<String>,
    prosody: Prosody,
    wav: bool,
}

fn number(flag: &str, v: Option<OsString>) -> Result<f64, String> {
    let v = v.ok_or_else(|| format!("{flag} needs a value"))?;
    let s = v.to_string_lossy();
    s.trim().parse::<f64>().ok().filter(|n| !n.is_nan()).ok_or_else(|| format!("{flag} {s}: not a number"))
}

fn parse(cmd: &str, args: Vec<OsString>) -> Result<Opts, String> {
    let speak = cmd == "speak";
    let mut o = Opts::default();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let flag = a.to_string_lossy().into_owned();
        match flag.as_str() {
            "--voices" => o.dirs.push(it.next().ok_or("--voices needs a folder")?.into()),
            "--voice" if speak => {
                o.voice = Some(it.next().ok_or("--voice needs an id")?.to_string_lossy().into_owned());
            }
            "--rate" if speak => o.prosody.rate = number(&flag, it.next())?,
            "--pitch" if speak => o.prosody.pitch = number(&flag, it.next())?,
            "--volume" if speak => o.prosody.volume = number(&flag, it.next())?,
            "--wav" if speak => o.wav = true,
            _ => return Err(format!("{cmd}: unknown argument {flag}")),
        }
    }
    if speak && o.voice.is_none() {
        return Err("speak needs --voice".into());
    }
    Ok(o)
}

/// `args` are those after `--ttsvoice`.
pub fn run(args: Vec<OsString>) -> i32 {
    let mut it = args.into_iter();
    let cmd = it.next().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
    let opts = match cmd.as_str() {
        "voices" | "speak" | "serve" => parse(&cmd, it.collect()),
        "" => Err("no command".into()),
        _ => Err(format!("unknown command {cmd}")),
    };
    let opts = match opts {
        Ok(o) => o,
        Err(e) => {
            eprintln!("vtpaul --ttsvoice: {e}\n{USAGE}");
            return 2;
        }
    };
    let found = find(&opts.dirs);
    let r = match cmd.as_str() {
        "voices" => voices_cmd(&found),
        "speak" => speak_cmd(&found, &opts),
        _ => serve_cmd(found, &opts.dirs),
    };
    match r {
        Ok(code) => code,
        Err(e) => {
            eprintln!("vtpaul --ttsvoice {cmd}: {e}");
            1
        }
    }
}

/// The `--voices` folders first, then the engine's own places.
fn find(dirs: &[PathBuf]) -> Vec<Voice> {
    let mut roots = dirs.to_vec();
    roots.extend(voices::default_roots());
    voices::find(&roots)
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn lang_tag(v: &Voice) -> &'static str {
    match v.lang {
        Lang::Eng => "en-US",
        Lang::Spa => "es-US",
    }
}

fn gender(v: &Voice) -> &'static str {
    match v.key {
        "paul" | "james" => "male",
        _ => "female",
    }
}

fn voices_cmd(found: &[Voice]) -> io::Result<i32> {
    let mut s = String::from("{\n    \"protocol\": 1,\n");
    for (k, v) in [("engine", ENGINE), ("product", PRODUCT), ("version", version()), ("vendor", VENDOR)] {
        s.push_str(&format!("    \"{k}\": {},\n", json_str(v)));
    }
    s.push_str("    \"voices\": [");
    for (i, v) in found.iter().enumerate() {
        let fields = [
            ("id", json_str(&v.id)),
            ("name", json_str(&v.label)),
            ("lang", json_str(lang_tag(v))),
            ("gender", json_str(gender(v))),
            ("age", json_str("adult")),
            ("sample_rate", SAMPLE_RATE.to_string()),
            ("source", json_str(&v.root.to_string_lossy())),
        ];
        let body: Vec<String> = fields.iter().map(|(k, x)| format!("            \"{k}\": {x}")).collect();
        s.push_str(if i == 0 { "\n" } else { ",\n" });
        s.push_str(&format!("        {{\n{}\n        }}", body.join(",\n")));
    }
    s.push_str(if found.is_empty() { "]\n}\n" } else { "\n    ]\n}\n" });
    let mut out = io::stdout().lock();
    out.write_all(s.as_bytes())?;
    out.flush()?;
    Ok(0)
}

enum Synth {
    Eng(Engine),
    Spa(EngineSpa),
}

fn open(v: &Voice) -> io::Result<Synth> {
    let s = match v.lang {
        Lang::Eng => Synth::Eng(Engine::open_voice(&v.root, &v.dir)?),
        Lang::Spa => Synth::Spa(EngineSpa::open(&v.root)?),
    };
    Ok(s)
}

/// 16-bit PCM at `SAMPLE_RATE`; nothing at all for blank text.
fn render(s: &mut Synth, p: Prosody, utf8: &[u8]) -> io::Result<Vec<i16>> {
    if String::from_utf8_lossy(utf8).trim().is_empty() {
        return Ok(Vec::new());
    }
    let text = cp1252::from_utf8(utf8);
    let (pitch, speed) = (p.engine_pitch(), p.speed());
    // -1 keeps the pauses at the engine's defaults
    let mut pcm = match s {
        Synth::Eng(e) => {
            e.set_params(pitch, speed, 100, -1, -1, 0);
            e.speak(&text)?
        }
        Synth::Spa(e) => {
            e.set_params(pitch, speed, 100, -1, -1, 0);
            e.speak(&text)?
        }
    };
    let g = p.gain();
    if g != 1.0 {
        for x in &mut pcm {
            *x = (*x as f64 * g).round() as i16;
        }
    }
    Ok(pcm)
}

/// `render`, with a panic inside the engine turned into an error.
fn render_safe(s: &mut Synth, p: Prosody, utf8: &[u8]) -> io::Result<Vec<i16>> {
    catch_unwind(AssertUnwindSafe(|| render(s, p, utf8))).unwrap_or_else(|_| Err(io::Error::other("the engine failed on this text")))
}

fn pcm_bytes(pcm: &[i16]) -> Vec<u8> {
    pcm.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn wav_header(bytes: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(44);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + bytes).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    b.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&bytes.to_le_bytes());
    b
}

fn no_voice(id: &str) -> String {
    format!("no voice {id} (--ttsvoice voices lists them)")
}

fn speak_cmd(found: &[Voice], o: &Opts) -> io::Result<i32> {
    let id = o.voice.as_deref().unwrap_or_default();
    let Some(v) = found.iter().find(|v| v.id == id) else {
        eprintln!("vtpaul --ttsvoice speak: {}", no_voice(id));
        return Ok(1);
    };
    let mut text = Vec::new();
    io::stdin().lock().read_to_end(&mut text)?;
    let mut synth = open(v).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", v.root.display())))?;
    let pcm = render_safe(&mut synth, o.prosody, &text)?;
    let data = pcm_bytes(&pcm);
    let mut out = io::stdout().lock();
    if o.wav {
        out.write_all(&wav_header(data.len() as u32))?;
    }
    out.write_all(&data)?;
    out.flush()?;
    Ok(0)
}

fn frame(out: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    out.write_all(&[kind])?;
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(body)
}

fn fail(out: &mut impl Write, msg: &str) -> io::Result<()> {
    frame(out, b'X', msg.as_bytes())?;
    out.flush()
}

struct Request {
    id: String,
    prosody: Prosody,
    nbytes: usize,
}

fn parse_header(line: &str) -> Option<Request> {
    let w: Vec<&str> = line.split_ascii_whitespace().collect();
    let [cmd, id, rate, pitch, volume, nbytes] = w.as_slice() else { return None };
    if *cmd != "speak" {
        return None;
    }
    let num = |s: &str| s.parse::<f64>().ok().filter(|n| !n.is_nan());
    Some(Request {
        id: id.to_string(),
        prosody: Prosody { rate: num(rate)?, pitch: num(pitch)?, volume: num(volume)? },
        nbytes: nbytes.parse().ok()?,
    })
}

fn serve_cmd(mut found: Vec<Voice>, dirs: &[PathBuf]) -> io::Result<i32> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut out = BufWriter::with_capacity(FRAME + 5, io::stdout().lock());
    let mut loaded: Option<(String, Synth)> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(0);
        }
        let head = String::from_utf8_lossy(&line);
        let head = head.trim_end_matches(['\n', '\r']);
        if head == "quit" {
            return Ok(0);
        }
        let Some(req) = parse_header(head) else {
            fail(&mut out, &format!("bad request: {}", head.chars().take(200).collect::<String>()))?;
            return Ok(1);
        };
        let mut text = vec![0u8; req.nbytes];
        if let Err(e) = input.read_exact(&mut text) {
            fail(&mut out, &format!("{} bytes of text promised: {e}", req.nbytes))?;
            return Ok(1);
        }

        if loaded.as_ref().is_none_or(|(id, _)| *id != req.id) {
            // voices added since the server started
            if !found.iter().any(|v| v.id == req.id) {
                found = find(dirs);
            }
            let Some(v) = found.iter().find(|v| v.id == req.id) else {
                fail(&mut out, &no_voice(&req.id))?;
                continue;
            };
            // the old voice goes before the new one is read
            loaded = None;
            match open(v) {
                Ok(s) => loaded = Some((req.id.clone(), s)),
                Err(e) => {
                    fail(&mut out, &format!("{}: {e}", v.root.display()))?;
                    continue;
                }
            }
        }
        let synth = &mut loaded.as_mut().unwrap().1;
        let pcm = match render_safe(synth, req.prosody, &text) {
            Ok(p) => p,
            Err(e) => {
                loaded = None;
                fail(&mut out, &e.to_string())?;
                continue;
            }
        };
        frame(&mut out, b'F', &SAMPLE_RATE.to_le_bytes())?;
        for chunk in pcm_bytes(&pcm).chunks(FRAME) {
            frame(&mut out, b'A', chunk)?;
        }
        frame(&mut out, b'E', &[])?;
        out.flush()?;
    }
}
