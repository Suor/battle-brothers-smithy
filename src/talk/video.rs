//! Frames: made smaller, packed by H.264 and back.
use super::net::{Net, Reel, Video};
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::{Image, ImageRef},
};
use openh264::{
    OpenH264API, Timestamp,
    decoder::Decoder,
    encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, UsageType},
    formats::{BgraSliceU8, RgbaSliceU8, YUVBuffer, YUVSource},
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

pub const FPS: u32 = 30;
const STEP: Duration = Duration::from_millis(1000 / FPS as u64);
/// A still picture is sent so often, to get clear and to be seen by who has just come.
const STILL: Duration = Duration::from_millis(200);
/// Frames later than this are a sign the network has more than it can carry.
const LATE: Duration = Duration::from_millis(250);

/// As the system gave it, 4 bytes for a pixel.
#[derive(Clone)]
pub struct Shot {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Blue first.
    pub is_bgr: bool,
}

/// Holds the last one put, until it is taken.
pub struct Slot<T> {
    place: Mutex<Option<T>>,
    put: Condvar,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self { place: Mutex::new(None), put: Condvar::new() }
    }
}

impl<T> Slot<T> {
    pub fn put(&self, it: T) {
        *self.place.lock().unwrap() = Some(it);
        self.put.notify_all();
    }

    pub fn take(&self, wait: Duration) -> Option<T> {
        let place = self.place.lock().unwrap();
        self.put.wait_timeout_while(place, wait, |p| p.is_none()).unwrap().0.take()
    }
}

/// What a kind of video is packed by.
struct Measure {
    /// The largest it is sent in, and when the network is slow.
    size: (u32, u32),
    small: (u32, u32),
    /// Bits a second.
    most: u32,
    least: u32,
}

fn measure(video: Video) -> Measure {
    match video {
        Video::Screen => Measure {
            size: (1920, 1080),
            small: (1280, 720),
            most: 8_000_000,
            least: 400_000,
        },
        Video::Camera => Measure {
            size: (640, 480),
            small: (320, 240),
            most: 700_000,
            least: 120_000,
        },
    }
}

/// The largest within `most` of the same shape, with even sides; never larger than it is.
pub fn fit((w, h): (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let scale = (most.0 as f64 / w as f64).min(most.1 as f64 / h as f64).min(1.0);
    let even = |n: u32| ((n as f64 * scale / 2.0).round() as u32 * 2).max(16);
    (even(w), even(h))
}

#[derive(Default)]
pub struct Scaler(Resizer);

impl Scaler {
    pub fn scale(&mut self, data: &[u8], from: (u32, u32), to: (u32, u32), out: &mut [u8]) {
        if from == to {
            out.copy_from_slice(data);
            return;
        }
        let source = ImageRef::new(from.0, from.1, data, PixelType::U8x4).unwrap();
        let mut target = Image::from_slice_u8(to.0, to.1, out, PixelType::U8x4).unwrap();
        let how = ResizeOptions::new()
            .use_alpha(false)
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        self.0.resize(&source, &mut target, &how).unwrap();
    }
}

fn encoder(video: Video, bits: u32) -> Option<Encoder> {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bits))
        .max_frame_rate(FrameRate::from_hz(FPS as f32))
        .usage_type(UsageType::CameraVideoRealTime)
        // None goes missing, so only the first has to be whole.
        .intra_frame_period(IntraFramePeriod::from_num_frames(0))
        .num_threads(if video == Video::Screen { 4 } else { 1 });
    Encoder::with_api_config(OpenH264API::from_source(), config).ok()
}

/// Bits a second by how the frames come.
struct Pace {
    bits: u32,
    most: u32,
    least: u32,
    changed: Instant,
}

impl Pace {
    /// Whether to send a frame now, and whether `bits` have changed.
    fn step(&mut self, lag: Duration, now: Instant) -> (bool, bool) {
        let before = self.bits;
        let since = now - self.changed;
        if lag > LATE {
            if since > Duration::from_millis(700) {
                self.bits = (self.bits * 7 / 10).max(self.least);
                self.changed = now;
            }
        } else if since > Duration::from_secs(2) {
            self.bits = (self.bits * 115 / 100).min(self.most);
            self.changed = now;
        }
        (lag <= LATE, self.bits != before)
    }
}

/// Packs and sends what is put into `shots` until `stop`.
pub fn send(net: Net, video: Video, shots: Arc<Slot<Shot>>, stop: Arc<AtomicBool>) {
    let m = measure(video);
    let mut scaler = Scaler::default();
    let mut line: Option<(u64, Reel, Encoder)> = None;
    let mut small = false;
    let mut shot = None;
    let mut buffer = vec![];
    let mut yuv = YUVBuffer::new(16, 16);
    let start = Instant::now();
    let mut pace = Pace { bits: m.most / 2, most: m.most, least: m.least, changed: start };
    #[cfg(feature = "trial")]
    let mut meter = super::trial::Meter::new(format!("sent {video:?}"));
    while !stop.load(Relaxed) {
        let began = Instant::now();
        if let Some(new) = shots.take(STILL) {
            shot = Some(new);
        }
        let id = net.id();
        if line.as_ref().is_some_and(|l| l.0 != id) {
            line = None;
        }
        let Some(shot) = &shot else { continue };
        if line.is_none() {
            pace = Pace { bits: m.most / 2, changed: began, ..pace };
            let made = net.reel(video).zip(encoder(video, pace.bits));
            line = made.map(|(reel, encoder)| (id, reel, encoder));
        }
        let Some((_, reel, encoder)) = &mut line else { continue };
        let (is_time, is_other) = pace.step(reel.lag(), began);
        if is_other {
            set_bits(encoder, pace.bits);
            // Apart, for it not to go there and back.
            small = pace.bits < m.most / if small { 4 } else { 6 };
        }
        if !is_time {
            thread::sleep(STEP);
            continue;
        }
        let from = (shot.width, shot.height);
        let to = fit(from, if small { m.small } else { m.size });
        buffer.resize((to.0 * to.1 * 4) as usize, 0);
        scaler.scale(&shot.data, from, to, &mut buffer);
        let size = (to.0 as usize, to.1 as usize);
        if yuv.dimensions() != size {
            yuv = YUVBuffer::new(size.0, size.1);
        }
        match shot.is_bgr {
            true => yuv.read_bgra8(BgraSliceU8::new(&buffer, size)),
            false => yuv.read_rgba8(RgbaSliceU8::new(&buffer, size)),
        }
        let at = Timestamp::from_millis(start.elapsed().as_millis() as u64);
        let Ok(packed) = encoder.encode_at(&yuv, at) else {
            line = None;
            continue;
        };
        let packed = packed.to_vec();
        #[cfg(feature = "trial")]
        if !packed.is_empty() {
            let (bits, ms) = (pace.bits / 1000, began.elapsed().as_millis());
            meter.count(&format!("{bits} kbit, {to:?}, {ms} ms, lag {:?}", reel.lag()));
        }
        // Skipped to keep within the bits.
        if !packed.is_empty() {
            reel.put(packed);
        }
        thread::sleep(STEP.saturating_sub(began.elapsed()));
    }
}

fn set_bits(encoder: &mut Encoder, bits: u32) {
    use openh264_sys2::{ENCODER_OPTION_BITRATE, SBitrateInfo, SPATIAL_LAYER_ALL};
    let mut info = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bits as i32 };
    let mut most = info;
    unsafe {
        let api = encoder.raw_api();
        // The limit goes first when it grows and last when it falls; one of these two is enough.
        let _ = api.set_option(openh264_sys2::ENCODER_OPTION_MAX_BITRATE, (&raw mut most).cast());
        let _ = api.set_option(ENCODER_OPTION_BITRATE, (&raw mut info).cast());
        let _ = api.set_option(openh264_sys2::ENCODER_OPTION_MAX_BITRATE, (&raw mut most).cast());
    }
}

/// How large a video is shown, in the screen's pixels.
#[derive(Default)]
pub struct Place(AtomicU64);

impl Place {
    pub fn set(&self, w: u32, h: u32) {
        self.0.store((w as u64) << 32 | h as u64, Relaxed);
    }

    fn get(&self) -> (u32, u32) {
        let both = self.0.load(Relaxed);
        ((both >> 32) as u32, both as u32)
    }
}

/// Unpacks on a thread of its own; `None` put into what it gives ends the video.
pub fn receive(
    place: Arc<Place>,
    show: impl Fn(Option<Pixels>) + Send + 'static,
) -> Sender<Option<Vec<u8>>> {
    let (to, from) = channel();
    thread::spawn(move || unpack(from, &place, &show));
    to
}

fn unpack(from: Receiver<Option<Vec<u8>>>, place: &Place, show: &dyn Fn(Option<Pixels>)) {
    let mut decoder = Decoder::new().unwrap();
    let mut scaler = Scaler::default();
    let mut whole = vec![];
    let mut next = from.recv().ok();
    #[cfg(feature = "trial")]
    let mut meter = super::trial::Meter::new("shown".into());
    while let Some(frame) = next.take() {
        let behind = from.try_recv().ok();
        match frame {
            None => {
                decoder = Decoder::new().unwrap();
                show(None);
            }
            Some(frame) => {
                if let Ok(Some(yuv)) = decoder.decode(&frame)
                    && behind.is_none()
                {
                    let size = yuv.dimensions();
                    whole.resize(size.0 * size.1 * 4, 0);
                    yuv.write_rgba8(&mut whole);
                    #[cfg(feature = "trial")]
                    meter.count(&format!("{size:?}"));
                    show(Some(shown(&mut scaler, &whole, (size.0 as u32, size.1 as u32), place)));
                }
            }
        }
        next = behind.or_else(|| from.recv().ok());
    }
}

/// In as many pixels as it takes on the screen: scaled by the window, it is slow and rough.
pub fn shown(scaler: &mut Scaler, whole: &[u8], size: (u32, u32), place: &Place) -> Pixels {
    let most = place.get();
    let scale = (most.0 as f64 / size.0 as f64).min(most.1 as f64 / size.1 as f64);
    let to = match most {
        (0, _) | (_, 0) => size,
        _ => [size.0, size.1].map(|n| ((n as f64 * scale).round() as u32).max(1)).into(),
    };
    let mut pixels = Pixels::new(to.0, to.1);
    scaler.scale(whole, size, to, pixels.make_mut_bytes());
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits() {
        assert_eq!(fit((3840, 2400), (1920, 1080)), (1728, 1080));
        assert_eq!(fit((1920, 1080), (1920, 1080)), (1920, 1080));
        assert_eq!(fit((801, 601), (1920, 1080)), (802, 602));
        assert_eq!(fit((5000, 20), (1920, 1080)), (1920, 16));
    }

    #[test]
    fn paces() {
        let start = Instant::now();
        let mut p = Pace { bits: 1000, most: 1100, least: 600, changed: start };
        let at = |ms| start + Duration::from_millis(ms);
        let (late, soon) = (Duration::from_millis(300), Duration::ZERO);
        assert_eq!((p.step(late, at(100)), p.bits), ((false, false), 1000));
        assert_eq!((p.step(late, at(800)), p.bits), ((false, true), 700));
        assert_eq!((p.step(late, at(1600)), p.bits), ((false, true), 600));
        assert_eq!((p.step(soon, at(1700)), p.bits), ((true, false), 600));
        assert_eq!((p.step(soon, at(3700)), p.bits), ((true, true), 690));
    }

    /// What is packed is seen on the other side as it was.
    #[test]
    fn packs_and_unpacks() {
        let (w, h) = (640usize, 352usize);
        let mut encoder = encoder(Video::Screen, 4_000_000).unwrap();
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| {
            if i % w < w / 2 { [200, 40, 30, 255] } else { [20, 90, 220, 255] }
        }).collect();
        let yuv = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(&rgba, (w, h)));
        let packed = encoder.encode(&yuv).unwrap().to_vec();
        let mut decoder = Decoder::new().unwrap();
        let got = decoder.decode(&packed).unwrap().unwrap();
        let mut back = vec![0; w * h * 4];
        got.write_rgba8(&mut back);
        let near = |at: usize| (0..3).all(|c| back[at * 4 + c].abs_diff(rgba[at * 4 + c]) < 8);
        assert_eq!([near(w * 100 + 50), near(w * 100 + w - 50)], [true, true]);
    }
}
