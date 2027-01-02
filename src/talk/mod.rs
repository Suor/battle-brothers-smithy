//! Two show each other their screens and cameras, and hear each other.

mod camera;
mod net;
#[cfg_attr(windows, path = "screen_windows.rs")]
#[cfg_attr(not(windows), path = "screen_linux.rs")]
mod screen;
mod sound;
#[cfg(feature = "trial")]
mod trial;
mod video;

use crate::{Call, Launcher, Share, Streams, Told, Tr, home};
use net::{Event, Net, Video, Voice};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, VecModel, Weak};
use sound::{Mixer, system::Running};
use std::{
    cell::{OnceCell, RefCell},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::Sender,
    },
    thread,
    time::Duration,
};
use video::{Pixels, Place, Scaler, Shot, Slot};

thread_local! {
    static TALK: OnceCell<&'static Talk> = const { OnceCell::new() };
}

/// Runs in the window's thread.
fn later(what: impl FnOnce(&'static Talk) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = TALK.with(|a| a.get().copied()) {
            what(app);
        }
    });
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Kept {
    code: String,
    /// Of the last one joined.
    other: String,
}

/// The notice that isn't a trouble.
const LEFT: &str = "left";

/// The system's screen sharing needs a restart.
const STUCK: &str = "stuck";

const SCREEN: usize = 0;
const DESKTOP: usize = 1;
const MIC: usize = 2;
const CAMERA: usize = 3;

/// What keeps a thing shared: dropped, it stops.
enum Sharing {
    Video(Arc<AtomicBool>),
    Sound { _running: Running },
}

impl Drop for Sharing {
    fn drop(&mut self) {
        if let Sharing::Video(stop) = self {
            stop.store(true, Relaxed);
        }
    }
}

#[derive(Default)]
struct State {
    kept: Kept,
    shares: [Share; 4],
    sharing: [Option<Sharing>; 4],
    /// Counts the changes of each, for what comes late to be known.
    turns: [u32; 4],
    playing: Option<Running>,
}

struct Talk {
    ui: Weak<Launcher>,
    file: PathBuf,
    net: Net,
    mixer: Mixer,
    videos: [Sender<Option<Vec<u8>>>; 2],
    /// Of our camera in the window.
    own: Arc<Place>,
    state: RefCell<State>,
}

/// Gives the window only the last picture, however slow it is.
fn shower(set: fn(&Streams, Image)) -> impl Fn(Option<Pixels>) + Send + 'static {
    let last: Arc<Mutex<Option<Option<Pixels>>>> = Arc::default();
    move |pixels| {
        if last.lock().unwrap().replace(pixels).is_some() {
            return;
        }
        let last = last.clone();
        later(move |app| {
            let Some(pixels) = last.lock().unwrap().take() else { return };
            set(&app.ui().global::<Streams>(), pixels.map(Image::from_rgba8).unwrap_or_default());
        });
    }
}

impl Talk {
    fn ui(&self) -> Launcher {
        self.ui.unwrap()
    }

    fn with<R>(&self, what: impl FnOnce(&Streams) -> R) -> R {
        what(&self.ui().global::<Streams>())
    }

    fn call(&self) -> Call {
        self.with(|ui| ui.get_call())
    }

    fn say(&self, ru: &str, en: &str) -> String {
        if self.ui().global::<Tr>().get_ru() { ru } else { en }.into()
    }

    fn hear(&self, event: Event) {
        let window = self.ui();
        let ui = window.global::<Streams>();
        match event {
            Event::Online => ui.set_online(true),
            Event::Joined => {
                self.mixer.clear();
                ui.set_told(Told::default());
                ui.set_relayed(false);
                ui.set_call(Call::On);
                self.play();
            }
            Event::Relayed(is) => ui.set_relayed(is),
            Event::Lost => ui.set_call(Call::Lost),
            Event::Left | Event::Busy => {
                // Both said and left here already
                let was_on = self.call() != Call::Idle;
                self.over();
                if matches!(event, Event::Busy) {
                    self.tell(
                        self.say("Собеседник сейчас с кем-то другим.",
                            "The other one is with someone else now."),
                        self.say("Попробовать снова", "Try again"),
                        "join",
                    );
                } else if was_on {
                    self.tell(
                        self.say("Собеседник отключился.", "The other one has left."),
                        self.say("Понятно", "OK"),
                        LEFT,
                    );
                }
            }
            Event::Frame(..) | Event::Ended(_) | Event::Sound(..) => {}
        }
    }

    /// For us to look into: the words of the system mean nothing to the user.
    fn note(&self, why: &str) {
        let log = self.file.with_file_name("errors.log");
        let log = std::fs::File::options().create(true).append(true).open(log);
        let _ = log.and_then(|mut log| writeln!(log, "{why}"));
    }

    fn tell(&self, text: String, button: String, id: &str) {
        let (text, button, id, bad) = (text.into(), button.into(), id.into(), id != LEFT);
        self.with(|ui| ui.set_told(Told { text, button, id, bad }));
    }

    /// Nothing that was shared goes to whoever joins next.
    fn over(&self) {
        self.with(|ui| ui.set_call(Call::Idle));
        self.state.borrow_mut().playing = None;
        for what in 0..4 {
            self.stop(what);
        }
        for video in &self.videos {
            let _ = video.send(None);
        }
    }

    fn play(&self) {
        if self.state.borrow().playing.is_some() {
            return;
        }
        let mixer = self.mixer.clone();
        thread::spawn(move || {
            let got = sound::play(&mixer);
            later(move |app| match got {
                Ok(running) if app.call() != Call::Idle => {
                    app.state.borrow_mut().playing = Some(running);
                }
                Ok(_) => {}
                Err(why) => {
                    app.note(&why);
                    app.tell(
                        app.say("Собеседника не слышно: не нашлось, на чём играть звук.",
                            "The other one isn't heard: there is nothing to play sound on."),
                        app.say("Ещё раз", "Again"),
                        "play",
                    );
                }
            });
        });
    }

    fn join(&self) {
        let window = self.ui();
        let ui = window.global::<Streams>();
        let other = net::read_code(&ui.get_other());
        let Some(code) = other else {
            return self.tell(
                self.say("В коде десять букв и цифр, проверь его.",
                    "A code has ten letters and digits, check it."),
                self.say("Понятно", "OK"),
                "",
            );
        };
        ui.set_other(net::show_code(&code).into());
        if code == self.state.borrow().kept.code {
            return self.tell(
                self.say("Это твой собственный код, нужен код собеседника.",
                    "This is your own code, the other one's is needed."),
                self.say("Понятно", "OK"),
                "",
            );
        }
        ui.set_told(Told::default());
        ui.set_call(Call::Calling);
        self.state.borrow_mut().kept.other = code.clone();
        let _ = home::save(&self.file, &self.state.borrow().kept);
        // The key takes a while to be made of the code.
        let net = self.net.clone();
        thread::spawn(move || net.join(&code));
    }

    fn leave(&self) {
        self.net.leave();
        self.over();
    }

    fn answer(&self, id: &str) {
        self.with(|ui| ui.set_told(Told::default()));
        match id {
            "join" => self.join(),
            "play" => self.play(),
            #[cfg(target_os = "linux")]
            STUCK => {
                thread::spawn(|| {
                    let _ = std::process::Command::new("systemctl")
                        .args(["--user", "restart", "xdg-desktop-portal.service"])
                        .status();
                    later(|app| app.toggle(SCREEN));
                });
            }
            _ => {
                if let Ok(what) = id.parse() {
                    self.toggle(what);
                }
            }
        }
    }

    fn set_share(&self, what: usize, share: Share) {
        let mut s = self.state.borrow_mut();
        s.shares[what] = share;
        let shares = Rc::new(VecModel::from(s.shares.to_vec()));
        self.with(|ui| ui.set_shares(shares.into()));
    }

    fn stop(&self, what: usize) {
        let sharing = {
            let mut s = self.state.borrow_mut();
            s.turns[what] += 1;
            s.sharing[what].take()
        };
        drop(sharing);
        if what == CAMERA {
            self.with(|ui| ui.set_own(Image::default()));
        }
        self.set_share(what, Share::Off);
    }

    /// It has ended by itself; `why` is none when the user wanted that.
    fn ended(&self, what: usize, turn: u32, why: Option<String>) {
        if self.state.borrow().turns[what] != turn {
            return;
        }
        self.stop(what);
        let Some(why) = why else { return };
        if why == STUCK {
            return self.tell(
                self.say("Показ экрана в системе завис. Перезапуск прервёт его везде.",
                    "The system's screen sharing is stuck. A restart stops it everywhere."),
                self.say("Перезапустить", "Restart it"),
                STUCK,
            );
        }
        self.note(&why);
        let failed = match what {
            SCREEN => self.say("Система не дала показать экран.",
                "The system doesn't let the screen be shown."),
            DESKTOP if cfg!(windows) => self.say(
                "Звук компьютера взять не вышло. Нужна Windows 10 2020 года или новее.",
                "The computer's sound can't be taken. It needs Windows 10 of 2020 or newer.",
            ),
            DESKTOP => self.say("Звук компьютера взять не вышло, нужен PipeWire.",
                "The computer's sound can't be taken, PipeWire is needed."),
            MIC => self.say("Микрофон не нашёлся, или система его не даёт.",
                "There is no microphone, or the system doesn't give it."),
            _ => self.say("Камера не нашлась, или её заняла другая программа.",
                "There is no camera, or another program has taken it."),
        };
        self.tell(failed, self.say("Ещё раз", "Again"), &what.to_string());
    }

    fn began(&self, what: usize, turn: u32) {
        if self.state.borrow().turns[what] == turn {
            self.set_share(what, Share::On);
        }
    }

    fn toggle(&self, what: usize) {
        if self.state.borrow().shares[what] != Share::Off {
            return self.stop(what);
        }
        let turn = {
            let mut s = self.state.borrow_mut();
            s.turns[what] += 1;
            s.turns[what]
        };
        self.set_share(what, Share::Waits);
        match what {
            SCREEN | CAMERA => self.share_video(what, turn),
            _ => {
                let voice = if what == MIC { Voice::Mic } else { Voice::Desktop };
                let (net, mixer) = (self.net.clone(), self.mixer.clone());
                thread::spawn(move || {
                    let got = sound::take(voice, &net, &mixer);
                    later(move |app| match got {
                        Ok(_running) if app.state.borrow().turns[what] == turn => {
                            let it = Sharing::Sound { _running };
                            app.state.borrow_mut().sharing[what] = Some(it);
                            app.began(what, turn);
                        }
                        Ok(_) => {}
                        Err(why) => app.ended(what, turn, Some(why)),
                    });
                });
            }
        }
    }

    fn share_video(&self, what: usize, turn: u32) {
        let stop: Arc<AtomicBool> = Arc::default();
        self.state.borrow_mut().sharing[what] = Some(Sharing::Video(stop.clone()));
        let shots: Arc<Slot<Shot>> = Arc::default();
        let kind = if what == SCREEN { Video::Screen } else { Video::Camera };
        let (net, from, done) = (self.net.clone(), shots.clone(), stop.clone());
        thread::spawn(move || video::send(net, kind, from, done));
        #[cfg(feature = "trial")]
        if trial::start(what, shots.clone(), stop.clone()) {
            self.began(what, turn);
            if what == CAMERA {
                self.show_own(shots, stop, turn);
            }
            return;
        }
        if what == SCREEN {
            let began = move || later(move |app| app.began(what, turn));
            let over = move |why| later(move |app| app.ended(what, turn, why));
            screen::start(shots, stop, began, over);
        } else {
            self.show_own(shots, stop, turn);
        }
    }

    /// Takes the camera, for the other side and for our window.
    fn show_own(&self, shots: Arc<Slot<Shot>>, stop: Arc<AtomicBool>, turn: u32) {
        let own: Arc<Slot<Shot>> = Arc::default();
        let (from, done, place) = (own.clone(), stop.clone(), self.own.clone());
        thread::spawn(move || {
            let show = shower(|ui, image| {
                let is_on = ui.get_shares();
                if slint::Model::row_data(&is_on, CAMERA) != Some(Share::Off) {
                    ui.set_own(image);
                }
            });
            let mut scaler = Scaler::default();
            let mut is_first = true;
            while !done.load(Relaxed) {
                let Some(shot) = from.take(Duration::from_millis(200)) else { continue };
                let size = (shot.width, shot.height);
                let mut pixels = video::shown(&mut scaler, &shot.data, size, &place);
                let width = pixels.width() as usize;
                // As in a mirror.
                pixels.make_mut_slice().chunks_exact_mut(width).for_each(|row| row.reverse());
                show(Some(pixels));
                if is_first {
                    is_first = false;
                    later(move |app| app.began(CAMERA, turn));
                }
            }
        });
        #[cfg(feature = "trial")]
        if trial::start(CAMERA, own.clone(), stop.clone()) {
            return;
        }
        let over = move |why| later(move |app| app.ended(CAMERA, turn, Some(why)));
        camera::start(vec![shots, own], stop, over);
    }
}

/// Whether the system has all they need; it lacks the functions themselves otherwise.
#[cfg(windows)]
fn is_missing() -> bool {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build = key.and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"));
    build.ok().and_then(|b| b.parse().ok()).is_none_or(|build: u32| build < 19041)
}

#[cfg(not(windows))]
fn is_missing() -> bool {
    false
}

/// Goes online the first time; it lasts till the launcher closes.
pub fn open(window: &Launcher, home: &Path) {
    let ui = window.global::<Streams>();
    if is_missing() {
        return ui.set_missing(true);
    }
    if TALK.with(|t| t.get().is_some()) {
        return;
    }
    let file = home.join("talk/talk.json");
    let mut kept: Kept = home::read(&file);
    if net::read_code(&kept.code).as_ref() != Some(&kept.code) {
        kept.code = net::new_code();
        let _ = home::save(&file, &kept);
    }
    ui.set_code(net::show_code(&kept.code).into());
    if let Some(other) = net::read_code(&kept.other) {
        ui.set_other(net::show_code(&other).into());
    }

    let mixer = Mixer::new();
    let places: [Arc<Place>; 3] = Default::default();
    let videos = [
        video::receive(places[0].clone(), shower(|ui, image| ui.set_screen(image))),
        video::receive(places[1].clone(), shower(|ui, image| ui.set_camera(image))),
    ];
    let net = {
        let (mixer, videos) = (mixer.clone(), Mutex::new(videos.clone()));
        Net::start(&kept.code, move |event| match event {
            Event::Sound(voice, number, packet) => mixer.put(voice, number, &packet),
            Event::Frame(video, frame) => {
                let _ = videos.lock().unwrap()[video as usize].send(Some(frame));
            }
            Event::Ended(video) => {
                let _ = videos.lock().unwrap()[video as usize].send(None);
            }
            event => later(move |app| app.hear(event)),
        })
    };
    let app: &'static Talk = Box::leak(Box::new(Talk {
        ui: window.as_weak(),
        file,
        net,
        mixer,
        videos,
        own: places[2].clone(),
        state: RefCell::new(State { kept, ..Default::default() }),
    }));
    TALK.with(|a| a.set(app).ok());
    ui.on_placed(move |which, w, h| places[which as usize].set(w as u32, h as u32));
    ui.on_join(|| app.join());
    ui.on_leave(|| app.leave());
    ui.on_toggle(|what| app.toggle(what as usize));
    ui.on_answer(|id| app.answer(&id));
    window.invoke_measure_streams();
    // Else a thread sleeps for half a frame longer than asked.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
}

/// Hangs up, if there is someone.
pub fn leave() {
    if let Some(app) = TALK.with(|t| t.get().copied()) {
        app.leave();
    }
}

/// The other side learns of it at once.
pub fn close() {
    if TALK.with(|t| t.get().is_some_and(|app| app.call() != Call::Idle)) {
        leave();
        thread::sleep(Duration::from_millis(200));
    }
}
