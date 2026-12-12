//! VTNS: text box, voice controls and a VTML menu over the `vtpaul` library.
//! Synthesis runs in-process on a blocking thread; the webview only edits
//! text and plays the WAV bytes it gets back.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// the release version, and updates through Tauri's updater with the button
// and dialog gui_update adds to the page
#[path = "../../ttsbuild/calver/calver.rs"]
mod calver;
#[path = "../../ttsbuild/calver/gui_update.rs"]
mod gui_update;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{Manager, State};
use vtpaul::engine::Engine;
use vtpaul::engine_spa::EngineSpa;
use vtpaul::era::Era;
use vtpaul::lang::Lang;
use vtpaul::voices::{self, Voice};
use vtpaul::wave::formats;
use vtpaul::{cp1252, SAMPLE_RATE};

#[derive(Serialize, Clone)]
struct VoiceInfo {
    id: String,
    label: String,
    /// "2014", "2009" or "2004": which engine build the data selects.
    era: &'static str,
    lang: &'static str,
}

impl From<&Voice> for VoiceInfo {
    fn from(v: &Voice) -> Self {
        let lang = if v.lang == Lang::Spa { "spa" } else { "eng" };
        VoiceInfo { id: v.id.clone(), label: v.label.clone(), era: v.era, lang }
    }
}

enum Synth {
    Eng(Engine),
    Spa(EngineSpa),
}

struct App {
    /// Where the search may look besides a folder the user picked.
    roots: Vec<PathBuf>,
    voices: Mutex<Vec<Voice>>,
    /// Only the voice in use stays loaded.
    loaded: Mutex<Option<(String, Synth)>>,
    last: Mutex<Notes>,
}

#[derive(Deserialize)]
struct Request {
    text: String,
    voice: String,
    pitch: i32,
    rate: i32,
    volume: i32,
    pause: i32,
    comma: i32,
    emphasis: i32,
    x64: bool,
}

#[derive(Serialize, Clone, Default)]
struct Notes {
    seconds: f32,
    /// Characters with no Windows-1252 code, read as "?".
    unencodable: Vec<String>,
}

#[derive(Serialize)]
struct VoiceList {
    voices: Vec<VoiceInfo>,
    /// The folder they were found in.
    root: Option<String>,
}

/// Where voices are looked for when the user has not picked a folder: the
/// library's places (`vtpaul::voices::default_roots`), then (in a debug
/// build) the voices next to the repo.
fn default_roots() -> Vec<PathBuf> {
    let mut roots = voices::default_roots();
    if cfg!(debug_assertions) {
        roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../all_voices"));
    }
    roots
}

fn format_code(name: &str) -> Option<i32> {
    Some(match name {
        "wav" => formats::FMT_S16PCM_WAVE,
        "wav8" => formats::FMT_U08PCM_WAVE,
        "alaw-wav" => formats::FMT_ALAW_WAVE,
        "mulaw-wav" => formats::FMT_MULAW_WAVE,
        "au" => formats::FMT_MULAW_AU,
        "pcm" => formats::FMT_S16PCM,
        "alaw" => formats::FMT_ALAW,
        "mulaw" => formats::FMT_MULAW,
        "adpcm" => formats::FMT_DADPCM,
        _ => return None,
    })
}

fn encode(fmt: i32, pcm: &[i16], ends: &[usize]) -> Option<Vec<u8>> {
    let mut data = formats::encode_file(fmt, pcm, ends)?;
    if fmt == formats::FMT_MULAW_AU {
        // The engine's own .au writer leaves only a zeroed annotation where
        // the header belongs; write the header it meant to.
        let mut v = formats::au_header(pcm.len() as u32);
        v.extend_from_slice(&data[4..]);
        data = v;
    }
    Some(data)
}

fn unencodable(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in text.chars() {
        if cp1252::byte(c).is_none() && !out.iter().any(|s| s.starts_with(c)) {
            out.push(c.to_string());
        }
    }
    out
}

impl App {
    /// Renders `r` with its voice, loading that voice first if another one
    /// is loaded.
    fn render(&self, r: &Request) -> Result<(Vec<i16>, Vec<usize>), String> {
        let (root, dir, era, lang) = {
            let voices = self.voices.lock().unwrap();
            let f = voices.iter().find(|f| f.id == r.voice).ok_or_else(|| "pick a voice first".to_string())?;
            (f.root.clone(), f.dir.clone(), f.era, f.lang)
        };
        let mut loaded = self.loaded.lock().unwrap();
        if loaded.as_ref().is_none_or(|(id, _)| *id != r.voice) {
            // drop the old one before reading the new
            *loaded = None;
            let open_err = |e: io::Error| format!("cannot open {} in {}: {e}", dir, root.display());
            let s = if lang == Lang::Spa {
                Synth::Spa(EngineSpa::open(&root).map_err(open_err)?)
            } else {
                Synth::Eng(Engine::open_voice(&root, &dir).map_err(open_err)?)
            };
            *loaded = Some((r.voice.clone(), s));
        }
        let text = cp1252::from_utf8(r.text.as_bytes());
        let spoken = match &mut loaded.as_mut().unwrap().1 {
            Synth::Eng(e) => {
                e.set_x64(r.x64 && e.era == Era::V2014 && era == "2014");
                e.set_params(r.pitch, r.rate, r.volume, r.pause, r.comma, r.emphasis);
                e.speak_traced(&text)
            }
            Synth::Spa(e) => {
                e.set_params(r.pitch, r.rate, r.volume, r.pause, r.comma, r.emphasis);
                e.speak_traced(&text)
            }
        };
        spoken.map_err(|e| e.to_string())
    }

    fn remember(&self, r: &Request, samples: usize) -> Notes {
        let n = Notes { seconds: samples as f32 / SAMPLE_RATE as f32, unencodable: unencodable(&r.text) };
        *self.last.lock().unwrap() = n.clone();
        n
    }
}

/// Find the voices: under `root` if the user picked one (and it holds any),
/// else under the first default place that does.
#[tauri::command]
fn voices(app: State<'_, Arc<App>>, root: Option<String>) -> VoiceList {
    let picked = root.map(PathBuf::from);
    let (found, from) = picked.iter().chain(app.roots.iter())
        .map(|r| (voices::scan(r), r))
        .find(|(v, _)| !v.is_empty())
        .map_or((Vec::new(), None), |(v, r)| (v, Some(r.display().to_string())));
    let list = found.iter().map(VoiceInfo::from).collect();
    *app.voices.lock().unwrap() = found;
    VoiceList { voices: list, root: from }
}

/// The WAV for `req`, as raw bytes. `notes` has what it could not read.
#[tauri::command]
async fn speak(app: State<'_, Arc<App>>, req: Request) -> Result<Response, String> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (pcm, ends) = app.render(&req)?;
        app.remember(&req, pcm.len());
        let wav = encode(formats::FMT_S16PCM_WAVE, &pcm, &ends).ok_or("cannot encode WAV")?;
        Ok(Response::new(wav))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Render `req` into `path` in `format` (the CLI's --format names).
#[tauri::command]
async fn save(app: State<'_, Arc<App>>, req: Request, path: String, format: String) -> Result<Notes, String> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let fmt = format_code(&format).ok_or_else(|| format!("unknown format {format}"))?;
        let (pcm, ends) = app.render(&req)?;
        let data = encode(fmt, &pcm, &ends).ok_or_else(|| format!("cannot encode {format}"))?;
        std::fs::write(&path, data).map_err(|e| format!("cannot write {path}: {e}"))?;
        Ok(app.remember(&req, pcm.len()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn notes(app: State<'_, Arc<App>>) -> Notes {
    app.last.lock().unwrap().clone()
}

fn main() {
    vtpaul::ttsvoice::set_version(calver::VERSION);
    if let Some(code) = vtpaul::ttsvoice::run_if_asked() {
        std::process::exit(code);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            app.manage(Arc::new(App {
                roots: default_roots(),
                voices: Mutex::new(Vec::new()),
                loaded: Mutex::new(None),
                last: Mutex::new(Notes::default()),
            }));

            #[allow(unused_mut)]
            let mut window = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
                .initialization_script(gui_update::SCRIPT)
                .title("VTNS")
                .inner_size(780.0, 700.0)
                .min_inner_size(580.0, 560.0);
            // Tauri's own WebView2 arguments replace
            // WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, so a DevTools port for
            // tools/cdp.py has to come through here. The first three are
            // Tauri's defaults.
            #[cfg(windows)]
            if let Ok(port) = std::env::var("VTNS_DEVTOOLS_PORT") {
                window = window.additional_browser_args(&format!(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
                     --remote-debugging-port={port}"));
            }
            window.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            voices,
            speak,
            save,
            notes,
            gui_update::update_info,
            gui_update::update_check
        ])
        .run(tauri::generate_context!())
        .expect("error while running VTNS");
}
