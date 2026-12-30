//! Linux microphone capture and video thumbnails for the shared desktop shell.

use std::{
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use tempfile::NamedTempFile;

use super::media::{Frame, Player};

pub const WAVE_RATE: f32 = 10.0;
const RATE: usize = 24_000;
const PER_BAR: usize = RATE / WAVE_RATE as usize;
const MAX_SECONDS: u64 = 300;

pub struct VoiceClip {
    pub m4a: Vec<u8>,
    pub amplitudes: Vec<f32>,
    pub duration_ms: u64,
}

pub struct Recorder {
    command: mpsc::Sender<bool>,
    worker: Option<JoinHandle<Result<VoiceClip, String>>>,
    started: Instant,
}

#[derive(Default)]
struct Wave {
    count: usize,
    energy: f32,
    samples: usize,
    bars: Vec<f32>,
}

impl Wave {
    fn add(&mut self, pcm: &[u8]) {
        for bytes in pcm
            .chunks_exact(2)
            .take(RATE * MAX_SECONDS as usize - self.samples)
        {
            let sample = i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.0;
            self.energy += sample * sample;
            self.count += 1;
            self.samples += 1;
            if self.count == PER_BAR {
                self.push_bar();
            }
        }
    }

    fn push_bar(&mut self) {
        if self.count > 0 {
            self.bars.push((self.energy / self.count as f32).sqrt());
            self.count = 0;
            self.energy = 0.0;
        }
    }

    fn finish(&mut self) -> (Vec<f32>, u64) {
        self.push_bar();
        let mut bars = std::mem::take(&mut self.bars);
        let max = bars.iter().copied().fold(0.0_f32, f32::max);
        if max > 0.0 {
            bars.iter_mut().for_each(|bar| *bar /= max);
        }
        (bars, (self.samples as u64 * 1000) / RATE as u64)
    }
}

struct Capture(gst::Pipeline);
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

impl Recorder {
    pub fn start() -> Result<Self, String> {
        Self::with_source("autoaudiosrc")
    }

    fn with_source(source: &'static str) -> Result<Self, String> {
        gst::init().map_err(|err| err.to_string())?;
        let file = NamedTempFile::new().map_err(|_| "Couldn’t create a private recording file")?;
        let description = format!(
            "{source} ! audioconvert ! audioresample ! \
          audio/x-raw,format=S16LE,channels=1,rate={RATE} ! tee name=pcm \
          pcm. ! queue ! appsink name=wave sync=false \
          pcm. ! queue ! audioconvert ! avenc_aac bitrate=64000 ! aacparse ! mp4mux ! filesink name=output"
        );
        let capture = gst::parse::launch(&description)
            .map_err(|_| "Missing GStreamer microphone or AAC encoding plugins")?;
        let capture = Capture(
            capture
                .downcast::<gst::Pipeline>()
                .map_err(|_| "Couldn’t create recorder pipeline")?,
        );
        let sink = capture
            .0
            .by_name("wave")
            .ok_or("Missing waveform sink")?
            .downcast::<gst_app::AppSink>()
            .map_err(|_| "Invalid waveform sink")?;
        capture
            .0
            .by_name("output")
            .ok_or("Missing recording output")?
            .set_property(
                "location",
                file.path().to_str().ok_or("Unsupported recording path")?,
            );
        let wave = Arc::new(Mutex::new(Wave::default()));
        let for_callback = wave.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Flushing)?;
                    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let data = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                    for_callback.lock().unwrap().add(data.as_slice());
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let bus = capture.0.bus().ok_or("Missing recorder bus")?;
        capture
            .0
            .set_state(gst::State::Playing)
            .map_err(|_| "Couldn’t start microphone")?;
        let (result, state, _) = capture.0.state(gst::ClockTime::from_seconds(3));
        if result.is_err() || state < gst::State::Paused {
            return Err("Couldn’t access the default microphone".into());
        }
        let (command, rx) = mpsc::channel();
        let started = Instant::now();
        let worker = thread::Builder::new()
            .name("taqueria-recording".into())
            .spawn(move || {
                match rx.recv_timeout(Duration::from_secs(MAX_SECONDS)) {
                    Ok(true) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    _ => return Err("Recording canceled".into()),
                }
                if !capture.0.send_event(gst::event::Eos::new()) {
                    return Err("Couldn’t finish recording".into());
                }
                let message = bus.timed_pop_filtered(
                    gst::ClockTime::from_seconds(5),
                    &[gst::MessageType::Eos, gst::MessageType::Error],
                );
                if !message.is_some_and(|msg| matches!(msg.view(), gst::MessageView::Eos(_))) {
                    return Err("Couldn’t encode recording".into());
                }
                drop(capture);
                let (amplitudes, duration_ms) = wave.lock().unwrap().finish();
                let m4a = std::fs::read(file.path()).map_err(|_| "Couldn’t read recording")?;
                if duration_ms == 0 || m4a.get(4..8) != Some(b"ftyp") {
                    return Err("Recording contains no usable audio".into());
                }
                Ok(VoiceClip {
                    m4a,
                    amplitudes,
                    duration_ms,
                })
            })
            .map_err(|_| "Couldn’t start recording worker")?;
        Ok(Self {
            command,
            worker: Some(worker),
            started,
        })
    }

    pub fn elapsed_ms(&self) -> u64 {
        (self.started.elapsed().as_millis() as u64).min(MAX_SECONDS * 1000)
    }

    pub fn finish(mut self) -> Result<VoiceClip, String> {
        let _ = self.command.send(true);
        self.worker
            .take()
            .ok_or("Recording already finished")?
            .join()
            .map_err(|_| "Recording worker stopped")?
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.command.send(false);
    }
}

pub fn thumbnail(url: &str, side: u32) -> Result<Frame, String> {
    thumbnail_with_aspect(url, side, (0, 0))
}

pub fn thumbnail_with_aspect(url: &str, side: u32, dimensions: (u32, u32)) -> Result<Frame, String> {
    let side = side.clamp(16, 512);
    let (width, height) = thumbnail_size(side, dimensions);
    let player = Player::video(url, width, height, false, || {})?;
    let deadline = Instant::now() + Duration::from_secs(7);
    while Instant::now() < deadline && !player.failed() {
        if let Some(frame) = player.take_frame() {
            return Ok(frame);
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err("Couldn’t decode the video thumbnail".into())
}

fn thumbnail_size(side: u32, (w, h): (u32, u32)) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (side, side);
    }
    let scale = f64::from(side) / f64::from(w.max(h));
    let fit = |n| ((f64::from(n) * scale).round() as u32).clamp(16, side);
    (fit(w), fit(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_dimensions_follow_source_aspect() {
        assert_eq!(thumbnail_size(160, (640, 360)), (160, 90));
        assert_eq!(thumbnail_size(160, (360, 640)), (90, 160));
        assert_eq!(thumbnail_size(160, (0, 640)), (160, 160));
    }

    #[test]
    fn silence_and_loudness_have_bounded_waveform() {
        let mut wave = Wave::default();
        wave.add(&vec![0; PER_BAR * 2]);
        wave.add(&[0, 64].repeat(PER_BAR));
        let (bars, ms) = wave.finish();
        assert_eq!(bars, vec![0.0, 1.0]);
        assert_eq!(ms, 200);
    }

    #[test]
    fn synthetic_tone_encodes_to_m4a_without_microphone() {
        gst::init().unwrap();
        if ["audiotestsrc", "avenc_aac", "aacparse", "mp4mux"]
            .iter()
            .any(|name| gst::ElementFactory::find(name).is_none())
        {
            eprintln!("Skipping AAC smoke test: GStreamer test codecs unavailable");
            return;
        }
        let recorder = Recorder::with_source("audiotestsrc is-live=true wave=sine").unwrap();
        thread::sleep(Duration::from_millis(350));
        let clip = recorder.finish().unwrap();
        assert_eq!(&clip.m4a[4..8], b"ftyp");
        assert!(clip.duration_ms >= 150);
        assert!(clip.amplitudes.len() >= 2 && clip.amplitudes.contains(&1.0));
    }
}
