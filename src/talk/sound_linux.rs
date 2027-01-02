//! By PipeWire.
use super::RATE;
use pipewire::{
    self as pw,
    context::ContextRc,
    keys,
    link::Link,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        self,
        param::{ParamType, audio::{AudioFormat, AudioInfoRaw}},
        pod::{Object, Pod, Value, serialize::PodSerializer},
        utils::{Direction, SpaTypes},
    },
    stream::{StreamFlags, StreamRc, StreamState},
    types::ObjectType,
};
use std::{cell::RefCell, collections::HashMap, io::Cursor, rc::Rc, sync::mpsc, thread};

/// Of all the nodes here, by which they are told from those of other programs.
const OURS: &str = "camp-smithy-stream";

/// Dropped, stops it.
pub struct Running(pw::channel::Sender<()>);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

enum Body {
    Play(Box<dyn FnMut(&mut [f32]) + Send>),
    Take(Box<dyn FnMut(&[f32]) + Send>),
}

pub fn play(fill: impl FnMut(&mut [f32]) + Send + 'static) -> Result<Running, String> {
    start("voice", 2, Body::Play(Box::new(fill)))
}

pub fn mic(take: impl FnMut(&[f32]) + Send + 'static) -> Result<Running, String> {
    start("mic", 1, Body::Take(Box::new(take)))
}

/// Of all the programs but this one.
pub fn desktop(take: impl FnMut(&[f32]) + Send + 'static) -> Result<Running, String> {
    start("desktop", 2, Body::Take(Box::new(take)))
}

fn start(role: &'static str, channels: u32, body: Body) -> Result<Running, String> {
    let (stop, stopped) = pw::channel::channel();
    let (told, ready) = mpsc::channel();
    thread::spawn(move || {
        if let Err(e) = run(role, channels, body, stopped, &told) {
            let _ = told.send(Err(e.to_string()));
        }
    });
    ready.recv().unwrap_or_else(|e| Err(e.to_string()))?;
    Ok(Running(stop))
}

fn run(
    role: &str,
    channels: u32,
    body: Body,
    stopped: pw::channel::Receiver<()>,
    told: &mpsc::Sender<Result<(), String>>,
) -> Result<(), pw::Error> {
    pw::init();
    let main = MainLoopRc::new(None)?;
    let context = ContextRc::new(&main, None)?;
    let core = context.connect_rc(None)?;
    let _stop = stopped.attach(main.loop_(), {
        let main = main.clone();
        move |()| main.quit()
    });
    let is_out = matches!(body, Body::Play(_));
    let mut props = properties! {
        *keys::NODE_NAME => format!("{OURS}-{role}"),
        *keys::NODE_DESCRIPTION => "Camp Smithy",
        *keys::MEDIA_TYPE => "Audio",
        *keys::MEDIA_CATEGORY => if is_out { "Playback" } else { "Capture" },
        *keys::MEDIA_ROLE => if role == "desktop" { "Production" } else { "Communication" },
        *keys::NODE_LATENCY => format!("480/{RATE}"),
    };
    let is_linked = role == "desktop";
    if is_linked {
        // Linked below, to each program by itself.
        props.insert("node.autoconnect", "false");
        props.insert("node.dont-reconnect", "true");
        props.insert("node.always-process", "true");
    }
    let stream = StreamRc::new(core.clone(), "Camp Smithy", props)?;
    let _listener = stream
        .add_local_listener_with_user_data(body)
        .process(move |stream, body| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let wanted = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let frame = 4 * channels as usize;
            match body {
                Body::Play(fill) => {
                    let Some(bytes) = data.data() else { return };
                    let room = bytes.len() / frame;
                    let count = if wanted == 0 { room.min(480) } else { room.min(wanted) };
                    fill(floats(&mut bytes[..count * frame]));
                    let chunk = data.chunk_mut();
                    *chunk.offset_mut() = 0;
                    *chunk.stride_mut() = frame as i32;
                    *chunk.size_mut() = (count * frame) as u32;
                }
                Body::Take(take) => {
                    let (from, size) = (data.chunk().offset(), data.chunk().size());
                    let (from, size) = (from as usize, size as usize / frame * frame);
                    if let Some(bytes) = data.data().and_then(|d| d.get_mut(from..from + size)) {
                        take(floats(bytes));
                    }
                }
            }
        })
        .register()?;
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels);
    if channels == 2 {
        let mut places = [0; spa::param::audio::MAX_CHANNELS];
        places[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        places[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(places);
    }
    let format = Value::Object(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    let format = PodSerializer::serialize(Cursor::new(vec![]), &format).unwrap().0.into_inner();
    let mut flags = StreamFlags::MAP_BUFFERS;
    if !is_linked {
        flags |= StreamFlags::AUTOCONNECT;
    }
    let direction = if is_out { Direction::Output } else { Direction::Input };
    stream.connect(direction, None, flags, &mut [Pod::from_bytes(&format).unwrap()])?;
    let _ = told.send(Ok(()));
    if !is_linked {
        main.run();
        return Ok(());
    }

    let registry = core.get_registry_rc()?;
    let graph = Rc::new(RefCell::new(Graph::default()));
    let (added, removed) = (graph.clone(), graph);
    let _watch = registry
        .add_listener_local()
        .global(move |it| {
            let Some(props) = it.props else { return };
            let mut graph = added.borrow_mut();
            graph.add(it.id, &it.type_, &|key| props.get(key).map(String::from));
            graph.link(stream.node_id(), |ports| {
                let [from, to] = ports.map(|p| p.to_string());
                core.create_object::<Link>("link-factory", &properties! {
                    *keys::LINK_OUTPUT_PORT => from,
                    *keys::LINK_INPUT_PORT => to,
                }).ok()
            });
        })
        .global_remove(move |id| removed.borrow_mut().remove(id))
        .register();
    main.run();
    Ok(())
}

fn floats(bytes: &mut [u8]) -> &mut [f32] {
    // Buffers of sound are aligned.
    let (_, floats, _) = unsafe { bytes.align_to_mut() };
    floats
}

struct Port {
    node: u32,
    is_out: bool,
    channel: String,
}

/// Programs that sound, and what of them is linked to us.
struct Graph<L = Link> {
    sounding: Vec<u32>,
    ports: HashMap<u32, Port>,
    links: HashMap<[u32; 2], L>,
}

impl<L> Default for Graph<L> {
    fn default() -> Self {
        Self { sounding: vec![], ports: HashMap::new(), links: HashMap::new() }
    }
}

impl<L> Graph<L> {
    fn add(&mut self, id: u32, kind: &ObjectType, prop: &dyn Fn(&str) -> Option<String>) {
        match kind {
            ObjectType::Node => {
                let is_ours = prop("node.name").is_some_and(|n| n.starts_with(OURS));
                if prop("media.class").as_deref() == Some("Stream/Output/Audio") && !is_ours {
                    self.sounding.push(id);
                }
            }
            ObjectType::Port => {
                let Some(node) = prop("node.id").and_then(|n| n.parse().ok()) else { return };
                let is_out = prop("port.direction").as_deref() == Some("out");
                let channel = prop("audio.channel").unwrap_or_default();
                self.ports.insert(id, Port { node, is_out, channel });
            }
            _ => {}
        }
    }

    fn remove(&mut self, id: u32) {
        self.sounding.retain(|n| *n != id);
        self.ports.remove(&id);
        self.links.retain(|ports, _| !ports.contains(&id));
    }

    /// Ports of one program and ours to be linked.
    fn link(&mut self, ours: u32, mut make: impl FnMut([u32; 2]) -> Option<L>) {
        for (from, port) in &self.ports {
            if !port.is_out || !self.sounding.contains(&port.node) {
                continue;
            }
            for (to, our) in &self.ports {
                let is_ours = our.node == ours && !our.is_out;
                // Other channels go to both sides.
                let is_same = port.channel == our.channel
                    || !matches!(port.channel.as_str(), "FL" | "FR");
                if is_ours && is_same && !self.links.contains_key(&[*from, *to])
                    && let Some(link) = make([*from, *to])
                {
                    self.links.insert([*from, *to], link);
                }
            }
        }
    }
}

/// Of a stream that has gone by itself.
pub fn is_over(state: &StreamState) -> bool {
    matches!(state, StreamState::Error(_) | StreamState::Unconnected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_others_to_us() {
        let mut graph = Graph::<()>::default();
        let node = |graph: &mut Graph<()>, id, name: &str| {
            graph.add(id, &ObjectType::Node, &|key| match key {
                "node.name" => Some(name.into()),
                "media.class" => Some("Stream/Output/Audio".into()),
                _ => None,
            });
        };
        let port = |graph: &mut Graph<()>, id, node: u32, way: &str, channel: &str| {
            graph.add(id, &ObjectType::Port, &|key| match key {
                "node.id" => Some(node.to_string()),
                "port.direction" => Some(way.into()),
                "audio.channel" => Some(channel.into()),
                _ => None,
            });
        };
        node(&mut graph, 1, "game");
        node(&mut graph, 2, "camp-smithy-stream-voice");
        node(&mut graph, 3, "mono");
        port(&mut graph, 11, 1, "out", "FL");
        port(&mut graph, 12, 1, "out", "FR");
        port(&mut graph, 21, 2, "out", "FL");
        port(&mut graph, 31, 3, "out", "MONO");
        port(&mut graph, 91, 9, "in", "FL");
        port(&mut graph, 92, 9, "in", "FR");
        let linked = |graph: &mut Graph<()>| {
            let mut all = vec![];
            graph.link(9, |ports| {
                all.push(ports);
                Some(())
            });
            all.sort();
            all
        };
        assert_eq!(linked(&mut graph), [[11, 91], [12, 92], [31, 91], [31, 92]]);
        assert_eq!(linked(&mut graph), [[0; 2]; 0]);
        graph.remove(11);
        port(&mut graph, 11, 1, "out", "FL");
        assert_eq!(linked(&mut graph), [[11, 91]]);
    }
}
