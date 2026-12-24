//! Microphone capture on a dedicated thread (cpal streams are not `Send` on Windows).

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
};

pub struct Captured {
    /// Mono samples in [-1, 1].
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub struct Recording {
    stop: mpsc::Sender<()>,
    done: mpsc::Receiver<Result<Captured, String>>,
}

impl Recording {
    /// Starts capturing from the default input device; stops by itself after `max_secs`.
    pub fn start(max_secs: u32) -> Result<Self, String> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();

        thread::Builder::new()
            .name("lumi-mic".into())
            .spawn(move || {
                let result = capture(max_secs, &ready_tx, &stop_rx);
                if let Err(e) = &result {
                    // Unblocks `start` if the failure happened before the stream was running.
                    let _ = ready_tx.send(Err(e.clone()));
                }
                let _ = done_tx.send(result);
            })
            .map_err(|e| e.to_string())?;

        ready_rx.recv().map_err(|_| "Поток микрофона завершился неожиданно".to_string())??;
        Ok(Self { stop: stop_tx, done: done_rx })
    }

    /// Stops capturing and returns what was recorded.
    pub fn finish(self) -> Result<Captured, String> {
        let _ = self.stop.send(());
        self.done.recv().map_err(|_| "Поток микрофона завершился неожиданно".to_string())?
    }
}

fn capture(
    max_secs: u32,
    ready: &mpsc::Sender<Result<(), String>>,
    stop: &mpsc::Receiver<()>,
) -> Result<Captured, String> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("Микрофон не найден. Подключите его и выберите устройством записи по умолчанию в Windows.")?;
    let config = device.default_input_config().map_err(|e| format!("Микрофон недоступен: {e}"))?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as usize;
    let max_samples = sample_rate as usize * max_secs as usize;
    let buffer = Arc::new(Mutex::new(Vec::<f32>::with_capacity(sample_rate as usize * 10)));

    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config.into(), channels, max_samples, &buffer, |s| s),
        SampleFormat::I16 => build::<i16>(&device, &config.into(), channels, max_samples, &buffer, |s| s as f32 / 32768.0),
        SampleFormat::U16 => {
            build::<u16>(&device, &config.into(), channels, max_samples, &buffer, |s| (s as f32 - 32768.0) / 32768.0)
        }
        SampleFormat::I32 => {
            build::<i32>(&device, &config.into(), channels, max_samples, &buffer, |s| s as f32 / 2_147_483_648.0)
        }
        other => return Err(format!("Формат микрофона {other} не поддерживается")),
    }
    .map_err(|e| format!("Не удалось открыть микрофон: {e}"))?;
    stream.play().map_err(|e| format!("Не удалось включить микрофон: {e}"))?;
    let _ = ready.send(Ok(()));

    let _ = stop.recv();
    drop(stream);
    let samples = std::mem::take(&mut *buffer.lock().expect("mic buffer poisoned"));
    Ok(Captured { samples, sample_rate })
}

fn build<T: SizedSample + Send + 'static>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    max_samples: usize,
    buffer: &Arc<Mutex<Vec<f32>>>,
    to_f32: fn(T) -> f32,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let buffer = Arc::clone(buffer);
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mut buf = buffer.lock().expect("mic buffer poisoned");
            for frame in data.chunks(channels) {
                if buf.len() >= max_samples {
                    return;
                }
                let sum: f32 = frame.iter().map(|&s| to_f32(s)).sum();
                buf.push(sum / frame.len() as f32);
            }
        },
        |err| eprintln!("microphone stream error: {err}"),
        None,
    )
}

/// Linear-interpolation resampler; adequate for speech fed to Whisper.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let out_len = (input.len() as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let a = input[idx.min(input.len() - 1)];
            let b = input[(idx + 1).min(input.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_changes_length_by_ratio() {
        let input = vec![0.0f32; 48_000];
        assert_eq!(resample(&input, 48_000, 16_000).len(), 16_000);
        assert_eq!(resample(&input[..44_100], 44_100, 16_000).len(), 16_000);
    }

    #[test]
    fn resample_keeps_a_ramp_linear() {
        let input: Vec<f32> = (0..9).map(|i| i as f32).collect();
        let out = resample(&input, 3, 1);
        assert_eq!(out, vec![0.0, 3.0, 6.0]);
    }

    #[test]
    fn resample_identity_and_empty() {
        assert_eq!(resample(&[0.5, -0.5], 16_000, 16_000), vec![0.5, -0.5]);
        assert!(resample(&[], 48_000, 16_000).is_empty());
    }
}
