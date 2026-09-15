//! One track: the HTTP body is streamed into memory (still compressed) and a
//! blocking decoder thread turns it into a bounded queue of output-format
//! samples, which the output callback drains. Only ~10 s of decoded audio is
//! held at a time, and seeks are performed by the decoder.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use futures::StreamExt;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error as SymphoniaError,
    formats::{FormatOptions, SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
    units::Time,
};

use crate::resample::Resampler;

/// Seconds of decoded audio buffered ahead of playback.
const BUFFER_SECS: usize = 10;
const WAIT: Duration = Duration::from_millis(50);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Download {
    data:  Vec<u8>,
    done:  bool,
    error: Option<String>,
}

#[derive(Default)]
struct Samples {
    queue:        VecDeque<f32>,
    /// The decoder reached the end of the stream.
    finished:     bool,
    error:        Option<String>,
    /// Seek requested by the player, handled by the decoder thread.
    seek:         Option<Duration>,
    /// Track length in output frames, when the container states it.
    total_frames: Option<u64>,
}

pub(crate) struct Source {
    /// Output sample rate and channel count.
    pub(crate) rate:     u32,
    pub(crate) channels: usize,
    capacity:    usize,
    cancelled:   AtomicBool,
    download:    Mutex<Download>,
    download_cv: Condvar,
    samples:     Mutex<Samples>,
    samples_cv:  Condvar,
}

impl Source {
    pub(crate) fn new(rate: u32, channels: usize) -> Arc<Self> {
        let channels = channels.max(1);
        Arc::new(Self {
            rate,
            channels,
            capacity:    BUFFER_SECS * rate as usize * channels,
            cancelled:   AtomicBool::new(false),
            download:    Mutex::default(),
            download_cv: Condvar::new(),
            samples:     Mutex::default(),
            samples_cv:  Condvar::new(),
        })
    }

    /// Download `url` and decode it from `start_at`. Must run inside a Tokio runtime.
    pub(crate) fn start(url: String, start_at: Duration, rate: u32, channels: usize) -> Arc<Self> {
        let src = Self::new(rate, channels);
        tokio::spawn(download(Arc::clone(&src), url));
        let dec = Arc::clone(&src);
        tokio::task::spawn_blocking(move || decode(dec, start_at));
        src
    }

    /// Stop the download and decoder; they exit at their next check.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.download_cv.notify_all();
        self.samples_cv.notify_all();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Move up to `out.len()` queued samples into `out`; never blocks on the decoder.
    pub(crate) fn pop_into(&self, out: &mut [f32]) -> usize {
        let mut s = lock(&self.samples);
        let n = out.len().min(s.queue.len());
        for (dst, sample) in out[..n].iter_mut().zip(s.queue.drain(..n)) {
            *dst = sample;
        }
        drop(s);
        if n > 0 { self.samples_cv.notify_all(); }
        n
    }

    pub(crate) fn buffered_frames(&self) -> usize {
        lock(&self.samples).queue.len() / self.channels
    }

    /// Decoded to the end (samples may still be queued).
    pub(crate) fn is_finished(&self) -> bool {
        lock(&self.samples).finished
    }

    /// Decoded to the end and every sample has been played.
    pub(crate) fn is_drained(&self) -> bool {
        let s = lock(&self.samples);
        s.finished && s.queue.is_empty()
    }

    pub(crate) fn total_frames(&self) -> Option<u64> {
        lock(&self.samples).total_frames
    }

    pub(crate) fn take_error(&self) -> Option<String> {
        lock(&self.samples).error.take()
    }

    /// Drop buffered audio and ask the decoder to continue from `to`.
    pub(crate) fn seek(&self, to: Duration) {
        let mut s = lock(&self.samples);
        s.queue.clear();
        s.finished = false;
        s.seek = Some(to);
        drop(s);
        self.samples_cv.notify_all();
    }

    pub(crate) fn push_bytes(&self, bytes: &[u8]) {
        lock(&self.download).data.extend_from_slice(bytes);
        self.download_cv.notify_all();
    }

    pub(crate) fn finish_download(&self, error: Option<String>) {
        let mut dl = lock(&self.download);
        dl.done = true;
        dl.error = error;
        drop(dl);
        self.download_cv.notify_all();
    }

    /// A fully decoded source holding `samples`, for mixer tests.
    #[cfg(test)]
    pub(crate) fn preloaded(rate: u32, channels: usize, samples: &[f32]) -> Arc<Self> {
        let src = Self::new(rate, channels);
        {
            let mut s = lock(&src.samples);
            s.queue.extend(samples);
            s.finished = true;
            s.total_frames = Some((samples.len() / src.channels) as u64);
        }
        src
    }
}

// ── Download ──────────────────────────────────────────────────────────────────

async fn download(src: Arc<Source>, url: String) {
    let result: anyhow::Result<()> = async {
        let resp = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()?
            .get(&url)
            .send()
            .await?
            .error_for_status()?;
        let mut body = resp.bytes_stream();
        while let Some(chunk) = body.next().await {
            if src.is_cancelled() { break; }
            src.push_bytes(&chunk?);
        }
        Ok(())
    }.await;
    src.finish_download(result.err().map(|e| e.to_string()));
}

// ── Reader over the growing download ─────────────────────────────────────────

/// Blocks the decoder thread until the bytes it needs have arrived.
struct Reader {
    src: Arc<Source>,
    pos: usize,
}

fn cancelled_error() -> io::Error {
    io::Error::other("cancelled")
}

impl io::Read for Reader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if dst.is_empty() { return Ok(0); }
        let mut dl = lock(&self.src.download);
        loop {
            if self.src.is_cancelled() { return Err(cancelled_error()); }
            let avail = dl.data.len().saturating_sub(self.pos);
            if avail > 0 {
                let n = dst.len().min(avail);
                dst[..n].copy_from_slice(&dl.data[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(e) = &dl.error { return Err(io::Error::other(e.clone())); }
            if dl.done { return Ok(0); }
            dl = self.src.download_cv.wait_timeout(dl, WAIT).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl io::Seek for Reader {
    fn seek(&mut self, from: io::SeekFrom) -> io::Result<u64> {
        let mut dl = lock(&self.src.download);
        loop {
            if self.src.is_cancelled() { return Err(cancelled_error()); }
            let target = match from {
                io::SeekFrom::Start(n)   => Some(n as i64),
                io::SeekFrom::Current(n) => Some(self.pos as i64 + n),
                // The end is only known once the download completes.
                io::SeekFrom::End(n)     => dl.done.then(|| dl.data.len() as i64 + n),
            };
            if let Some(t) = target.map(|t| t.max(0) as usize) {
                if t <= dl.data.len() || dl.done {
                    self.pos = t;
                    return Ok(t as u64);
                }
            }
            dl = self.src.download_cv.wait_timeout(dl, WAIT).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl MediaSource for Reader {
    fn is_seekable(&self) -> bool { true }
    fn byte_len(&self) -> Option<u64> {
        let dl = lock(&self.src.download);
        dl.done.then_some(dl.data.len() as u64)
    }
}

// ── Decoder ───────────────────────────────────────────────────────────────────

pub(crate) fn decode(src: Arc<Source>, start_at: Duration) {
    if let Err(e) = run_decoder(&src, start_at) {
        if !src.is_cancelled() {
            let mut s = lock(&src.samples);
            s.error = Some(e);
            s.finished = true;
        }
    }
}

fn run_decoder(src: &Arc<Source>, start_at: Duration) -> Result<(), String> {
    let reader = Reader { src: Arc::clone(src), pos: 0 };
    let mss = MediaSourceStream::new(Box::new(reader), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("Format: {e}"))?;

    let mut format = probed.format;
    let track = format.default_track().ok_or("No audio track")?;
    let track_id = track.id;
    let params   = track.codec_params.clone();
    let src_rate = params.sample_rate.unwrap_or(44_100);
    let src_ch   = params.channels.map(|c| c.count()).unwrap_or(2);

    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|e| format!("Codec: {e}"))?;
    let mut resampler = Resampler::new(src_rate, src_ch, src.rate, src.channels);

    if let Some(n) = params.n_frames {
        lock(&src.samples).total_frames = Some(n * src.rate as u64 / src_rate as u64);
    }

    let mut pending_seek = (start_at > Duration::ZERO).then_some(start_at);
    // After a seek, audio before this timestamp is decoded but discarded.
    let mut skip_to: Option<u64> = None;
    let mut out = Vec::new();

    loop {
        if src.is_cancelled() { return Ok(()); }

        let requested = pending_seek.take().or_else(|| lock(&src.samples).seek.take());
        if let Some(to) = requested {
            let target = SeekTo::Time { time: Time::from(to.as_secs_f64()), track_id: Some(track_id) };
            match format.seek(SeekMode::Accurate, target) {
                Ok(seeked) => skip_to = Some(seeked.required_ts),
                Err(e)     => tracing::warn!("seek failed: {e}"),
            }
            decoder.reset();
            resampler.reset();
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::ResetRequired) => { decoder.reset(); continue; }
            Err(_) if src.is_cancelled() => return Ok(()),
            Err(SymphoniaError::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if wait_after_end(src) { continue; }
                return Ok(());
            }
            Err(e) => return Err(format!("Packet: {e}")),
        };
        if packet.track_id() != track_id { continue; }

        let mut skip_frames = 0usize;
        if let Some(required) = skip_to {
            if packet.ts() + packet.dur() <= required { continue; }
            let behind = required.saturating_sub(packet.ts());
            skip_frames = match params.time_base {
                Some(tb) => {
                    let t = tb.calc_time(behind);
                    ((t.seconds as f64 + t.frac) * src_rate as f64) as usize
                }
                None => behind as usize,
            };
            skip_to = None;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_) | SymphoniaError::IoError(_)) => continue,
            Err(e) => return Err(format!("Decode: {e}")),
        };
        let spec = *decoded.spec();
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();
        let start = (skip_frames * spec.channels.count().max(1)).min(samples.len());

        out.clear();
        resampler.process(&samples[start..], &mut out);
        push(src, &out);
    }
}

/// Append once there is room. Audio decoded before a seek or cancel is dropped.
fn push(src: &Source, samples: &[f32]) {
    let mut s = lock(&src.samples);
    loop {
        if src.is_cancelled() || s.seek.is_some() { return; }
        if s.queue.len() + samples.len() <= src.capacity || s.queue.is_empty() {
            s.queue.extend(samples);
            return;
        }
        s = src.samples_cv.wait_timeout(s, WAIT).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Mark the stream finished and park until a seek (`true`) or cancel (`false`).
fn wait_after_end(src: &Source) -> bool {
    let mut s = lock(&src.samples);
    s.finished = true;
    loop {
        if src.is_cancelled() { return false; }
        if s.seek.is_some() { return true; }
        s = src.samples_cv.wait_timeout(s, WAIT).unwrap_or_else(|e| e.into_inner()).0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const RATE: u32 = 8000;

    /// Mono 16-bit WAV whose sample `i` has the value `i`.
    fn wav(frames: usize) -> Vec<u8> {
        let data_len = (frames * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());          // PCM
        v.extend_from_slice(&1u16.to_le_bytes());          // mono
        v.extend_from_slice(&RATE.to_le_bytes());
        v.extend_from_slice(&(RATE * 2).to_le_bytes());    // byte rate
        v.extend_from_slice(&2u16.to_le_bytes());          // block align
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            v.extend_from_slice(&(i as i16).to_le_bytes());
        }
        v
    }

    fn start(start_at: Duration) -> (Arc<Source>, std::thread::JoinHandle<()>) {
        let src = Source::new(RATE, 1);
        src.push_bytes(&wav(RATE as usize));
        src.finish_download(None);
        let dec = Arc::clone(&src);
        (src, std::thread::spawn(move || decode(dec, start_at)))
    }

    fn next_sample(src: &Source) -> f32 {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0f32; 1];
        while src.pop_into(&mut buf) == 0 {
            assert!(Instant::now() < deadline, "no audio decoded");
            std::thread::sleep(Duration::from_millis(1));
        }
        buf[0]
    }

    fn as_index(sample: f32) -> i64 {
        (sample * 32768.0).round() as i64
    }

    #[test]
    fn decodes_whole_track_in_bounded_queue() {
        let (src, handle) = start(Duration::ZERO);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0f32; 256];
        let mut total = 0;
        while !src.is_drained() {
            assert!(Instant::now() < deadline, "decoder did not finish");
            total += src.pop_into(&mut buf);
        }
        assert_eq!(total, RATE as usize);
        assert_eq!(src.total_frames(), Some(RATE as u64));
        assert!(src.take_error().is_none());
        src.cancel();
        handle.join().unwrap();
    }

    #[test]
    fn starts_at_requested_position() {
        let (src, handle) = start(Duration::from_millis(500));
        assert_eq!(as_index(next_sample(&src)), 4000);
        src.cancel();
        handle.join().unwrap();
    }

    #[test]
    fn seeks_backwards_after_the_end() {
        let (src, handle) = start(Duration::ZERO);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0f32; 256];
        while !src.is_drained() {
            assert!(Instant::now() < deadline, "decoder did not finish");
            src.pop_into(&mut buf);
        }
        src.seek(Duration::from_millis(250));
        assert_eq!(as_index(next_sample(&src)), 2000);
        src.cancel();
        handle.join().unwrap();
    }
}
