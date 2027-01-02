//! By WASAPI.
use super::RATE;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread,
};
use wasapi::{
    AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
};

/// Dropped, stops it.
pub struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

type Done = Result<(), Box<dyn std::error::Error>>;
/// How long to wait for the device, in ms; with silence it may give nothing.
const WAIT: u32 = 200;

pub fn play(fill: impl FnMut(&mut [f32]) + Send + 'static) -> Result<Running, String> {
    start(move |ready, stop| out(fill, ready, stop))
}

pub fn mic(take: impl FnMut(&[f32]) + Send + 'static) -> Result<Running, String> {
    start(move |ready, stop| {
        let device = DeviceEnumerator::new()?.get_default_device(Direction::Capture)?;
        taken(device.get_iaudioclient()?, 1, take, ready, stop)
    })
}

/// Of all the programs but this one.
pub fn desktop(take: impl FnMut(&[f32]) + Send + 'static) -> Result<Running, String> {
    start(move |ready, stop| {
        let client = AudioClient::new_application_loopback_client(std::process::id(), false);
        taken(client.join()?, 2, take, ready, stop)
    })
}

fn start(
    body: impl FnOnce(&dyn Fn(), &AtomicBool) -> Done + Send + 'static,
) -> Result<Running, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let (told, ready) = mpsc::channel();
    let stopped = stop.clone();
    thread::spawn(move || {
        #[allow(deprecated)]
        let _ = wasapi::initialize_mta();
        // Else the sound is torn while a game takes all of the processor.
        unsafe {
            use windows_sys::Win32::System::Threading::*;
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        }
        let begun = told.clone();
        if let Err(e) = body(&|| drop(begun.send(Ok(()))), &stopped) {
            let _ = told.send(Err(e.to_string()));
        }
    });
    ready.recv().unwrap_or_else(|e| Err(e.to_string()))?;
    Ok(Running(stop))
}

fn format(channels: usize) -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, RATE as usize, channels, None)
}

fn mode(buffer_ms: i64) -> StreamMode {
    StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: buffer_ms * 10_000 }
}

fn out(mut fill: impl FnMut(&mut [f32]), ready: &dyn Fn(), stop: &AtomicBool) -> Done {
    let device = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
    let mut client = device.get_iaudioclient()?;
    client.initialize_client(&format(2), Direction::Render, mode(0), None)?;
    let event = client.set_get_eventhandle()?;
    let render = client.get_audiorenderclient()?;
    client.start_stream()?;
    ready();
    while !stop.load(Relaxed) {
        let count = client.get_available_space_in_frames()? as usize;
        let mut samples = vec![0.; count * 2];
        fill(&mut samples);
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        render.write_to_device(&bytes, None)?;
        let _ = event.wait_for_event(WAIT);
    }
    Ok(client.stop_stream()?)
}

fn taken(
    mut client: AudioClient,
    channels: usize,
    mut take: impl FnMut(&[f32]),
    ready: &dyn Fn(),
    stop: &AtomicBool,
) -> Done {
    // Nothing waits for it to fill, but what comes while we are held up isn't lost.
    client.initialize_client(&format(channels), Direction::Capture, mode(200), None)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    ready();
    let mut bytes = VecDeque::new();
    while !stop.load(Relaxed) {
        let _ = event.wait_for_event(WAIT);
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            capture.read_from_device_to_deque(&mut bytes)?;
        }
        let whole = bytes.len() / (4 * channels) * (4 * channels);
        let whole: Vec<u8> = bytes.drain(..whole).collect();
        let samples: Vec<_> =
            whole.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        take(&samples);
    }
    Ok(client.stop_stream()?)
}
