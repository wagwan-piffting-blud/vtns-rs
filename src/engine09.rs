//! Sentence builder of the 2009 English builds (julie09, paul09): the linguistic front end on one
//! normalized `Wa`, and the views of the finished `Ss` that prosody (`prosody::Sentence`, durations at
//! word +0x0a, syllables at +0x04) and unit selection (`unitsel::Word::from_raw_era`, 5-byte phone
//! context at +0x90 + 5k) read. `Engine::open_voice` does not call it yet; the lead wires it.

use crate::engine::SentenceInput;
use crate::era::Era;
use crate::lexicon::Lexicon;
use crate::ling::lay::Lay;
use crate::ling::{self, Ss, Tib, Wa, WordStrings, Ws};
use crate::prosody::{self, Trees};
use crate::unitsel;
use crate::wave::WordInfo;

/// Word-record offset of the predicted phone duration (16 kHz samples), `+0x0a + 2k`.
pub const WR_DUR09: usize = 0x0a;

/// `run_ling09`, reusing caller `ws` and `ss` buffers (caller must ensure `ws.b` and `ss.b` start zeroed).
pub fn run_ling09_with(era: Era, lex: &Lexicon, input: &SentenceInput, cursor: i32, ws: &mut Ws, ss: &mut Ss) -> Option<(Wa, Tib)> {
    let lay = Lay::of(era);
    let mut wa = input.wa.clone();
    let n = wa.n();
    ling::analysis::tag_and_pronounce(ws, &mut wa, n, lex, &lex.poly);
    if !ling::merge::merge(ws, &mut wa) {
        return None;
    }
    ss.set_i16(2, n as i16);
    fn map(m: &[i32]) -> Option<&[i32]> {
        if m.is_empty() {
            None
        } else {
            Some(m)
        }
    }
    let pos = ling::words::TextPos { cursor, map_start: map(&input.map_start), map_end: map(&input.map_end) };
    ling::words::build_word_phone_records_lay(lay, ss, &wa, &input.kind7, &pos);
    let mut tib = input.tib.clone();
    if !ling::breaks::assign_phrase_breaks_era(era, ss, &mut tib, &wa, &lex.engbi) {
        return None;
    }
    let strs = WordStrings { wa: &wa };
    ling::context::build_phone_contexts09(era, ss, &strs);
    Some((wa, tib))
}

/// `fe_LinguisticAnalysis` of julie09 / paul09 on one normalized sentence: lookup, copy, morphology,
/// function words, merge, then word records, phrase breaks (with syllabification) and phone contexts.
/// `lex` must have been opened with `Lexicon::open_era(dict, era)`. `cursor` is the sum of the earlier
/// sentences' `Wa::consumed()` of the request. `None` when the merge fails or the sentence cannot be
/// broken under the 1000-half-phone cap.
pub fn run_ling09(era: Era, lex: &Lexicon, input: &SentenceInput, cursor: i32) -> Option<(Wa, Ss, Tib)> {
    let mut ws = Ws::new();
    let mut ss = Ss::new();
    let (wa, tib) = run_ling09_with(era, lex, input, cursor, &mut ws, &mut ss)?;
    Some((wa, ss, tib))
}

/// Sentence type of the 2009 engines: 4 declarative, 5 question, 6 other.
pub fn sentence_type09(era: Era, ss: &Ss) -> u8 {
    ss.u8(Lay::of(era).ss_type)
}

/// Prosody's view of a finished `Ss`, reusing `s` buffers.
pub fn ss_to_prosody09_into(era: Era, ss: &Ss, s: &mut prosody::Sentence) {
    let lay = Lay::of(era);
    s.era = era;
    let nw = ss.n_words();
    if s.words.len() < nw {
        s.words.resize_with(nw, prosody::Word::default);
    } else {
        s.words.truncate(nw);
    }
    for i in 0..nw {
        let w = lay.word(i);
        let n = ss.u8(w + lay.n_phones) as usize;
        let pw = &mut s.words[i];
        pw.codes.clear();
        pw.codes.extend((0..n).map(|k| ss.u8(w + lay.codes + k)));
        pw.pos_code.clear();
        pw.pos_code.extend((0..n).map(|k| ss.u8(w + lay.sylpos + k) as i8));
        let nsyl = ss.u8(w + lay.n_syl) as usize;
        let syl_base = ss.deref(ss.u32(w + lay.syl_ptr)).unwrap_or(0);
        pw.syllables.clear();
        pw.syllables.reserve(nsyl);
        for k in 0..nsyl {
            let o = syl_base + k * ling::SYL_SIZE;
            pw.syllables.push(prosody::Syllable {
                b0: ss.u8(o + ling::syl::STRESS) as i8,
                b1: ss.u8(o + ling::syl::SHAPE) as i8,
                b2: ss.u8(o + ling::syl::POSITION) as i8,
                tone: 0,
                f0: [0; 12],
                first_phone: ss.u8(o + ling::syl::FIRST_PHONE),
                n_phones: ss.u8(o + ling::syl::N_PHONES),
            });
        }
        pw.brk = ss.u8(w + lay.brk);
        pw.dur.clear();
        pw.dur.resize(n, 0);
    }
    let np = ss.n_phrases();
    s.phrase_words.clear();
    s.phrase_words.extend((0..np).map(|g| ss.i16(Ss::phrase(g) + 2).max(0) as usize));
}

/// Prosody's view of a finished `Ss`; durations, tone and F0 start zeroed.
pub fn ss_to_prosody09(era: Era, ss: &Ss) -> prosody::Sentence {
    let mut s = prosody::Sentence::default();
    ss_to_prosody09_into(era, ss, &mut s);
    s
}

/// Stores `predict_durations` / `predict_pitch` results into the `Ss` word and syllable records.
pub fn write_prosody09(era: Era, ss: &mut Ss, s: &prosody::Sentence) {
    let lay = Lay::of(era);
    for (i, w) in s.words.iter().enumerate() {
        let wb = lay.word(i);
        for (k, &d) in w.dur.iter().enumerate() {
            ss.set_i16(wb + WR_DUR09 + 2 * k, d);
        }
        let Some(syl_base) = ss.deref(ss.u32(wb + lay.syl_ptr)) else { continue };
        for (k, sy) in w.syllables.iter().enumerate() {
            let o = syl_base + k * ling::SYL_SIZE;
            ss.set_u8(o + ling::syl::TONE, sy.tone as u8);
            for (j, &f) in sy.f0.iter().enumerate() {
                ss.set_i16(o + ling::syl::F0 + 2 * j, f);
            }
        }
    }
}

/// Durations, tone and smoothed F0 of one sentence, left in `ss`, reusing `s`.
pub fn run_prosody09_with(era: Era, trees: &Trees, ss: &mut Ss, s: &mut prosody::Sentence) {
    ss_to_prosody09_into(era, ss, s);
    prosody::predict_durations(trees, s);
    prosody::predict_pitch(trees, s);
    write_prosody09(era, ss, s);
}

/// Durations, tone and smoothed F0 of one sentence, left in `ss`.
pub fn run_prosody09(era: Era, trees: &Trees, ss: &mut Ss) {
    let mut s = prosody::Sentence::default();
    run_prosody09_with(era, trees, ss, &mut s);
}

/// Unit selection's view of every word of a prosody-filled `Ss`, reusing `out` buffers.
pub fn ss_to_unitsel_words09_into(era: Era, ss: &Ss, out: &mut Vec<unitsel::Word>) {
    let lay = Lay::of(era);
    let nw = ss.n_words();
    if out.len() < nw {
        out.resize_with(nw, unitsel::Word::default);
    } else {
        out.truncate(nw);
    }
    for i in 0..nw {
        let w = lay.word(i);
        let nsyl = ss.u8(w + lay.n_syl) as usize;
        let syl_base = ss.deref(ss.u32(w + lay.syl_ptr)).unwrap_or(0);
        out[i].set_from_ss_era(&ss.b[w..w + lay.stride], &ss.b[syl_base..], nsyl, ling::SYL_SIZE, era);
    }
}

/// Unit selection's view of every word of a prosody-filled `Ss` (`Word::from_raw_era`: 0x300-byte records).
pub fn ss_to_unitsel_words09(era: Era, ss: &Ss) -> Vec<unitsel::Word> {
    let mut out = Vec::new();
    ss_to_unitsel_words09_into(era, ss, &mut out);
    out
}

/// Per-word waveform inputs into `out`, reusing existing allocation.
pub fn ss_word_info09_into(era: Era, ss: &Ss, input: &SentenceInput, out: &mut Vec<WordInfo>) {
    let lay = Lay::of(era);
    let nw = ss.n_words();
    out.clear();
    out.reserve(nw);
    for i in 0..nw {
        out.push(WordInfo {
            brk: ss.u8(lay.word(i) + lay.brk),
            pitch: input.pitch.get(i).copied().unwrap_or(100),
            speed: input.speed.get(i).copied().unwrap_or(100),
            volume: input.volume.get(i).copied().unwrap_or(100),
        });
    }
}

/// Per-word waveform inputs: the break code and the caller's per-word rates.
pub fn ss_word_info09(era: Era, ss: &Ss, input: &SentenceInput) -> Vec<WordInfo> {
    let mut out = Vec::new();
    ss_word_info09_into(era, ss, input, &mut out);
    out
}

/// Centre phone of the 5-byte context `{L, C, R, f1, f2}` of phone `k` of word `w` (index 1), what the
/// record builder passes as the phone label.
pub fn center09(era: Era, ss: &Ss, w: usize, k: usize) -> u8 {
    let lay = Lay::of(era);
    ss.u8(lay.word(w) + lay.ctx + lay.ctx_stride * k + 1)
}
