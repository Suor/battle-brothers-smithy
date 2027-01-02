//! By Windows.Graphics.Capture: the main screen at once, with no questions.
use super::video::{FPS, Shot, Slot};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    monitor::Monitor,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings, UnsupportedOptionPolicy,
    },
};

/// Why it is over by itself; `None` when the screen has gone.
pub type Why = Option<String>;

struct Taker {
    give: Arc<Slot<Shot>>,
    last: Instant,
    spare: Vec<u8>,
}

impl GraphicsCaptureApiHandler for Taker {
    type Flags = Arc<Slot<Shot>>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(context: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { give: context.flags, last: Instant::now(), spare: vec![] })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        // Waited for, not skipped: nothing may come after this one.
        let step = Duration::from_millis(900 / FPS as u64);
        thread::sleep(step.saturating_sub(self.last.elapsed()));
        self.last = Instant::now();
        let (width, height) = (frame.width(), frame.height());
        let buffer = frame.buffer()?;
        let data = buffer.as_nopadding_buffer(&mut self.spare).to_vec();
        self.give.put(Shot { data, width, height, is_bgr: true });
        Ok(())
    }
}

pub fn start(
    give: Arc<Slot<Shot>>,
    stop: Arc<AtomicBool>,
    began: impl FnOnce() + Send + 'static,
    over: impl FnOnce(Why) + Send + 'static,
) {
    thread::spawn(move || {
        let why = run(give, &stop, began);
        if !stop.load(Relaxed) {
            over(why);
        }
    });
}

fn run(give: Arc<Slot<Shot>>, stop: &AtomicBool, began: impl FnOnce()) -> Why {
    let item = match Monitor::primary() {
        Ok(item) => item,
        Err(e) => return Some(e.to_string()),
    };
    let settings = Settings::new(
        item,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        give,
    )
    // Windows 10 always draws the border.
    .unsupported_option_policy(UnsupportedOptionPolicy::Skip);
    let capture = match Taker::start_free_threaded(settings) {
        Ok(capture) => capture,
        Err(e) => return Some(e.to_string()),
    };
    began();
    while !stop.load(Relaxed) && !capture.is_finished() {
        thread::sleep(Duration::from_millis(100));
    }
    capture.stop().err().map(|e| e.to_string())
}
