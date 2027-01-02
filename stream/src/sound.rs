//! Sounds: taken from the microphone and from the other programs, packed by Opus, and played.
use crate::net::{Net, Voice};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use sonora::{
    AudioProcessing, Config, StreamConfig,
    config::{EchoCanceller, HighPassFilter, NoiseSuppression},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

#[cfg_attr(windows, path = "sound_windows.rs")]
#[cfg_attr(not(windows), path = "sound_linux.rs")]
pub mod system;

pub const RATE: u32 = 48_000;
/// Samples of a channel in a packet: 20 ms.
const PACKET: usize = 960;
/// The echo is taken away by 10 ms.
const PIECE: usize = 480;
/// So much is kept ahead of what is played: samples of both channels.
const AHEAD: usize = 2 * RATE as usize * 60 / 1000;
const AHEAD_MOST: usize = AHEAD * 4;
/// More lost packets in a row aren't made up for.
const MADE_UP: u16 = 5;

/// What came of one voice and isn't played yet, by two channels.
struct Track {
    decoder: Decoder,
    channels: usize,
    next: Option<u16>,
    ready: VecDeque<f32>,
    is_playing: bool,
    ahead: usize,
}

impl Track {
    fn new(channels: usize) -> Self {
        let both = if channels == 1 { Channels::Mono } else { Channels::Stereo };
        Self {
            decoder: Decoder::new(RATE, both).unwrap(),
            channels,
            next: None,
            ready: VecDeque::new(),
            is_playing: false,
            ahead: AHEAD,
        }
    }

    fn put(&mut self, number: u16, packet: &[u8]) {
        let missed = self.next.map_or(0, |n| number.wrapping_sub(n));
        // It is late, another has been made up for it.
        if missed > u16::MAX / 2 {
            // Or the other side has begun anew.
            if missed < u16::MAX - 50 {
                self.next = None;
            }
            return;
        }
        if missed <= MADE_UP {
            for _ in 0..missed {
                self.decode(&[]);
            }
        }
        self.decode(packet);
        self.next = Some(number.wrapping_add(1));
        // Comes faster than it is played.
        if self.ready.len() > self.ahead + AHEAD * 2 {
            self.ready.drain(..self.ready.len() - self.ahead);
        }
    }

    fn decode(&mut self, packet: &[u8]) {
        let mut samples = [0.; PACKET * 2];
        let samples = &mut samples[..PACKET * self.channels];
        let Ok(got) = self.decoder.decode_float(packet, samples, false) else { return };
        match self.channels {
            1 => self.ready.extend(samples[..got].iter().flat_map(|s| [*s, *s])),
            _ => self.ready.extend(&samples[..got * 2]),
        }
    }

    fn play(&mut self, out: &mut [f32]) {
        if !self.is_playing && self.ready.len() < self.ahead {
            return;
        }
        self.is_playing = true;
        if self.ready.len() < out.len() {
            self.is_playing = false;
            // Packets come unevenly, more of them are to be kept.
            self.ahead = (self.ahead + AHEAD / 3).min(AHEAD_MOST);
        }
        let all = self.ready.len().min(out.len());
        for (to, sample) in out.iter_mut().zip(self.ready.drain(..all)) {
            *to += sample;
        }
    }
}

/// All that is heard from the other side.
#[derive(Clone)]
pub struct Mixer(Arc<Mutex<Heard>>);

struct Heard {
    tracks: [Track; 2],
    /// Takes what is played, for the microphone not to send it back.
    echo: Option<Sender<Vec<f32>>>,
}

impl Mixer {
    pub fn new() -> Self {
        let tracks = [Track::new(1), Track::new(2)];
        Self(Arc::new(Mutex::new(Heard { tracks, echo: None })))
    }

    pub fn put(&self, voice: Voice, number: u16, packet: &[u8]) {
        self.0.lock().unwrap().tracks[voice as usize].put(number, packet);
    }

    /// Before another is heard.
    pub fn clear(&self) {
        self.0.lock().unwrap().tracks = [Track::new(1), Track::new(2)];
    }

    /// Of two channels.
    pub fn play(&self, out: &mut [f32]) {
        out.fill(0.);
        let mut heard = self.0.lock().unwrap();
        for track in &mut heard.tracks {
            track.play(out);
        }
        for sample in out.iter_mut() {
            *sample = sample.clamp(-1., 1.);
        }
        if let Some(echo) = &heard.echo {
            let _ = echo.send(out.chunks_exact(2).map(|s| (s[0] + s[1]) / 2.).collect());
        }
    }

    fn echo(&self) -> Receiver<Vec<f32>> {
        let (to, from) = channel();
        self.0.lock().unwrap().echo = Some(to);
        from
    }
}

/// Packs and sends what it is given.
struct Sending {
    net: Net,
    voice: Voice,
    encoder: Encoder,
    channels: usize,
    gathered: Vec<f32>,
    number: u16,
}

impl Sending {
    fn new(net: Net, voice: Voice) -> Self {
        let (channels, how, bits) = match voice {
            Voice::Mic => (1, Application::Voip, 32_000),
            Voice::Desktop => (2, Application::Audio, 128_000),
        };
        let both = if channels == 1 { Channels::Mono } else { Channels::Stereo };
        let mut encoder = Encoder::new(RATE, both, how).unwrap();
        let _ = encoder.set_bitrate(Bitrate::Bits(bits));
        Self { net, voice, encoder, channels, gathered: vec![], number: 0 }
    }

    fn put(&mut self, samples: &[f32]) {
        self.gathered.extend(samples);
        let size = PACKET * self.channels;
        while self.gathered.len() >= size {
            let mut packet = [0; 1000];
            let got = self.encoder.encode_float(&self.gathered[..size], &mut packet);
            self.gathered.drain(..size);
            if let Ok(got) = got {
                self.net.sound(self.voice, self.number, &packet[..got]);
                self.number = self.number.wrapping_add(1);
            }
        }
    }
}

/// Takes what is played out of what the microphone hears.
struct Cleaner {
    processing: AudioProcessing,
    played: Receiver<Vec<f32>>,
    echo: Vec<f32>,
    heard: Vec<f32>,
}

impl Cleaner {
    fn new(played: Receiver<Vec<f32>>) -> Self {
        let one = StreamConfig::new(RATE, 1);
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            noise_suppression: Some(NoiseSuppression::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            ..Default::default()
        };
        let processing = AudioProcessing::builder()
            .config(config)
            .capture_config(one)
            .render_config(one)
            .build();
        Self { processing, played, echo: vec![], heard: vec![] }
    }

    fn clean(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut out = [0.; PIECE];
        for piece in self.played.try_iter() {
            self.echo.extend(piece);
        }
        for piece in self.echo.chunks_exact(PIECE) {
            let _ = self.processing.process_render_f32(&[piece], &mut [&mut out]);
        }
        self.echo.drain(..self.echo.len() / PIECE * PIECE);
        self.heard.extend(samples);
        let mut clean = vec![];
        for piece in self.heard.chunks_exact(PIECE) {
            if self.processing.process_capture_f32(&[piece], &mut [&mut out]).is_ok() {
                clean.extend(out);
            }
        }
        self.heard.drain(..self.heard.len() / PIECE * PIECE);
        clean
    }
}

/// Plays until what it returns is dropped.
pub fn play(mixer: &Mixer) -> Result<system::Running, String> {
    let mixer = mixer.clone();
    system::play(move |out| mixer.play(out))
}

pub fn take(voice: Voice, net: &Net, mixer: &Mixer) -> Result<system::Running, String> {
    let mut sending = Sending::new(net.clone(), voice);
    match voice {
        Voice::Mic => {
            let mut cleaner = Cleaner::new(mixer.echo());
            system::mic(move |samples| sending.put(&cleaner.clean(samples)))
        }
        Voice::Desktop => system::desktop(move |samples| sending.put(samples)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packets(count: usize) -> Vec<Vec<u8>> {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip).unwrap();
        let tone = |i: usize| (i as f32 * 440. * std::f32::consts::TAU / RATE as f32).sin() * 0.5;
        (0..count)
            .map(|p| {
                let samples: Vec<_> = (p * PACKET..(p + 1) * PACKET).map(tone).collect();
                encoder.encode_vec_float(&samples, 1000).unwrap()
            })
            .collect()
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn plays_when_there_is_enough() {
        let mixer = Mixer::new();
        let mut out = [1.; PACKET * 2];
        let all = packets(6);
        for (i, p) in all[..2].iter().enumerate() {
            mixer.put(Voice::Mic, i as u16, p);
        }
        mixer.play(&mut out);
        assert_eq!(loudness(&out), 0.);
        // The fifth is lost.
        for i in [2, 3, 5] {
            mixer.put(Voice::Mic, i as u16, &all[i]);
        }
        let loud: Vec<_> = (0..7).map(|_| {
            mixer.play(&mut out);
            loudness(&out) > 0.2
        }).collect();
        assert_eq!(loud[1..], [true, true, true, true, true, false]);
    }

    #[test]
    fn echo_is_not_sent_back() {
        let (to, played) = channel();
        let mut cleaner = Cleaner::new(played);
        // Noise, as that of a voice.
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..RATE as usize * 6).map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 65536. * 0.4 - 0.2
        }).collect();
        let late = RATE as usize / 25;
        let mut left = vec![];
        for at in (late..noise.len() - PIECE).step_by(PIECE) {
            to.send(noise[at..at + PIECE].to_vec()).unwrap();
            let heard: Vec<_> = noise[at - late..][..PIECE].iter().map(|s| s * 0.5).collect();
            left.extend(cleaner.clean(&heard));
        }
        let end = &left[left.len() - RATE as usize..];
        assert_eq!(loudness(end) < loudness(&noise) * 0.5 / 10., true);
    }
}
