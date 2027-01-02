//! The first camera there is.
use crate::video::{Shot, Slot};
use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
};

/// Gives frames until `stop`; `over` is told why it has stopped by itself.
pub fn start(
    give: Vec<Arc<Slot<Shot>>>,
    stop: Arc<AtomicBool>,
    over: impl FnOnce(String) + Send + 'static,
) {
    thread::spawn(move || {
        if let Err(why) = run(&give, &stop)
            && !stop.load(Relaxed)
        {
            over(why);
        }
    });
}

fn open() -> Result<Camera, nokhwa::NokhwaError> {
    let wanted = CameraFormat::new_from(848, 480, FrameFormat::MJPEG, 30);
    let mut failed = None;
    for how in [RequestedFormatType::Closest(wanted), RequestedFormatType::None] {
        let how = RequestedFormat::new::<RgbFormat>(how);
        // Some cameras have a second device, which gives no pictures.
        for index in 0..4 {
            let opened = Camera::new(CameraIndex::Index(index), how).and_then(|mut camera| {
                camera.open_stream()?;
                camera.frame()?;
                Ok(camera)
            });
            match opened {
                Ok(camera) => return Ok(camera),
                Err(e) => failed = failed.or(Some(e)),
            }
        }
    }
    Err(failed.unwrap())
}

fn run(give: &[Arc<Slot<Shot>>], stop: &AtomicBool) -> Result<(), String> {
    let mut camera = open().map_err(|e| e.to_string())?;
    let mut missed = 0;
    while !stop.load(Relaxed) {
        let shot = camera.frame().map_err(|e| e.to_string()).and_then(|frame| {
            let size = frame.resolution();
            let rgb = match frame.source_frame_format() {
                FrameFormat::MJPEG => image::load_from_memory_with_format(
                    frame.buffer(),
                    image::ImageFormat::Jpeg,
                ).map_err(|e| e.to_string())?.into_rgb8().into_raw(),
                _ => frame.decode_image::<RgbFormat>().map_err(|e| e.to_string())?.into_raw(),
            };
            let data = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            Ok(Shot { data, width: size.width(), height: size.height(), is_bgr: false })
        });
        match shot {
            Ok(shot) => {
                missed = 0;
                for slot in &give[1..] {
                    slot.put(shot.clone());
                }
                give[0].put(shot);
            }
            // One may come spoiled.
            Err(why) => {
                missed += 1;
                if missed > 30 {
                    return Err(why);
                }
            }
        }
    }
    let _ = camera.stop_stream();
    Ok(())
}
