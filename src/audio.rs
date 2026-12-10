//! Live audio: a second ffmpeg process decodes the camera's audio track to raw PCM, and a
//! cpal output stream plays it. Only one camera is audible at a time, and nothing runs
//! until the user switches sound on.
use crate::{platform, stream};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longest backlog kept before the oldest sound is dropped (keeps lip-sync close to live).
const MAX_BACKLOG: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Starting,
    Playing,
    /// ffmpeg ended without delivering any sound.
    Silent,
    Failed(String),
}

type Ring = Arc<Mutex<VecDeque<f32>>>;

pub struct Audio {
    cancel: Arc<AtomicBool>,
    pub volume: Arc<AtomicU32>,
    pub state: Arc<Mutex<State>>,
    child: Arc<Mutex<Option<std::process::Child>>>,
}

/// Copy 16-bit little-endian PCM from `source` into `ring` as floats scaled by the volume.
/// Returns when the source ends or `cancel` is set; the result is the number of bytes read.
fn pump(mut source: impl Read, ring: &Ring, volume: &AtomicU32, cancel: &AtomicBool, limit: usize, first: impl Fn()) -> usize {
    let (mut buf, mut total, mut odd) = ([0u8; 4096], 0, None::<u8>);
    while !cancel.load(Ordering::Relaxed) {
        let Ok(n) = source.read(&mut buf) else { break };
        if n == 0 {
            break;
        }
        if total == 0 {
            first();
        }
        total += n;
        let gain = volume.load(Ordering::Relaxed) as f32 / 100.0 / 32768.0;
        let mut data: Vec<u8> = odd.take().into_iter().collect();
        data.extend_from_slice(&buf[..n]);
        let pairs = data.chunks_exact(2);
        // A trailing odd byte belongs to the next read.
        odd = pairs.remainder().first().copied();
        let mut queue = ring.lock().unwrap();
        queue.extend(pairs.map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 * gain));
        while queue.len() > limit {
            queue.pop_front();
        }
    }
    total
}

fn run_stream<T>(device: &cpal::Device, config: StreamConfig, ring: Ring) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            let mut queue = ring.lock().unwrap();
            for sample in out.iter_mut() {
                *sample = T::from_sample(queue.pop_front().unwrap_or(0.0));
            }
        },
        |_err| {},
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

impl Audio {
    /// `url`: the camera's RTSP address (or any file/URL ffmpeg can read, for tests).
    pub fn start(ffmpeg: &Path, url: &str, volume: u32, ctx: eframe::egui::Context) -> Self {
        let audio = Self {
            cancel: Default::default(),
            volume: Arc::new(AtomicU32::new(volume)),
            state: Arc::new(Mutex::new(State::Starting)),
            child: Default::default(),
        };
        let (cancel, volume, state, child) = (audio.cancel.clone(), audio.volume.clone(), audio.state.clone(), audio.child.clone());
        let (ffmpeg, url) = (ffmpeg.to_path_buf(), url.to_string());
        std::thread::spawn(move || {
            let set = |s: State| {
                *state.lock().unwrap() = s;
                ctx.request_repaint();
            };
            let host = cpal::default_host();
            let Some(device) = host.default_output_device() else { return set(State::Failed("no audio output device".into())) };
            let Ok(supported) = device.default_output_config() else { return set(State::Failed("audio device not usable".into())) };
            let format = supported.sample_format();
            let config: StreamConfig = supported.into();
            let (rate, channels) = (config.sample_rate, config.channels);
            let ring: Ring = Default::default();
            let player = match format {
                SampleFormat::F32 => run_stream::<f32>(&device, config, ring.clone()),
                SampleFormat::I16 => run_stream::<i16>(&device, config, ring.clone()),
                SampleFormat::U16 => run_stream::<u16>(&device, config, ring.clone()),
                SampleFormat::I32 => run_stream::<i32>(&device, config, ring.clone()),
                other => return set(State::Failed(format!("unsupported audio format {other}"))),
            };
            let Ok(_player) = player else { return set(State::Failed("could not open the audio device".into())) };

            let mut cmd = stream::command(&ffmpeg);
            if url.starts_with("rtsp") {
                cmd.args(["-fflags", "nobuffer", "-rtsp_transport", "tcp", "-timeout", "10000000"]);
            }
            cmd.args(["-i", &url, "-vn", "-f", "s16le", "-ac", &channels.to_string(), "-ar", &rate.to_string(), "pipe:1"])
                .stdout(Stdio::piped())
                .stdin(Stdio::null());
            let mut process = match platform::spawn(cmd) {
                Ok(p) => p,
                Err(e) => return set(State::Failed(e.to_string())),
            };
            platform::adopt(&process);
            let out = process.stdout.take().expect("stdout is piped");
            *child.lock().unwrap() = Some(process);
            let limit = (rate as f32 * f32::from(channels) * MAX_BACKLOG.as_secs_f32()) as usize;
            let got = pump(out, &ring, &volume, &cancel, limit, || set(State::Playing));
            if !cancel.load(Ordering::Relaxed) {
                set(if got == 0 { State::Silent } else { State::Failed("the audio stream ended".into()) });
            }
            // `_player` drops here and the device is released.
        });
        audio
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_pcm_with_volume_and_odd_chunks() {
        // Two samples (16384, -16384) delivered in three awkward pieces.
        let data: Vec<u8> = [16384i16, -16384].iter().flat_map(|s| s.to_le_bytes()).collect();
        struct Chunks(Vec<Vec<u8>>);
        impl Read for Chunks {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let piece = self.0.remove(0);
                buf[..piece.len()].copy_from_slice(&piece);
                Ok(piece.len())
            }
        }
        let source = Chunks(vec![data[..1].to_vec(), data[1..3].to_vec(), data[3..].to_vec()]);
        let ring: Ring = Default::default();
        let total = pump(source, &ring, &AtomicU32::new(50), &AtomicBool::new(false), 100, || {});
        assert_eq!(total, 4);
        let got: Vec<f32> = ring.lock().unwrap().iter().copied().collect();
        assert_eq!(got, vec![0.25, -0.25]);
    }

    #[test]
    fn backlog_is_capped() {
        let data = vec![0u8; 2000];
        let ring: Ring = Default::default();
        pump(&data[..], &ring, &AtomicU32::new(100), &AtomicBool::new(false), 100, || {});
        assert_eq!(ring.lock().unwrap().len(), 100);
    }

    /// End to end with the real sound card: a quiet one-second tone from a generated file.
    #[test]
    #[ignore]
    fn plays_a_tone_through_the_default_device() {
        let ffmpeg = stream::find_ffmpeg().expect("ffmpeg on PATH");
        let file = std::env::temp_dir().join("peeping_tone.wav");
        let made = std::process::Command::new(&ffmpeg)
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success());
        let audio = Audio::start(&ffmpeg, file.to_str().unwrap(), 5, eframe::egui::Context::default());
        let start = std::time::Instant::now();
        while audio.state() == State::Starting && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let seen = audio.state();
        std::thread::sleep(Duration::from_millis(1200));
        let _ = std::fs::remove_file(file);
        assert!(matches!(seen, State::Playing | State::Failed(_)), "state {seen:?}");
        assert_ne!(seen, State::Silent);
        println!("audio state: {seen:?}");
    }
}
