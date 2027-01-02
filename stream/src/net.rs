//! The connection of two: found by a code, straight when the networks allow it.
//!
//! A video goes by a stream of its own, which ends when it is turned off. Sounds and the news of
//! the frames that came go by datagrams.
use iroh::{
    Endpoint, EndpointId, SecretKey,
    endpoint::{Connection, ConnectionError, QuicTransportConfig, RecvStream, VarInt, presets},
};
use noq_proto::congestion::Bbr3Config;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const ALPN: &[u8] = b"camp-smithy-stream/1";
/// Without those easily taken for others.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE: usize = 10;
/// Makes it long to go through all the codes.
const ROUNDS: u32 = 1 << 18;
const REDIAL: Duration = Duration::from_secs(2);
/// No larger frame is made here.
const LARGEST: usize = 8 << 20;
/// Why a connection is closed.
const LEFT: VarInt = VarInt::from_u32(0);
const BUSY: VarInt = VarInt::from_u32(1);
const EXTRA: VarInt = VarInt::from_u32(2);

const CAME: u8 = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Video {
    Screen,
    Camera,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Voice {
    Mic,
    Desktop,
}

#[derive(Debug)]
pub enum Event {
    /// Others can find us.
    Online,
    Joined,
    /// Whether it goes through someone else's server.
    Relayed(bool),
    /// It broke, and we call again.
    Lost,
    /// For good.
    Left,
    Busy,
    Frame(Video, Vec<u8>),
    Ended(Video),
    Sound(Voice, u16, Vec<u8>),
}

enum Order {
    Join(EndpointId),
    Leave,
}

pub fn new_code() -> String {
    let key = SecretKey::generate().to_bytes();
    key[..CODE].iter().map(|b| LETTERS[*b as usize % 32] as char).collect()
}

/// As it was meant, however it was typed.
pub fn read_code(text: &str) -> Option<String> {
    let code: String = text
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    let is_ours = code.len() == CODE && code.bytes().all(|b| LETTERS.contains(&b));
    is_ours.then_some(code)
}

pub fn show_code(code: &str) -> String {
    format!("{}-{}", &code[..CODE / 2], &code[CODE / 2..])
}

fn key(code: &str) -> SecretKey {
    let mut hash = Sha256::digest(format!("camp smithy stream {code}"));
    for _ in 0..ROUNDS {
        hash = Sha256::digest(hash);
    }
    SecretKey::from_bytes(&hash.into())
}

/// Of the two now connected.
struct Line {
    conn: Connection,
    id: u64,
    /// Frames on their way: the number and when it was sent.
    sent: [Mutex<VecDeque<(u32, Instant)>>; 2],
    /// The quickest a frame has come.
    best: Mutex<Duration>,
}

#[derive(Clone)]
pub struct Net {
    orders: UnboundedSender<Order>,
    line: Arc<Mutex<Option<Arc<Line>>>>,
    runtime: tokio::runtime::Handle,
    me: EndpointId,
}

/// Frames of a video for one connection. Dropped, tells there is no more of it.
pub struct Reel {
    frames: UnboundedSender<Vec<u8>>,
    line: Arc<Line>,
    video: Video,
    next: u32,
}

impl Reel {
    pub fn put(&mut self, frame: Vec<u8>) {
        self.line.sent[self.video as usize].lock().unwrap().push_back((self.next, Instant::now()));
        self.next += 1;
        let _ = self.frames.send(frame);
    }

    /// How much later than it could the oldest frame on its way is.
    pub fn lag(&self) -> Duration {
        let sent = self.line.sent[self.video as usize].lock().unwrap();
        let age = sent.front().map(|s| s.1.elapsed()).unwrap_or_default();
        age.saturating_sub(*self.line.best.lock().unwrap())
    }
}

impl Net {
    /// `hear` is called from other threads.
    pub fn start(code: &str, hear: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let (orders, taken) = unbounded_channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (key, line) = (key(code), Arc::default());
        let net = Self {
            orders,
            line: Arc::clone(&line),
            runtime: runtime.handle().clone(),
            me: key.public(),
        };
        std::thread::spawn(move || {
            runtime.block_on(run(key, taken, line, Arc::new(hear)));
        });
        net
    }

    /// False for our own code.
    pub fn join(&self, code: &str) -> bool {
        let to = key(code).public();
        to != self.me && self.orders.send(Order::Join(to)).is_ok()
    }

    pub fn leave(&self) {
        let _ = self.orders.send(Order::Leave);
    }

    /// Of the connection, 0 without one.
    pub fn id(&self) -> u64 {
        self.line.lock().unwrap().as_ref().map_or(0, |l| l.id)
    }

    pub fn reel(&self, video: Video) -> Option<Reel> {
        let line = self.line.lock().unwrap().clone()?;
        line.sent[video as usize].lock().unwrap().clear();
        let (frames, mut taken) = unbounded_channel::<Vec<u8>>();
        let conn = line.conn.clone();
        self.runtime.spawn(async move {
            let Ok(mut to) = conn.open_uni().await else { return };
            if to.write_all(&[video as u8]).await.is_err() {
                return;
            }
            while let Some(frame) = taken.recv().await {
                let size = (frame.len() as u32).to_le_bytes();
                if to.write_all(&size).await.is_err() || to.write_all(&frame).await.is_err() {
                    return;
                }
            }
            let _ = to.finish();
            let _ = to.stopped().await;
        });
        Some(Reel { frames, line, video, next: 0 })
    }

    pub fn sound(&self, voice: Voice, number: u16, packet: &[u8]) {
        let Some(line) = self.line.lock().unwrap().clone() else { return };
        let mut data = vec![voice as u8];
        data.extend(number.to_le_bytes());
        data.extend(packet);
        let _ = line.conn.send_datagram(data.into());
    }
}

type Hear = Arc<dyn Fn(Event) + Send + Sync>;

async fn run(
    key: SecretKey,
    mut orders: UnboundedReceiver<Order>,
    line: Arc<Mutex<Option<Arc<Line>>>>,
    hear: Hear,
) {
    let me = key.public();
    let transport = QuicTransportConfig::builder()
        .congestion_controller_factory(Arc::new(Bbr3Config::default()))
        .max_idle_timeout(Some(Duration::from_secs(12).try_into().unwrap()))
        .build();
    let endpoint = loop {
        let made = Endpoint::builder(presets::N0)
            .secret_key(key.clone())
            .alpns(vec![ALPN.to_vec()])
            .transport_config(transport.clone())
            .bind()
            .await;
        match made {
            Ok(endpoint) => break endpoint,
            Err(_) => tokio::time::sleep(REDIAL).await,
        }
    };
    let online = (endpoint.clone(), hear.clone());
    tokio::spawn(async move {
        online.0.online().await;
        online.1(Event::Online);
    });
    // Connections made, with whether it was us who called, and the ids of those over.
    let (made, mut come) = unbounded_channel::<(Connection, bool)>();
    let (over, mut ended) = unbounded_channel::<(u64, ConnectionError)>();
    let mut caller: Option<tokio::task::JoinHandle<()>> = None;
    let mut peer = None;
    let mut last = 0;
    let call = |to: EndpointId| {
        let (endpoint, made) = (endpoint.clone(), made.clone());
        tokio::spawn(async move {
            loop {
                if let Ok(conn) = endpoint.connect(to, ALPN).await {
                    let _ = made.send((conn, true));
                    return;
                }
                tokio::time::sleep(REDIAL).await;
            }
        })
    };
    let hang_up = |why: VarInt| {
        if let Some(l) = line.lock().unwrap().take() {
            l.conn.close(why, b"");
        }
    };
    loop {
        tokio::select! {
            order = orders.recv() => {
                if let Some(c) = caller.take() {
                    c.abort();
                }
                match order {
                    Some(Order::Join(to)) => {
                        peer = Some(to);
                        caller = Some(call(to));
                    }
                    Some(Order::Leave) => {
                        peer = None;
                        hang_up(LEFT);
                    }
                    None => break,
                }
            }
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break };
                let made = made.clone();
                tokio::spawn(async move {
                    if let Ok(conn) = incoming.await {
                        let _ = made.send((conn, false));
                    }
                });
            }
            Some((conn, is_ours)) = come.recv() => {
                let from = conn.remote_id();
                let now = line.lock().unwrap().clone();
                // With two at once both sides keep the same one: that of the smaller id.
                let is_extra = now.as_ref().is_some_and(|l| {
                    let was_ours = l.conn.side().is_client();
                    l.conn.close_reason().is_none() && was_ours != is_ours
                        && is_ours != (me < from)
                });
                if now.as_ref().is_some_and(|l| l.conn.remote_id() != from) {
                    conn.close(BUSY, b"");
                    continue;
                }
                if is_extra && Some(from) == peer {
                    conn.close(EXTRA, b"");
                    continue;
                }
                if let Some(c) = caller.take() {
                    c.abort();
                }
                hang_up(EXTRA);
                last += 1;
                let new = Arc::new(Line {
                    conn: conn.clone(),
                    id: last,
                    sent: Default::default(),
                    best: Mutex::new(Duration::from_secs(1)),
                });
                *line.lock().unwrap() = Some(new.clone());
                hear(Event::Joined);
                let (hear, over) = (hear.clone(), over.clone());
                tokio::spawn(async move {
                    let why = serve(&new, &hear).await;
                    let _ = over.send((new.id, why));
                });
            }
            Some((id, why)) = ended.recv() => {
                // Another has taken its place.
                if line.lock().unwrap().as_ref().is_none_or(|l| l.id != id) {
                    if line.lock().unwrap().is_none() {
                        hear(Event::Left);
                    }
                    continue;
                }
                line.lock().unwrap().take();
                let told = match &why {
                    ConnectionError::ApplicationClosed(c) => Some(c.error_code),
                    _ => None,
                };
                match (told, peer) {
                    (Some(BUSY), _) => {
                        peer = None;
                        hear(Event::Busy);
                    }
                    (Some(LEFT), _) | (_, None) => {
                        peer = None;
                        hear(Event::Left);
                    }
                    (_, Some(to)) => {
                        hear(Event::Lost);
                        caller = Some(call(to));
                    }
                }
            }
        }
    }
    hang_up(LEFT);
    endpoint.close().await;
}

/// Till it is over.
async fn serve(line: &Arc<Line>, hear: &Hear) -> ConnectionError {
    let conn = &line.conn;
    let sounds = async {
        loop {
            match conn.read_datagram().await {
                Ok(data) => took(line, hear, &data),
                Err(why) => return why,
            }
        }
    };
    let videos = async {
        while let Ok(from) = conn.accept_uni().await {
            tokio::spawn(watch(line.clone(), from, hear.clone()));
        }
        std::future::pending().await
    };
    let way = async {
        let mut told = None;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let relayed = conn.paths().iter().find(|p| p.is_selected()).map(|p| p.is_relay());
            if relayed.is_some() && relayed != told {
                told = relayed;
                hear(Event::Relayed(relayed == Some(true)));
            }
        }
    };
    tokio::select! {
        why = sounds => why,
        why = videos => why,
        why = way => why,
    }
}

fn took(line: &Line, hear: &Hear, data: &[u8]) {
    match *data {
        [CAME, video @ 0..2, a, b, c, d] => {
            let number = u32::from_le_bytes([a, b, c, d]);
            let mut sent = line.sent[video as usize].lock().unwrap();
            while let Some((_, at)) = sent.front().filter(|s| s.0 <= number) {
                let mut best = line.best.lock().unwrap();
                *best = (*best).min(at.elapsed());
                sent.pop_front();
            }
        }
        [voice @ 0..2, a, b, ref packet @ ..] => {
            let voice = if voice == 0 { Voice::Mic } else { Voice::Desktop };
            hear(Event::Sound(voice, u16::from_le_bytes([a, b]), packet.to_vec()));
        }
        _ => {}
    }
}

async fn watch(line: Arc<Line>, mut from: RecvStream, hear: Hear) {
    let mut kind = [0];
    if from.read_exact(&mut kind).await.is_err() {
        return;
    }
    let video = if kind[0] == 0 { Video::Screen } else { Video::Camera };
    let mut number = 0u32;
    loop {
        let mut size = [0; 4];
        if from.read_exact(&mut size).await.is_err() {
            break;
        }
        let size = u32::from_le_bytes(size) as usize;
        if size > LARGEST {
            break;
        }
        let mut frame = vec![0; size];
        if from.read_exact(&mut frame).await.is_err() {
            break;
        }
        let mut news = vec![CAME, video as u8];
        news.extend(number.to_le_bytes());
        let _ = line.conn.send_datagram(news.into());
        number += 1;
        hear(Event::Frame(video, frame));
    }
    hear(Event::Ended(video));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!(read_code(" ab1de-oilzz "), Some("AB1DE011ZZ".into()));
        assert_eq!(read_code("AB1DE"), None);
        assert_eq!(read_code("AB1DEАБВГД"), None);
        assert_eq!(show_code("AB1DE011ZZ"), "AB1DE-011ZZ");
        let code = new_code();
        assert_eq!(read_code(&show_code(&code)), Some(code));
    }
}
