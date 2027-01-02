#![windows_subsystem = "windows"]
//! Two show each other their screens and cameras, and hear each other.

mod camera;
// Of the launcher, whose settings and looks are ours too.
#[allow(dead_code)]
#[path = "../../src/home.rs"]
mod home;
mod net;
#[cfg_attr(windows, path = "screen_windows.rs")]
#[cfg_attr(not(windows), path = "screen_linux.rs")]
mod screen;
#[path = "../../src/single.rs"]
mod single;
#[allow(dead_code)]
#[path = "../../src/skin.rs"]
mod skin;
mod sound;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../src/temp.rs"]
mod testing;
#[cfg(feature = "trial")]
mod trial;
mod video;
#[allow(dead_code)]
#[path = "../../src/window.rs"]
mod window;

use home::Settings;
use net::{Event, Net, Video, Voice};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, VecModel, Weak};
use sound::{Mixer, system::Running};
use std::{
    cell::{OnceCell, RefCell},
    io::Write,
    path::PathBuf,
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

slint::include_modules!();
/// As the launcher's files call it.
use Stream as Launcher;

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// Runs in the window's thread.
fn later(what: impl FnOnce(&'static App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = APP.with(|a| a.get().copied()) {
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

struct App {
    ui: Weak<Stream>,
    file: PathBuf,
    net: Net,
    mixer: Mixer,
    videos: [Sender<Option<Vec<u8>>>; 2],
    /// Of our camera in the window.
    own: Arc<Place>,
    state: RefCell<State>,
}

/// Gives the window only the last picture, however slow it is.
fn shower(set: fn(&Stream, Image)) -> impl Fn(Option<Pixels>) + Send + 'static {
    let last: Arc<Mutex<Option<Option<Pixels>>>> = Arc::default();
    move |pixels| {
        if last.lock().unwrap().replace(pixels).is_some() {
            return;
        }
        let last = last.clone();
        later(move |app| {
            let Some(pixels) = last.lock().unwrap().take() else { return };
            set(&app.ui(), pixels.map(Image::from_rgba8).unwrap_or_default());
        });
    }
}

impl App {
    fn ui(&self) -> Stream {
        self.ui.unwrap()
    }

    fn say(&self, ru: &str, en: &str) -> String {
        if self.ui().global::<Tr>().get_ru() { ru } else { en }.into()
    }

    fn hear(&self, event: Event) {
        let ui = self.ui();
        match event {
            Event::Online => ui.set_online(true),
            Event::Joined => {
                self.mixer.clear();
                ui.set_notice(Notice::default());
                ui.set_relayed(false);
                ui.set_talk(Talk::On);
                self.play();
            }
            Event::Relayed(is) => ui.set_relayed(is),
            Event::Lost => ui.set_talk(Talk::Lost),
            Event::Left | Event::Busy => {
                // Both said and left here already
                let was_on = ui.get_talk() != Talk::Idle;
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
        self.ui().set_notice(Notice {
            text: text.into(),
            button: button.into(),
            id: id.into(),
            bad: id != LEFT,
        });
    }

    /// Nothing that was shared goes to whoever joins next.
    fn over(&self) {
        self.ui().set_talk(Talk::Idle);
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
                Ok(running) if app.ui().get_talk() != Talk::Idle => {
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
        let ui = self.ui();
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
        ui.set_notice(Notice::default());
        ui.set_talk(Talk::Calling);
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
        self.ui().set_notice(Notice::default());
        match id {
            "join" => self.join(),
            "play" => self.play(),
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
        self.ui().set_shares(Rc::new(VecModel::from(s.shares.to_vec())).into());
    }

    fn stop(&self, what: usize) {
        let sharing = {
            let mut s = self.state.borrow_mut();
            s.turns[what] += 1;
            s.sharing[what].take()
        };
        drop(sharing);
        if what == CAMERA {
            self.ui().set_own(Image::default());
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

/// The launcher's home, which it gives when it isn't the usual one.
fn home_dir() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--home" {
            return args.next().map(PathBuf::from).unwrap_or_else(home::default_dir);
        }
    }
    home::default_dir()
}

fn main() -> Result<(), slint::PlatformError> {
    let launcher = home_dir();
    // Apart from the program, which is replaced as a whole.
    let home = launcher.join("talk");
    let Some(mut single) = single::claim(&home) else { return Ok(()) };
    let placer = window::Placer::default();
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_custom_application_handler(placer.clone())
        .select()?;
    // The launcher's entry in the menu, for its icon.
    #[cfg(target_os = "linux")]
    let _ = slint::set_xdg_app_id("bbm-launcher");
    let settings: Settings = home::read(&launcher.join("settings.json"));
    let file = home.join("talk.json");
    let mut kept: Kept = home::read(&file);
    if net::read_code(&kept.code).as_ref() != Some(&kept.code) {
        kept.code = net::new_code();
        let _ = home::save(&file, &kept);
    }

    skin::load_fonts();
    let ui = Stream::new()?;
    *placer.0.borrow_mut() = Some((ui.as_weak(), None));
    skin::load(&ui);
    skin::wear(&ui, &settings.skin);
    skin::set_buttons(&ui, &settings.buttons);
    ui.global::<Tr>().set_ru(settings.ru);
    let pics = ui.global::<Pics>();
    let boards = skin::boards();
    pics.on_boards(move |id, w, h| boards(&id, w, h));
    pics.on_sheet(skin::sheet());
    pics.on_icon(skin::icon());
    ui.set_code(net::show_code(&kept.code).into());
    if let Some(other) = net::read_code(&kept.other) {
        ui.set_other(net::show_code(&other).into());
    }

    let mixer = Mixer::new();
    let places: [Arc<Place>; 3] = Default::default();
    let videos = [
        video::receive(places[0].clone(), shower(Stream::set_screen)),
        video::receive(places[1].clone(), shower(Stream::set_camera)),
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
    let app: &'static App = Box::leak(Box::new(App {
        ui: ui.as_weak(),
        file,
        net,
        mixer,
        videos,
        own: places[2].clone(),
        state: RefCell::new(State { kept, ..Default::default() }),
    }));
    APP.with(|a| a.set(app).ok());
    ui.on_placed(move |which, w, h| places[which as usize].set(w as u32, h as u32));
    ui.on_join(|| app.join());
    ui.on_leave(|| app.leave());
    ui.on_toggle(|what| app.toggle(what as usize));
    ui.on_answer(|id| app.answer(&id));
    ui.on_leave_window(|| {
        let _ = slint::quit_event_loop();
    });
    ui.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    #[cfg(windows)]
    let _clock = window::keep_pace(&ui);
    // Else a thread sleeps for half a frame longer than asked.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
    single.listen(|token| later(move |app| single::show(&app.ui(), &token)));
    ui.run()?;
    drop(single);
    // The other side learns of it at once.
    app.leave();
    thread::sleep(Duration::from_millis(200));
    Ok(())
}
