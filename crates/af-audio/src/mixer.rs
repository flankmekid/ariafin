//! Mixes the current track, the preloaded next track and a track fading out
//! into the output buffer, and decides when playback moves on.

use std::sync::Arc;
use std::time::Duration;

use af_core::types::TrackId;
use crate::source::Source;

/// Audio a newly started track buffers before it becomes audible.
const START_BUFFER_SECS: f64 = 1.0;
/// Shorter refill threshold after a seek.
const SEEK_BUFFER_SECS: f64 = 0.25;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MixerEvent {
    /// The track from `play` produced its first audio.
    Started(TrackId),
    /// Playback moved on to the preloaded track.
    Advanced(TrackId),
    /// The current track finished with nothing preloaded.
    Ended,
    Error(String),
}

/// Linear gain ramp over `len` frames.
struct Fade {
    from: f32,
    to:   f32,
    len:  u64,
    done: u64,
}

impl Fade {
    fn new(from: f32, to: f32, len: u64) -> Self {
        Self { from, to, len: len.max(1), done: 0 }
    }

    fn gain(&self, offset: u64) -> f32 {
        let t = ((self.done + offset) as f32 / self.len as f32).min(1.0);
        self.from + (self.to - self.from) * t
    }

    fn finished(&self) -> bool {
        self.done >= self.len
    }
}

struct Voice {
    id:            TrackId,
    src:           Arc<Source>,
    frames_played: u64,
    /// Latched once enough audio is buffered; reset by seeks.
    started:       bool,
    buffer_frames: usize,
    /// Emit `Started` when this voice first becomes audible.
    announce:      bool,
    fade:          Option<Fade>,
}

impl Voice {
    fn new(id: TrackId, src: Arc<Source>, announce: bool, frames_played: u64) -> Self {
        let buffer_frames = (START_BUFFER_SECS * src.rate as f64) as usize;
        Self { id, src, frames_played, started: false, buffer_frames, announce, fade: None }
    }

    fn ready(&mut self) -> bool {
        if !self.started && (self.src.buffered_frames() >= self.buffer_frames || self.src.is_finished()) {
            self.started = true;
        }
        self.started
    }

    /// Add this voice's next samples into `out`; returns how many were available.
    fn mix_into(&mut self, out: &mut [f32], scratch: &mut Vec<f32>) -> usize {
        scratch.resize(out.len(), 0.0);
        let n  = self.src.pop_into(&mut scratch[..out.len()]);
        let ch = self.src.channels;
        for (i, (o, s)) in out[..n].iter_mut().zip(&scratch[..n]).enumerate() {
            let gain = self.fade.as_ref().map_or(1.0, |f| f.gain((i / ch) as u64));
            *o += s * gain;
        }

        let frames = (n / ch) as u64;
        self.frames_played += frames;
        if let Some(f) = &mut self.fade {
            f.done += frames;
            if f.finished() && f.to >= 1.0 { self.fade = None; }
        }
        n
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.src.cancel();
    }
}

pub(crate) struct Mixer {
    rate:             u32,
    current:          Option<Voice>,
    next:             Option<Voice>,
    fading:           Option<Voice>,
    pub(crate) paused: bool,
    pub(crate) volume: f32,
    crossfade_frames: u64,
    events:           Vec<MixerEvent>,
    scratch:          Vec<f32>,
}

impl Mixer {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            rate,
            current: None,
            next: None,
            fading: None,
            paused: false,
            volume: 1.0,
            crossfade_frames: 0,
            events: Vec::new(),
            scratch: Vec::with_capacity(16_384),
        }
    }

    fn frames(&self, d: Duration) -> u64 {
        (d.as_secs_f64() * self.rate as f64) as u64
    }

    pub(crate) fn play(&mut self, id: TrackId, src: Arc<Source>, start_at: Duration) {
        let played = self.frames(start_at);
        self.fading  = None;
        self.next    = None;
        self.current = Some(Voice::new(id, src, true, played));
        self.paused  = false;
    }

    pub(crate) fn preload(&mut self, id: TrackId, src: Arc<Source>) {
        self.next = Some(Voice::new(id, src, false, 0));
    }

    pub(crate) fn preloaded_id(&self) -> Option<&TrackId> {
        self.next.as_ref().map(|v| &v.id)
    }

    pub(crate) fn clear_preload(&mut self) {
        self.next = None;
    }

    pub(crate) fn stop(&mut self) {
        self.current = None;
        self.next    = None;
        self.fading  = None;
        self.paused  = false;
    }

    pub(crate) fn seek(&mut self, to: Duration) {
        let played = self.frames(to);
        let refill = (SEEK_BUFFER_SECS * self.rate as f64) as usize;
        self.fading = None;
        if let Some(cur) = &mut self.current {
            cur.src.seek(to);
            cur.frames_played = played;
            cur.started       = false;
            cur.buffer_frames = refill;
            cur.fade          = None;
        }
    }

    pub(crate) fn set_crossfade(&mut self, d: Duration) {
        self.crossfade_frames = self.frames(d);
    }

    pub(crate) fn has_current(&self) -> bool {
        self.current.is_some()
    }

    pub(crate) fn is_playing(&self) -> bool {
        !self.paused && self.current.is_some()
    }

    /// Position and duration of the current track (duration zero when unknown).
    pub(crate) fn position(&self) -> Option<(Duration, Duration)> {
        let cur  = self.current.as_ref()?;
        let rate = self.rate as f64;
        let pos  = Duration::from_secs_f64(cur.frames_played as f64 / rate);
        let dur  = cur.src.total_frames()
            .map_or(Duration::ZERO, |f| Duration::from_secs_f64(f as f64 / rate));
        Some((pos, dur))
    }

    pub(crate) fn take_events(&mut self) -> Vec<MixerEvent> {
        std::mem::take(&mut self.events)
    }

    /// Render the next buffer of interleaved output samples.
    pub(crate) fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if self.paused { return; }
        self.maybe_start_crossfade();

        let mut written = 0;
        while written < out.len() {
            let Some(cur) = self.current.as_mut() else { break };
            let was_started = cur.started;
            if !cur.ready() { break; }
            if !was_started && cur.announce {
                cur.announce = false;
                self.events.push(MixerEvent::Started(cur.id.clone()));
            }
            written += cur.mix_into(&mut out[written..], &mut self.scratch);
            // Buffer full, or an underrun while the decoder catches up.
            if written == out.len() || !cur.src.is_drained() { break; }
            self.finish_current();
        }

        if let Some(f) = self.fading.as_mut() {
            f.mix_into(out, &mut self.scratch);
            if f.fade.as_ref().is_none_or(Fade::finished) || f.src.is_drained() {
                self.fading = None;
            }
        }

        if self.volume != 1.0 {
            for s in out.iter_mut() { *s *= self.volume; }
        }
    }

    /// The current track ran out: move to the preloaded one, or report the end.
    fn finish_current(&mut self) {
        let ended = self.current.take();
        if let Some(err) = ended.as_ref().and_then(|v| v.src.take_error()) {
            self.next = None;
            self.events.push(MixerEvent::Error(err));
            return;
        }
        match self.next.take() {
            Some(next) => {
                self.events.push(MixerEvent::Advanced(next.id.clone()));
                self.current = Some(next);
            }
            None => self.events.push(MixerEvent::Ended),
        }
    }

    /// Start overlapping into the preloaded track once the current one is
    /// within the crossfade length of its end. Needs a known track length;
    /// otherwise the switch happens gaplessly at the end.
    fn maybe_start_crossfade(&mut self) {
        if self.crossfade_frames == 0 || self.fading.is_some() { return; }
        let (Some(cur), Some(next)) = (self.current.as_ref(), self.next.as_mut()) else { return };
        let Some(total) = cur.src.total_frames() else { return };
        // Tracks shorter than two fades just switch gaplessly.
        if !cur.started || total < 2 * self.crossfade_frames { return; }
        let remaining = total.saturating_sub(cur.frames_played);
        if remaining > self.crossfade_frames || !next.ready() { return; }

        let (Some(mut outgoing), Some(mut incoming)) = (self.current.take(), self.next.take()) else { return };
        outgoing.fade = Some(Fade::new(1.0, 0.0, remaining));
        incoming.fade = Some(Fade::new(0.0, 1.0, remaining));
        self.events.push(MixerEvent::Advanced(incoming.id.clone()));
        self.fading  = Some(outgoing);
        self.current = Some(incoming);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 10;

    fn id(s: &str) -> TrackId {
        TrackId(s.into())
    }

    fn src(value: f32, frames: usize) -> Arc<Source> {
        Source::preloaded(RATE, 1, &vec![value; frames])
    }

    #[test]
    fn gapless_switch_within_one_buffer() {
        let mut m = Mixer::new(RATE);
        m.play(id("a"), src(1.0, 4), Duration::ZERO);
        m.preload(id("b"), src(0.5, 4));

        let mut out = [0f32; 8];
        m.fill(&mut out);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5]);
        assert_eq!(m.take_events(), vec![MixerEvent::Started(id("a")), MixerEvent::Advanced(id("b"))]);
    }

    #[test]
    fn ends_when_nothing_is_preloaded() {
        let mut m = Mixer::new(RATE);
        m.play(id("a"), src(1.0, 4), Duration::ZERO);

        let mut out = [0f32; 8];
        m.fill(&mut out);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(m.take_events(), vec![MixerEvent::Started(id("a")), MixerEvent::Ended]);
        assert!(!m.has_current());
    }

    #[test]
    fn crossfade_ramps_between_tracks() {
        let mut m = Mixer::new(RATE);
        m.set_crossfade(Duration::from_secs(1));
        m.play(id("a"), src(1.0, 40), Duration::ZERO);
        m.preload(id("b"), src(0.0, 40));

        let mut head = [0f32; 30];
        m.fill(&mut head);
        assert!(head.iter().all(|&s| s == 1.0));
        assert_eq!(m.take_events(), vec![MixerEvent::Started(id("a"))]);

        let mut fade = [0f32; 10];
        m.fill(&mut fade);
        assert_eq!(m.take_events(), vec![MixerEvent::Advanced(id("b"))]);
        assert!((fade[0] - 1.0).abs() < 1e-6);
        assert!((fade[9] - 0.1).abs() < 1e-6);
        assert!(fade.windows(2).all(|w| w[1] < w[0]));

        let mut tail = [1f32; 10];
        m.fill(&mut tail);
        assert!(tail.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn paused_outputs_silence_without_consuming() {
        let mut m = Mixer::new(RATE);
        m.play(id("a"), src(1.0, 4), Duration::ZERO);
        m.paused = true;

        let mut out = [1f32; 4];
        m.fill(&mut out);
        assert_eq!(out, [0.0; 4]);

        m.paused = false;
        m.fill(&mut out);
        assert_eq!(out, [1.0; 4]);
    }

    #[test]
    fn seek_moves_position_and_rebuffers() {
        let mut m = Mixer::new(RATE);
        m.play(id("a"), src(1.0, 40), Duration::ZERO);
        m.seek(Duration::from_secs(2));
        assert_eq!(m.position(), Some((Duration::from_secs(2), Duration::from_secs(4))));

        let mut out = [1f32; 4];
        m.fill(&mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn volume_scales_output() {
        let mut m = Mixer::new(RATE);
        m.volume = 0.5;
        m.play(id("a"), src(1.0, 4), Duration::ZERO);
        let mut out = [0f32; 4];
        m.fill(&mut out);
        assert_eq!(out, [0.5; 4]);
    }
}
