//! Audio recorder core plugin: microphone capture to a WAV attachment.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::{Arc, Mutex};

/// A running recording from the default input device.
pub struct Recorder {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<i16>>>,
    rate: u32,
    channels: u16,
}

impl Recorder {
    /// Start recording from the default microphone. Errors are user-facing
    /// messages ("No microphone is connected." when there is none).
    pub fn start() -> Result<Recorder, String> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("No microphone is connected.")?;
        let cfg = device.default_input_config().map_err(|_| "No microphone is connected.".to_string())?;
        let samples = Arc::new(Mutex::new(Vec::new()));
        let config = cfg.config();
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, &samples),
            cpal::SampleFormat::F64 => build::<f64>(&device, &config, &samples),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, &samples),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, &samples),
            cpal::SampleFormat::I8 => build::<i8>(&device, &config, &samples),
            cpal::SampleFormat::U16 => build::<u16>(&device, &config, &samples),
            cpal::SampleFormat::U8 => build::<u8>(&device, &config, &samples),
            f => return Err(format!("Unsupported microphone sample format {f:?}.")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Recorder { stream, samples, rate: config.sample_rate, channels: config.channels })
    }

    /// Stop and return the recording as a WAV file.
    pub fn stop(self) -> Vec<u8> {
        drop(self.stream);
        let s = self.samples.lock().map(|s| s.clone()).unwrap_or_default();
        wav(&s, self.rate, self.channels)
    }
}

fn build<T: SizedSample>(device: &cpal::Device, config: &cpal::StreamConfig, out: &Arc<Mutex<Vec<i16>>>) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    i16: FromSample<T>,
{
    let out = out.clone();
    device.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _| {
            if let Ok(mut v) = out.lock() {
                v.extend(data.iter().map(|s| s.to_sample::<i16>()));
            }
        },
        |e| eprintln!("audio recorder: {e}"),
        None,
    )
}

/// 16-bit PCM WAV bytes.
pub fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    #[test]
    fn wav_header() {
        let w = super::wav(&[0, 1, -1], 48000, 1);
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 42);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 48000);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 96000);
        assert_eq!(&w[44..], [0, 0, 1, 0, 0xff, 0xff]);
    }
}
