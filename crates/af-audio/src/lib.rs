//! Audio playback engine: streaming per-track decoding (`source`), a mixer for
//! gapless and crossfaded transitions (`mixer`), and cpal output.

mod mixer;
mod resample;
mod source;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::mpsc;

use af_core::events::{AudioEvent, PlaybackCommand};
use mixer::{Mixer, MixerEvent};
use source::Source;

fn lock_mixer(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    mixer.lock().unwrap_or_else(|e| {
        tracing::error!("mixer mutex poisoned: {e}");
        e.into_inner()
    })
}

// ── Public entry point ────────────────────────────────────────────────────────

pub fn spawn(cmd_rx: mpsc::Receiver<PlaybackCommand>, event_tx: mpsc::Sender<AudioEvent>) -> anyhow::Result<()> {
    std::thread::Builder::new()
        .name("af-audio".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(audio_main(cmd_rx, event_tx)),
                Err(e) => {
                    let _ = event_tx.blocking_send(AudioEvent::Error(format!("Audio runtime error: {e}")));
                }
            }
        })
        .map_err(|e| anyhow::anyhow!("Failed to spawn audio thread: {e}"))?;
    Ok(())
}

// ── Audio main loop ───────────────────────────────────────────────────────────

async fn audio_main(
    mut cmd_rx: mpsc::Receiver<PlaybackCommand>,
    event_tx:   mpsc::Sender<AudioEvent>,
) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();

    let device = match host.default_output_device() {
        Some(d) => d,
        None => {
            let _ = event_tx.send(AudioEvent::Error("No audio output device found".into())).await;
            return;
        }
    };

    let supported = match device.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            let _ = event_tx.send(AudioEvent::Error(format!("Audio config error: {e}"))).await;
            return;
        }
    };

    let rate     = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let mixer    = Arc::new(Mutex::new(Mixer::new(rate)));

    let stream = match build_stream(&device, &supported, Arc::clone(&mixer)) {
        Ok(s) => s,
        Err(e) => {
            let _ = event_tx.send(AudioEvent::Error(format!("Stream build error: {e}"))).await;
            return;
        }
    };

    if let Err(e) = stream.play() {
        let _ = event_tx.send(AudioEvent::Error(format!("Stream play error: {e}"))).await;
        return;
    }

    tracing::info!("audio engine ready — {rate} Hz, {channels}ch");

    // Forward mixer events every 100 ms and the position every 500 ms.
    let mixer_tick = Arc::clone(&mixer);
    let tx_tick    = event_tx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(100));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut ticks = 0u32;
        loop {
            interval.tick().await;
            ticks = ticks.wrapping_add(1);
            let (events, position, playing) = {
                let mut m = lock_mixer(&mixer_tick);
                (m.take_events(), m.position(), m.is_playing())
            };
            for event in events {
                let event = match event {
                    MixerEvent::Started(id)  => AudioEvent::Started(id),
                    MixerEvent::Advanced(id) => AudioEvent::Advanced(id),
                    MixerEvent::Ended        => AudioEvent::Ended,
                    MixerEvent::Error(e)     => AudioEvent::Error(e),
                };
                if tx_tick.send(event).await.is_err() { return; }
            }
            if let (true, 0, Some((position, duration))) = (playing, ticks % 5, position) {
                let _ = tx_tick.send(AudioEvent::PositionChanged { position, duration }).await;
            }
        }
    });

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            PlaybackCommand::Play { track_id, stream_url, start_at } => {
                let src = Source::start(stream_url, start_at, rate, channels);
                lock_mixer(&mixer).play(track_id, src, start_at);
            }

            PlaybackCommand::Preload { track_id, stream_url } => {
                let mut m = lock_mixer(&mixer);
                if m.preloaded_id() != Some(&track_id) {
                    m.preload(track_id, Source::start(stream_url, Duration::ZERO, rate, channels));
                }
            }

            PlaybackCommand::ClearPreload => lock_mixer(&mixer).clear_preload(),

            PlaybackCommand::Pause => {
                lock_mixer(&mixer).paused = true;
                let _ = event_tx.send(AudioEvent::StateChanged { is_playing: false }).await;
            }

            PlaybackCommand::Resume => {
                let resumed = {
                    let mut m = lock_mixer(&mixer);
                    m.paused = false;
                    m.has_current()
                };
                if resumed {
                    let _ = event_tx.send(AudioEvent::StateChanged { is_playing: true }).await;
                }
            }

            PlaybackCommand::Stop => {
                lock_mixer(&mixer).stop();
                let _ = event_tx.send(AudioEvent::StateChanged { is_playing: false }).await;
            }

            PlaybackCommand::Seek(pos) => lock_mixer(&mixer).seek(pos),

            PlaybackCommand::SetVolume(v) => lock_mixer(&mixer).volume = v as f32 / 100.0,

            PlaybackCommand::SetCrossfade(d) => lock_mixer(&mixer).set_crossfade(d),
        }
    }

    drop(stream);
}

// ── cpal stream ───────────────────────────────────────────────────────────────

fn build_stream(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    mixer:  Arc<Mutex<Mixer>>,
) -> anyhow::Result<cpal::Stream> {
    use cpal::traits::DeviceTrait;
    use cpal::SampleFormat;

    let cfg = config.config();

    let stream = match config.sample_format() {
        SampleFormat::F32 => {
            device.build_output_stream(
                &cfg,
                move |data: &mut [f32], _| lock_mixer(&mixer).fill(data),
                |e| tracing::error!("cpal error: {e}"),
                None,
            )?
        }
        SampleFormat::I16 => {
            let mut buf = Vec::new();
            device.build_output_stream(
                &cfg,
                move |data: &mut [i16], _| {
                    buf.resize(data.len(), 0.0);
                    lock_mixer(&mixer).fill(&mut buf);
                    for (d, f) in data.iter_mut().zip(&buf) {
                        *d = (f.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    }
                },
                |e| tracing::error!("cpal error: {e}"),
                None,
            )?
        }
        SampleFormat::U16 => {
            let mut buf = Vec::new();
            device.build_output_stream(
                &cfg,
                move |data: &mut [u16], _| {
                    buf.resize(data.len(), 0.0);
                    lock_mixer(&mixer).fill(&mut buf);
                    for (d, f) in data.iter_mut().zip(&buf) {
                        *d = ((f.clamp(-1.0, 1.0) + 1.0) * 0.5 * u16::MAX as f32) as u16;
                    }
                },
                |e| tracing::error!("cpal error: {e}"),
                None,
            )?
        }
        fmt => anyhow::bail!("unsupported sample format: {fmt:?}"),
    };

    Ok(stream)
}
