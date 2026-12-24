//! Speech playback through the default output device, with a loudness signal for lip-sync.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

struct Queue {
    /// Multiplier for the samples, see [`gain`].
    gain: f32,
    samples: VecDeque<f32>,
    /// Sample rate of the open device; 0 while it is closed.
    rate: u32,
    /// Segments that arrived while the device was closed.
    waiting: Vec<(Vec<f32>, u32)>,
    level: f32,
    /// Bumped by `stop`; audio made for an older generation is dropped.
    generation: u64,
}

impl Default for Queue {
    fn default() -> Self {
        Self { gain: 1.0, samples: VecDeque::new(), rate: 0, waiting: vec![], level: 0.0, generation: 0 }
    }
}

/// The ear hears loudness on a curve: squaring makes the middle of the slider sound like half.
fn gain(volume: f32) -> f32 {
    if volume.is_finite() { volume.clamp(0.0, 1.0).powi(2) } else { 1.0 }
}

struct Inner {
    queue: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Clone)]
pub struct Player(Arc<Inner>);

impl Player {
    /// `on_level` gets the loudness (0..1) about 30 times a second while speech plays, then 0.
    pub fn start(on_level: impl Fn(f32) + Send + 'static) -> Self {
        let inner = Arc::new(Inner { queue: Mutex::default(), wake: Condvar::new() });
        let shared = inner.clone();
        thread::Builder::new()
            .name("lumi-audio".into())
            .spawn(move || loop {
                {
                    let mut q = shared.queue.lock().unwrap();
                    while q.waiting.is_empty() {
                        q = shared.wake.wait(q).unwrap();
                    }
                }
                // The device is opened per utterance, so a newly chosen output is picked up.
                if let Err(e) = play(&shared, &on_level) {
                    eprintln!("audio output: {e}");
                    let mut q = shared.queue.lock().unwrap();
                    q.waiting.clear();
                    q.samples.clear();
                    q.rate = 0;
                }
                on_level(0.0);
            })
            .expect("failed to start audio thread");
        Self(inner)
    }

    pub fn generation(&self) -> u64 {
        self.0.queue.lock().unwrap().generation
    }

    pub fn is_playing(&self) -> bool {
        self.0.queue.lock().unwrap().rate != 0
    }

    /// Sets the loudness (0..1); speech already playing changes at once.
    pub fn set_volume(&self, volume: f32) {
        self.0.queue.lock().unwrap().gain = gain(volume);
    }

    /// Silences everything queued and invalidates speech still being synthesized.
    pub fn stop(&self) {
        let mut q = self.0.queue.lock().unwrap();
        q.generation += 1;
        q.samples.clear();
        q.waiting.clear();
    }

    pub fn push(&self, generation: u64, samples: Vec<f32>, rate: u32) {
        let mut q = self.0.queue.lock().unwrap();
        if q.generation != generation || samples.is_empty() || rate == 0 {
            return;
        }
        if q.rate == 0 {
            q.waiting.push((samples, rate));
            self.0.wake.notify_one();
        } else {
            let device_rate = q.rate;
            q.samples.extend(super::recorder::resample(&samples, rate, device_rate));
        }
    }
}

fn play(shared: &Arc<Inner>, on_level: &impl Fn(f32)) -> Result<(), String> {
    let device = cpal::default_host().default_output_device().ok_or("нет устройства вывода звука")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate().0;
    let format = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, shared.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, shared.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, shared.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, shared.clone()),
        other => return Err(format!("формат {other} не поддерживается")),
    }
    .map_err(|e| e.to_string())?;
    {
        let mut q = shared.queue.lock().unwrap();
        q.rate = rate;
        for (samples, from) in std::mem::take(&mut q.waiting) {
            q.samples.extend(super::recorder::resample(&samples, from, rate));
        }
    }
    stream.play().map_err(|e| e.to_string())?;

    let mut idle_since: Option<Instant> = None;
    loop {
        thread::sleep(Duration::from_millis(33));
        let mut q = shared.queue.lock().unwrap();
        if q.samples.is_empty() {
            q.level = 0.0;
            // Long enough for the device buffer to drain and the next sentence to arrive.
            if idle_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(1500) {
                q.rate = 0;
                return Ok(());
            }
        } else {
            idle_since = None;
        }
        let level = q.level;
        drop(q);
        on_level(level);
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Inner>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            let mut q = shared.queue.lock().unwrap();
            let gain = q.gain;
            // Measured before the volume, so quiet speech still moves the lips.
            let mut energy = 0.0f32;
            let frames = (out.len() / channels).max(1);
            for frame in out.chunks_mut(channels) {
                let s = q.samples.pop_front().unwrap_or(0.0);
                energy += s * s;
                frame.fill(T::from_sample(s * gain));
            }
            // Ordinary speech has an RMS around 0.05-0.2; scale that to most of 0..1.
            let loud = ((energy / frames as f32).sqrt() * 6.0).min(1.0);
            q.level = q.level * 0.4 + loud * 0.6;
        },
        |err| eprintln!("audio output stream: {err}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_follows_hearing_and_stays_in_range() {
        assert_eq!([0.0, 0.5, 1.0, 7.0, -1.0].map(gain), [0.0, 0.25, 1.0, 1.0, 0.0]);
        assert_eq!(gain(f32::NAN), 1.0);
    }

    /// Plays an inaudibly quiet tone on the default device: `cargo test -- --ignored quiet_tone`.
    #[test]
    #[ignore]
    fn quiet_tone_reaches_the_device() {
        let peak = Arc::new(Mutex::new((0.0f32, false)));
        let seen = peak.clone();
        let player = Player::start(move |l| {
            let mut p = seen.lock().unwrap();
            *p = (p.0.max(l), l == 0.0);
        });
        let tone = |ms: u32| (0..22_050 * ms / 1000).map(|i| (i as f32 * 0.1).sin() * 0.001).collect::<Vec<_>>();
        player.push(player.generation(), tone(400), 22_050);
        thread::sleep(Duration::from_millis(900));
        assert!(peak.lock().unwrap().0 > 0.001, "nothing was played");
        // A stopped reply is silent, and its late sentences are ignored.
        let old = player.generation();
        player.push(old, tone(5000), 22_050);
        player.stop();
        player.push(old, tone(5000), 22_050);
        thread::sleep(Duration::from_millis(300));
        assert!(peak.lock().unwrap().1, "still playing after stop");
    }
}
