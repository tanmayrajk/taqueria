//! Linux implementation of the shared shell's frame and audio player.

use std::{
    io::Write,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub seq: u64,
}

struct Controls {
    play: bool,
    mute: bool,
    volume: f64,
    seek: Option<u64>,
}

struct Shared {
    controls: Mutex<Controls>,
    frame: Mutex<Option<Frame>>,
    sequence: AtomicU64,
    progress: Mutex<(u64, u64)>,
    ended: AtomicBool,
    failed: AtomicBool,
    stop: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,
}

enum Source {
    Cdn(String),
    Bundled(Vec<u8>),
    Local(Arc<tempfile::NamedTempFile>),
}

type Video = (u32, u32, Box<dyn Fn() + Send + Sync>);

static CDN_READS: AtomicUsize = AtomicUsize::new(0);

struct ReadSlot;
impl ReadSlot {
    fn try_acquire() -> Result<Self, String> {
        CDN_READS
            .try_update(Relaxed, Relaxed, |n| (n < 4).then_some(n + 1))
            .map_err(|_| "Too many media loads in progress")?;
        Ok(Self)
    }
}
impl Drop for ReadSlot {
    fn drop(&mut self) {
        CDN_READS.fetch_sub(1, Relaxed);
    }
}

impl Player {
    pub fn audio(url: &str, looping: bool) -> Result<Self, String> {
        super::cdn::validate(url)?;
        Self::start(Source::Cdn(url.into()), looping, None)
    }

    pub fn video(
        url: &str,
        width: u32,
        height: u32,
        looping: bool,
        on_frame: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        super::cdn::validate(url)?;
        let video = (
            width.clamp(16, 1280),
            height.clamp(16, 1280),
            Box::new(on_frame) as _,
        );
        Self::start(Source::Cdn(url.into()), looping, Some(video))
    }

    pub fn staged_video(
        file: Arc<tempfile::NamedTempFile>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let video = (
            width.clamp(16, 1280),
            height.clamp(16, 1280),
            Box::new(|| {}) as _,
        );
        Self::start(Source::Local(file), false, Some(video))
    }

    pub fn failed(&self) -> bool {
        self.shared.failed.load(Relaxed)
    }

    pub fn bundled(_: &str, bytes: &[u8], looping: bool) -> Result<Self, String> {
        Self::start(Source::Bundled(bytes.to_vec()), looping, None)
    }

    fn start(source: Source, looping: bool, video: Option<Video>) -> Result<Self, String> {
        static INIT: OnceLock<Result<(), String>> = OnceLock::new();
        INIT.get_or_init(|| gst::init().map_err(|err| err.to_string()))
            .clone()?;
        if gst::ElementFactory::find("playbin").is_none() {
            return Err("GStreamer playback plugins are not installed".into());
        }
        let shared = Arc::new(Shared {
            controls: Mutex::new(Controls {
                play: video.is_none(),
                mute: false,
                volume: 1.0,
                seek: None,
            }),
            frame: Mutex::new(None),
            sequence: AtomicU64::new(0),
            progress: Mutex::new((0, 0)),
            ended: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("taqueria-media".into())
            .spawn(move || {
                if run(source, looping, video, &worker).is_err() {
                    worker.failed.store(true, Relaxed);
                    // Avoid logging signed URLs or other data from GStreamer diagnostics.
                    eprintln!("[media] Linux player could not load this item");
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self { shared })
    }

    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.lock().unwrap().take()
    }
    pub fn frame_seq(&self) -> u64 {
        self.shared
            .sequence
            .load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn play(&self) {
        let mut controls = self.shared.controls.lock().unwrap();
        if self.shared.ended.swap(false, Relaxed) {
            controls.seek = Some(0);
        }
        controls.play = true;
    }
    pub fn pause(&self) {
        self.shared.controls.lock().unwrap().play = false;
    }
    pub fn is_playing(&self) -> bool {
        !self.shared.failed.load(Relaxed)
            && !self.ended()
            && self.shared.controls.lock().unwrap().play
    }
    pub fn set_muted(&self, muted: bool) {
        self.shared.controls.lock().unwrap().mute = muted;
    }
    pub fn is_muted(&self) -> bool {
        self.shared.controls.lock().unwrap().mute
    }
    pub fn set_volume(&self, volume: f32) {
        self.shared.controls.lock().unwrap().volume = f64::from(volume.clamp(0.0, 1.0));
    }
    pub fn seek(&self, ms: u64) {
        self.shared.ended.store(false, Relaxed);
        self.shared.controls.lock().unwrap().seek = Some(ms);
    }
    pub fn progress(&self) -> (u64, u64) {
        *self.shared.progress.lock().unwrap()
    }
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Relaxed) || self.shared.failed.load(Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}

struct Pipeline(gst::Element);
impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn run(
    source: Source,
    looping: bool,
    video: Option<Video>,
    shared: &Arc<Shared>,
) -> Result<(), String> {
    let source = match source {
        Source::Local(file) => return play_file(file.path(), looping, video, shared),
        source => source,
    };
    let mut file = tempfile::NamedTempFile::new().map_err(|err| err.to_string())?;
    match source {
        Source::Cdn(url) => {
            let _slot = ReadSlot::try_acquire()?;
            let mut output = CancelWriter {
                file: file.as_file_mut(),
                stop: &shared.stop,
            };
            let result = super::cdn::download(&url, &mut output, |_| {});
            if shared.stop.load(Relaxed) {
                return Ok(());
            }
            result?;
        }
        Source::Bundled(bytes) => file.write_all(&bytes).map_err(|err| err.to_string())?,
        Source::Local(_) => unreachable!(),
    }
    if shared.stop.load(Relaxed) {
        return Ok(());
    }
    check_media(file.as_file_mut())?;
    play_file(file.path(), looping, video, shared)
}

struct CancelWriter<'a> {
    file: &'a mut std::fs::File,
    stop: &'a AtomicBool,
}
impl Write for CancelWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.stop.load(Relaxed) {
            return Err(std::io::Error::other("Media closed"));
        }
        self.file.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn check_media(file: &mut std::fs::File) -> Result<(), String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut magic = [0; 12];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut magic))
        .map_err(|_| "Media file is too short")?;
    // Don't pass network playlists or other arbitrary files to playbin.
    if &magic[4..8] == b"ftyp"
        || &magic[..4] == b"OggS"
        || &magic[..3] == b"ID3"
        || (magic[0] == 0xff && magic[1] & 0xe0 == 0xe0)
        || (&magic[..4] == b"RIFF" && &magic[8..] == b"WAVE")
    {
        Ok(())
    } else {
        Err("Unsupported media format".into())
    }
}

fn play_file(
    path: &std::path::Path,
    looping: bool,
    video: Option<Video>,
    shared: &Arc<Shared>,
) -> Result<(), String> {
    let uri = url::Url::from_file_path(path).map_err(|_| "Invalid local media path")?;
    let pipeline = Pipeline(
        gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|err| err.to_string())?,
    );
    let player = &pipeline.0;
    let bus = player.bus().ok_or("Missing playback bus")?;
    if let Some((_width, _height, on_frame)) = video {
        // Leave width/height unconstrained so playbin's videoscale never pads black side bars
        // onto portrait videos; callers fit frames on the GPU with ObjectFit.
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .build();
        let sink = gst_app::AppSink::builder()
            .caps(&caps)
            .max_buffers(1)
            .sync(true)
            .build();
        let capture = {
            let shared = shared.clone();
            Arc::new(move |sample| {
                if let Some((width, height, pixels)) = frame_pixels(sample) {
                    let mut frame = shared.frame.lock().unwrap();
                    let seq = shared.sequence.load(Relaxed) + 1;
                    *frame = Some(Frame {
                        width,
                        height,
                        bgra: pixels,
                        seq,
                    });
                    shared
                        .sequence
                        .store(seq, std::sync::atomic::Ordering::Release);
                    drop(frame);
                    on_frame();
                }
                Ok(gst::FlowSuccess::Ok)
            })
        };
        let preroll = capture.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_preroll(move |sink| {
                    preroll(sink.pull_preroll().map_err(|_| gst::FlowError::Flushing)?)
                })
                .new_sample(move |sink| {
                    capture(sink.pull_sample().map_err(|_| gst::FlowError::Flushing)?)
                })
                .build(),
        );
        player.set_property("video-sink", &sink);
    } else {
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build()
            .map_err(|err| err.to_string())?;
        player.set_property("video-sink", &sink);
    }
    let mut last = (None, None, None);
    // An initial preroll may not be seekable yet. Keep a requested position until it is.
    let mut seek = None;
    while !shared.stop.load(Relaxed) {
        let (play, mute, volume) = {
            let mut controls = shared.controls.lock().unwrap();
            if let Some(position) = controls.seek.take() {
                seek = Some(position);
            }
            (controls.play, controls.mute, controls.volume)
        };
        if last.1 != Some(mute) {
            player.set_property("mute", mute);
        }
        if last.2 != Some(volume) {
            player.set_property("volume", volume);
        }
        if last.0 != Some(play) {
            player
                .set_state(if play {
                    gst::State::Playing
                } else {
                    gst::State::Paused
                })
                .map_err(|err| err.to_string())?;
        }
        last = (Some(play), Some(mute), Some(volume));
        if let Some(position) = seek {
            if player
                .seek_simple(
                    gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                    gst::ClockTime::from_mseconds(position.min(u64::MAX / 1_000_000 - 1)),
                )
                .is_ok()
            {
                seek = None;
            }
        }
        // Always sleep when paused, and bound the per-iteration bus wait.
        if let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(35)) {
            match message.view() {
                gst::MessageView::Error(_) => return Err("GStreamer playback error".into()),
                gst::MessageView::Eos(_) => {
                    if looping {
                        seek = Some(0);
                    } else {
                        shared.controls.lock().unwrap().play = false;
                        shared.ended.store(true, Relaxed);
                    }
                }
                _ => {}
            }
        }
        let duration = player
            .query_duration::<gst::ClockTime>()
            .map_or(0, |t| t.mseconds());
        let pos = player
            .query_position::<gst::ClockTime>()
            .map_or(0, |t| t.mseconds());
        *shared.progress.lock().unwrap() = (pos, duration);
    }
    Ok(())
}

fn frame_pixels(sample: gst::Sample) -> Option<(u32, u32, Vec<u8>)> {
    use gst_video::prelude::*;
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let (width, height) = (info.width(), info.height());
    if width == 0 || height == 0 || info.format() != gst_video::VideoFormat::Bgra {
        return None;
    }
    let stride = usize::try_from(*frame.plane_stride().first()?).ok()?;
    let row_bytes = width as usize * 4;
    let plane = frame.plane_data(0).ok()?;
    if stride < row_bytes || plane.len() < stride.checked_mul(height as usize - 1)? + row_bytes {
        return None;
    }
    let mut pixels = Vec::with_capacity(row_bytes * height as usize);
    for row in 0..height as usize {
        pixels.extend_from_slice(&plane[row * stride..row * stride + row_bytes]);
    }
    Some((width, height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn staged_player_prerolls_and_plays_synthetic_mp4() {
        gst::init().unwrap();
        if [
            "x264enc",
            "videotestsrc",
            "mp4mux",
            "qtdemux",
            "avdec_h264",
            "playbin",
        ]
        .iter()
        .any(|name| gst::ElementFactory::find(name).is_none())
        {
            eprintln!("Skipping H.264 smoke test: GStreamer test codecs unavailable");
            return;
        }
        let file = Arc::new(tempfile::NamedTempFile::new().unwrap());
        let fixture = gst::parse::launch("videotestsrc pattern=red num-buffers=8 ! video/x-raw,width=96,height=64,framerate=10/1 ! x264enc ! mp4mux ! filesink name=destination").unwrap();
        let fixture = Pipeline(fixture);
        fixture
            .0
            .downcast_ref::<gst::Pipeline>()
            .unwrap()
            .by_name("destination")
            .unwrap()
            .set_property("location", file.path().to_str().unwrap());
        fixture.0.set_state(gst::State::Playing).unwrap();
        let event = fixture
            .0
            .bus()
            .unwrap()
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .unwrap();
        assert!(matches!(event.view(), gst::MessageView::Eos(_)));
        drop(fixture);
        let player = Player::staged_video(file, 96, 64).unwrap();
        let wait = |done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !done() && !player.failed() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!player.failed());
            assert!(done());
        };
        wait(&|| player.frame_seq() > 0);
        assert!(!player.is_playing());
        let first = player.take_frame().unwrap();
        assert_eq!(
            (first.width, first.height, first.bgra.len()),
            (96, 64, 96 * 64 * 4)
        );
        assert!(first.bgra[2] >= 200 && first.bgra[0] <= 40);
        player.play();
        wait(&|| player.ended());
        assert!(!player.is_playing());
        player.play();
        wait(&|| player.frame_seq() > 9);
    }

    #[test]
    fn staged_player_pauses_and_resumes_mid_playback_with_audio() {
        gst::init().unwrap();
        if [
            "x264enc",
            "videotestsrc",
            "audiotestsrc",
            "mp4mux",
            "qtdemux",
            "avdec_h264",
            "playbin",
        ]
        .iter()
        .any(|name| gst::ElementFactory::find(name).is_none())
        {
            eprintln!("Skipping A/V pause-resume test: GStreamer test codecs unavailable");
            return;
        }
        let audio_enc = ["avenc_aac", "voaacenc", "faac"]
            .into_iter()
            .find(|name| gst::ElementFactory::find(name).is_some());
        let Some(audio_enc) = audio_enc else {
            eprintln!("Skipping A/V pause-resume test: no AAC encoder available");
            return;
        };
        let file = Arc::new(tempfile::NamedTempFile::new().unwrap());
        let desc = format!(
            "videotestsrc pattern=ball num-buffers=45 ! video/x-raw,width=96,height=64,framerate=15/1 ! x264enc ! queue ! mp4mux name=mux ! filesink name=destination \
             audiotestsrc num-buffers=150 ! audioconvert ! {audio_enc} ! queue ! mux."
        );
        let fixture = Pipeline(gst::parse::launch(&desc).unwrap());
        fixture
            .0
            .downcast_ref::<gst::Pipeline>()
            .unwrap()
            .by_name("destination")
            .unwrap()
            .set_property("location", file.path().to_str().unwrap());
        fixture.0.set_state(gst::State::Playing).unwrap();
        let event = fixture
            .0
            .bus()
            .unwrap()
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .unwrap();
        assert!(matches!(event.view(), gst::MessageView::Eos(_)));
        drop(fixture);

        let player = Player::staged_video(file, 96, 64).unwrap();
        player.set_muted(true);
        let wait = |done: &dyn Fn() -> bool, msg: &str| {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !done() && !player.failed() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!player.failed(), "player failed: {msg}");
            assert!(done(), "timed out: {msg}");
        };
        wait(&|| player.frame_seq() > 0, "preroll");
        player.play();
        wait(&|| player.progress().0 >= 400, "initial playback");
        player.pause();
        std::thread::sleep(Duration::from_millis(250));
        let paused_pos = player.progress().0;
        let paused_seq = player.frame_seq();
        std::thread::sleep(Duration::from_millis(350));
        assert!(
            player.progress().0 <= paused_pos + 100,
            "advanced too much while paused: {paused_pos} -> {}",
            player.progress().0
        );
        player.play();
        wait(
            &|| player.progress().0 >= paused_pos + 400 && player.frame_seq() > paused_seq + 2,
            "resume after pause",
        );
    }
}
