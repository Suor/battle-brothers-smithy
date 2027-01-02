//! By the desktop's portal: it asks what to show, a screen or a window, and PipeWire brings it.
use super::{
    STUCK,
    sound::system::is_over,
    video::{FPS, Shot, Slot},
};
use ashpd::desktop::{
    PersistMode,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use pipewire::{
    self as pw,
    context::ContextRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        param::{
            ParamType,
            format::{FormatProperties, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{Pod, Value, object, property, serialize::PodSerializer},
        utils::{Direction, Fraction, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamRc},
};
use std::{
    io::Cursor,
    os::fd::OwnedFd,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

/// Why it is over by itself; `None` when the user has chosen nothing or stopped it in the system.
pub type Why = Option<String>;

/// The connection to the portal is one for the program and dies with what it was made in.
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    let mut one = tokio::runtime::Builder::new_multi_thread();
    one.worker_threads(1).enable_all().build().unwrap()
});

pub fn start(
    give: Arc<Slot<Shot>>,
    stop: Arc<AtomicBool>,
    began: impl FnOnce() + Send + 'static,
    over: impl FnOnce(Why) + Send + 'static,
) {
    thread::spawn(move || {
        let why = RUNTIME.block_on(async {
            let proxy = Screencast::new().await?;
            // So it is when it has started before the desktop's own part, and stays so.
            if proxy.get_property::<u32>("AvailableCursorModes").await.is_ok_and(|m| m == 0) {
                return Ok(Some(STUCK.to_string()));
            }
            let session = proxy.create_session(Default::default()).await?;
            let what = SelectSourcesOptions::default()
                .set_cursor_mode(CursorMode::EMBEDDED)
                .set_sources(SourceType::MONITOR | SourceType::WINDOW)
                .set_multiple(false)
                .set_persist_mode(PersistMode::DoNot);
            proxy.select_sources(&session, what).await?;
            let chosen = proxy.start(&session, None, Default::default()).await?.response()?;
            let Some(stream) = chosen.streams().first() else { return Ok(None) };
            let node = stream.pipe_wire_node_id();
            let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
            began();
            // The session lives while this does.
            let done = stop.clone();
            let taken = tokio::task::spawn_blocking(move || take(Some(fd), node, give, done));
            let taken = taken.await.unwrap();
            let _ = session.close().await;
            Ok(taken.err().map(|e| e.to_string()))
        });
        let why = match why {
            Ok(why) => why,
            Err(ashpd::Error::Response(_)) => None,
            Err(e) => Some(ashpd::Error::to_string(&e)),
        };
        if !stop.load(Relaxed) {
            over(why);
        }
    });
}

/// Until `stop` or the end of the stream.
pub fn take(
    fd: Option<OwnedFd>,
    node: u32,
    give: Arc<Slot<Shot>>,
    stop: Arc<AtomicBool>,
) -> Result<(), pw::Error> {
    pw::init();
    let main = MainLoopRc::new(None)?;
    let context = ContextRc::new(&main, None)?;
    let core = match fd {
        Some(fd) => context.connect_fd_rc(fd, None)?,
        None => context.connect_rc(None)?,
    };
    let stream = StreamRc::new(core, "Camp Smithy", properties! {
        *keys::MEDIA_TYPE => "Video",
        *keys::MEDIA_CATEGORY => "Capture",
        *keys::MEDIA_ROLE => "Screen",
    })?;
    let (ended, timer_main) = (main.clone(), main.clone());
    let mut connected = false;
    let _listener = stream
        .add_local_listener_with_user_data(VideoInfoRaw::default())
        .state_changed(move |_, _, _, new| {
            // It starts unconnected.
            if is_over(&new) && connected {
                ended.quit();
            }
            connected |= !is_over(&new);
        })
        .param_changed(|_, info, id, param| {
            if let Some(param) = param.filter(|_| id == ParamType::Format.as_raw()) {
                let _ = info.parse(param);
            }
        })
        .process(move |stream, info| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let (w, h) = (info.size().width, info.size().height);
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (from, stride) = (data.chunk().offset() as usize, data.chunk().stride() as usize);
            // Of the cursor alone.
            if data.chunk().size() == 0 || w == 0 {
                return;
            }
            let row = w as usize * 4;
            let Some(bytes) = data.data().and_then(|d| d.get(from..)) else { return };
            if stride < row || bytes.len() < stride * (h as usize - 1) + row {
                return;
            }
            let mut pixels = Vec::with_capacity(row * h as usize);
            for line in bytes.chunks(stride).take(h as usize) {
                pixels.extend_from_slice(&line[..row]);
            }
            let is_bgr = matches!(info.format(), VideoFormat::BGRx | VideoFormat::BGRA);
            give.put(Shot { data: pixels, width: w, height: h, is_bgr });
        })
        .register()?;
    let format = object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(
            FormatProperties::VideoFormat, Choice, Enum, Id,
            VideoFormat::BGRx, VideoFormat::BGRx, VideoFormat::BGRA,
            VideoFormat::RGBx, VideoFormat::RGBA
        ),
        property!(
            FormatProperties::VideoSize, Choice, Range, Rectangle,
            Rectangle { width: 1920, height: 1080 },
            Rectangle { width: 1, height: 1 },
            Rectangle { width: 16384, height: 16384 }
        ),
        property!(
            FormatProperties::VideoFramerate, Choice, Range, Fraction,
            Fraction { num: FPS, denom: 1 },
            Fraction { num: 0, denom: 1 },
            Fraction { num: 1000, denom: 1 }
        ),
    );
    let format = PodSerializer::serialize(Cursor::new(vec![]), &Value::Object(format));
    let format = format.unwrap().0.into_inner();
    stream.connect(
        Direction::Input,
        Some(node),
        StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
        &mut [Pod::from_bytes(&format).unwrap()],
    )?;
    let timer = main.loop_().add_timer(move |_| {
        if stop.load(Relaxed) {
            timer_main.quit();
        }
    });
    let often = Duration::from_millis(100);
    let _ = timer.update_timer(Some(often), Some(often));
    main.run();
    Ok(())
}
