//! One launcher at a time: one started again brings the first to the front instead.
use crate::{Launcher, home};
use slint::{
    ComponentHandle,
    winit_030::{WinitWindowAccessor, winit::window::Window},
};
use std::{
    env,
    fs::{File, TryLockError},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    thread,
    time::Duration,
};

/// Held while the launcher runs, the system lets it go whatever happens.
const LOCK: &str = "running.lock";
/// Where the one that runs listens.
const PORT: &str = "running.port";
/// The port may be one of before, belonging to another program now.
const HEARD: u8 = b'!';

/// Of the only launcher with this home.
pub struct Single {
    _lock: Option<File>,
    calls: Option<TcpListener>,
}

/// None when there is another one, which shows itself then.
pub fn claim(home: &Path) -> Option<Single> {
    let lock = std::fs::create_dir_all(home).and_then(|_| File::create(home.join(LOCK)));
    let Ok(lock) = lock else { return Some(Single { _lock: None, calls: None }) };
    if let Err(TryLockError::WouldBlock) = lock.try_lock() {
        // It may be only starting.
        for _ in 0..20 {
            if call(home).is_ok() {
                return None;
            }
            thread::sleep(Duration::from_millis(100));
        }
        // It hangs: better two than none.
        return Some(Single { _lock: None, calls: None });
    }
    let calls = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|calls| {
        home::write(&home.join(PORT), calls.local_addr()?.port().to_string().as_bytes())?;
        Ok(calls)
    });
    Some(Single { _lock: Some(lock), calls: calls.ok() })
}

fn call(home: &Path) -> io::Result<()> {
    let port = std::fs::read_to_string(home.join(PORT))?;
    let port: u16 = port.parse().map_err(io::Error::other)?;
    let mut first = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    first.set_read_timeout(Some(Duration::from_secs(1)))?;
    // Only the program the user has just started may pass the focus on.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        AllowSetForegroundWindow(ASFW_ANY);
    }
    writeln!(first, "{}", env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default())?;
    let mut answer = [0];
    first.read_exact(&mut answer)?;
    if answer == [HEARD] { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
}

impl Single {
    /// `show` gets the desktop's permission to take the focus, "" for none.
    pub fn listen(&mut self, show: impl Fn(String) + Send + 'static) {
        let Some(calls) = self.calls.take() else { return };
        thread::spawn(move || {
            for mut stream in calls.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut token = String::new();
                if BufReader::new((&stream).take(1000)).read_line(&mut token).is_ok() {
                    let _ = stream.write_all(&[HEARD]);
                    show(token.trim_end().to_string());
                }
            }
        });
    }
}

pub fn show(ui: &Launcher, token: &str) {
    ui.window().with_winit_window(|window: &Window| {
        window.set_minimized(false);
        window.focus_window();
        #[cfg(target_os = "linux")]
        wayland::activate(window, token);
        #[cfg(not(target_os = "linux"))]
        let _ = token;
    });
}

/// Winit has no way to focus a window there.
#[cfg(target_os = "linux")]
mod wayland {
    use slint::winit_030::winit::{
        raw_window_handle::{
            HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
        },
        window::Window,
    };
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle,
        backend::{Backend, ObjectId},
        delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
    };
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

    struct Nothing;
    delegate_noop!(Nothing: XdgActivationV1);

    impl Dispatch<WlRegistry, GlobalListContents> for Nothing {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    pub fn activate(window: &Window, token: &str) -> Option<()> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // Both belong to the window, which outlives the call.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let surface = handle.surface.as_ptr().cast();
        let surface = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface) }.ok()?;
        let connection = Connection::from_backend(backend);
        let surface = WlSurface::from_id(&connection, surface).ok()?;
        let (globals, queue) = registry_queue_init::<Nothing>(&connection).ok()?;
        let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
        activation.activate(token.into(), &surface);
        activation.destroy();
        connection.flush().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn the_second_calls_the_first() {
        let dir = crate::testing::Temp::new();
        let home = dir.path("home");
        let mut first = claim(&home).unwrap();
        let (told, calls) = channel();
        first.listen(move |token| told.send(token).unwrap());
        assert!(claim(&home).is_none());
        let token = env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
        assert_eq!(calls.recv().unwrap(), token);
        // The port is left of it, as after a crash.
        drop(first);
        assert!(claim(&home).unwrap().calls.is_some());
    }
}
