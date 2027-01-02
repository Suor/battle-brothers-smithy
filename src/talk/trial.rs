//! Pictures in place of the screen and the camera, for trials with neither: SMITHY_TRIAL=1.
use super::video::{Shot, Slot};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

pub fn start(what: usize, give: Arc<Slot<Shot>>, stop: Arc<AtomicBool>) -> bool {
    if std::env::var_os("SMITHY_TRIAL").is_none() {
        return false;
    }
    let size = if what == 0 { (2400, 1500) } else { (848, 480) };
    thread::spawn(move || {
        let start = Instant::now();
        while !stop.load(Relaxed) {
            give.put(picture(size, start.elapsed().as_millis() as usize, what));
            thread::sleep(Duration::from_millis(30));
        }
    });
    true
}

/// Tells on stderr how many there were in a second, and the last words of each.
pub struct Meter {
    name: String,
    since: Instant,
    count: u32,
}

impl Meter {
    pub fn new(name: String) -> Self {
        Self { name, since: Instant::now(), count: 0 }
    }

    pub fn count(&mut self, words: &str) {
        self.count += 1;
        let gone = self.since.elapsed().as_secs_f32();
        if gone > 2. {
            eprintln!("{}: {:.0} a second, {words}", self.name, self.count as f32 / gone);
            (self.since, self.count) = (Instant::now(), 0);
        }
    }
}

/// Squares going aside, with a grain as in a game.
fn picture((width, height): (u32, u32), ms: usize, what: usize) -> Shot {
    let mut data = vec![255; (width * height * 4) as usize];
    for (y, row) in data.chunks_exact_mut(width as usize * 4).enumerate() {
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let at = (x + ms / 5) / 120 + y / 120;
            let grain = ((x + ms / 5) * 31 ^ y * 17) as u8 & 15;
            let color = [[150, 90, 40], [60, 110, 70], [50, 60, 120]][(at + what) % 3];
            for (to, c) in pixel.iter_mut().zip(color) {
                *to = c + grain;
            }
        }
    }
    Shot { data, width, height, is_bgr: false }
}
