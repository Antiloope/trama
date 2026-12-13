// SPDX-License-Identifier: GPL-3.0-or-later

//! The server as a black box: started inside the test with no sound card,
//! on a free port and a temporary user data folder, and driven through its
//! API the way the command line and the web page drive it.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use tempfile::TempDir;
use trama::api::{
    Action, AddRequest, CHANGES_PATH, Cell, Change, ChannelRequest, ChopRequest, ConnectRequest,
    ConnectionInfo, ControlRequest, DeviceInfo, DisconnectRequest, Event, GridSize, ImportRequest,
    LEARN_PATH, LoadRequest, ModuleInfo, Note, Offers, PadSample, Part, Place, ProbeRequest,
    Project, RemoveRequest, ReplaceRequest, ResampleRequest, STATUS_PATH, SampleRequest,
    SavePresetRequest, SaveRequest, SettingsRequest, Status, UnloadRequest, UsePresetRequest,
    UseRequest,
};
use trama::client::{Client, Unsaved};
use trama::project::file::{GainEntry, MetronomeEntry, ModuleEntry, SamplerEntry, SequencerEntry};
use trama::project::gear::{DeviceEntry, GridEntry, SynthEntry, SystemDevice};
use trama::server::{AudioOptions, Server, ServerConfig, StartError};
use trama::settings::Settings;
use trama::user_data::{Running, UserData};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const TIMEOUT: Duration = Duration::from_secs(5);

struct TestServer {
    server: Server,
    data: UserData,
    _folder: TempDir,
}

fn start() -> TestServer {
    let folder = tempfile::tempdir().unwrap();
    let data = UserData::at(folder.path().join("trama"));
    TestServer {
        server: start_on(&data),
        data,
        _folder: folder,
    }
}

fn start_on(data: &UserData) -> Server {
    Server::start(ServerConfig {
        port: 0,
        user_data: data.clone(),
        hardware: false,
        audio: AudioOptions::default(),
    })
    .unwrap()
}

fn scratch(unsaved: bool) -> Project {
    Project {
        folder: None,
        unsaved,
        autosave: true,
    }
}

fn module(name: &str, kind: &str) -> ModuleInfo {
    ModuleInfo {
        name: name.into(),
        kind: kind.into(),
    }
}

/// A sequencer of four steps and four rows.
fn add_sequencer(client: &Client, name: &str) {
    client
        .add(&AddRequest {
            name: name.into(),
            module: ModuleEntry::StepSequencer(SequencerEntry {
                steps: 4,
                rows: 4,
                ..SequencerEntry::default()
            }),
        })
        .unwrap();
}

fn add_gain(client: &Client, name: &str) {
    client
        .add(&AddRequest {
            name: name.into(),
            module: ModuleEntry::Gain(GainEntry::default()),
        })
        .unwrap();
}

fn connect(client: &Client, from: &str, to: &str) -> Vec<String> {
    client
        .connect(&ConnectRequest {
            from: from.into(),
            to: to.into(),
            map: None,
            curve: None,
            lights: true,
        })
        .unwrap()
        .connections
        .into_iter()
        .map(|c| c.text)
        .collect()
}

/// Sends a request and leaves it waiting for its answer.
fn raw_post(port: u16, path: &str, body: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    stream
}

fn texts(connections: &[ConnectionInfo]) -> Vec<&str> {
    connections.iter().map(|c| c.text.as_str()).collect()
}

/// Events until one that `wanted` picks.
fn wait_for(socket: &mut Socket, wanted: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        let event = next_event(socket);
        let found = wanted(&event);
        events.push(event);
        if found {
            return events;
        }
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn watch(port: u16) -> Socket {
    let (socket, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}{CHANGES_PATH}")).unwrap();
    if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    }
    socket
}

fn next_event(socket: &mut Socket) -> Event {
    loop {
        if let Message::Text(text) = socket.read().unwrap() {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

fn snapshot(socket: &mut Socket) -> Status {
    match next_event(socket) {
        Event::Snapshot(status) => status,
        other => panic!("expected a snapshot first, got {other:?}"),
    }
}

fn press(module: &str, input: &str) -> ControlRequest {
    ControlRequest {
        module: module.into(),
        input: input.into(),
        cell: None,
        note: None,
        action: Action::Press { velocity: 1.0 },
    }
}

fn transport(playing: bool, bpm: f64) -> Change {
    Change::Transport {
        clock: "clock".into(),
        playing,
        bpm,
    }
}

/// A raw HTTP request, so the test chooses every header.
fn raw_get(port: u16, path: &str, headers: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\n{headers}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn the_scratch_project_starts_with_its_main_clock_stopped() {
    let running = start();
    let status = Client::at(running.server.port()).status().unwrap();
    assert_eq!(status.project, scratch(false));
    assert_eq!(status.sound_card, None);
    assert_eq!(status.modules, vec![module("clock", "clock")]);
    assert!(status.connections.is_empty());
    assert_eq!(status.state, vec![transport(false, 120.0)]);
    assert_eq!(status.warnings, vec!["no sound card, so nothing plays"]);
    assert!(running.data.scratch_project().is_dir());
}

#[test]
fn two_clients_see_the_same_change() {
    let running = start();
    let port = running.server.port();
    let mut first = watch(port);
    let mut second = watch(port);
    for socket in [&mut first, &mut second] {
        assert_eq!(snapshot(socket).state, vec![transport(false, 120.0)]);
    }

    Client::at(port).control(&press("clock", "play")).unwrap();
    for socket in [&mut first, &mut second] {
        assert_eq!(next_event(socket), Event::Change(transport(true, 120.0)));
    }

    let tempo = ControlRequest {
        action: Action::Move { value: 96.0 },
        ..press("clock", "tempo")
    };
    Client::at(port).control(&tempo).unwrap();
    for socket in [&mut first, &mut second] {
        assert_eq!(next_event(socket), Event::Change(transport(true, 96.0)));
    }

    // A client that arrives later starts from where the others are.
    let mut third = watch(port);
    assert_eq!(snapshot(&mut third).state, vec![transport(true, 96.0)]);
}

#[test]
fn stopping_the_server_stops_the_transport_and_lets_clients_go() {
    let running = start();
    let port = running.server.port();
    let mut socket = watch(port);
    snapshot(&mut socket);
    Client::at(port).control(&press("clock", "play")).unwrap();
    assert_eq!(
        next_event(&mut socket),
        Event::Change(transport(true, 120.0))
    );

    running.server.stop();
    assert_eq!(
        next_event(&mut socket),
        Event::Change(transport(false, 120.0))
    );
    loop {
        match socket.read() {
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
    assert!(Client::find(&running.data).is_err());
}

#[test]
fn controls_a_module_does_not_have_are_refused_with_a_reason() {
    let running = start();
    let client = Client::at(running.server.port());
    let refusal = |request: ControlRequest| client.control(&request).unwrap_err().to_string();

    assert_eq!(
        refusal(press("looper", "play")),
        "there is no module looper"
    );
    assert_eq!(
        refusal(press("Clock", "play")),
        "\"Clock\" is not a module name"
    );
    assert_eq!(
        refusal(press("clock", "volume")),
        "module clock has no control input \"volume\""
    );
    assert_eq!(
        refusal(ControlRequest {
            cell: Some(Cell { row: 0, column: 0 }),
            ..press("clock", "play")
        }),
        "input \"play\" of clock is one control: it takes no cell"
    );
    assert_eq!(
        refusal(ControlRequest {
            action: Action::Press { velocity: 2.0 },
            ..press("clock", "play")
        }),
        "a velocity goes from 0.0 to 1.0"
    );
    // Nothing reached the clock.
    assert_eq!(
        client.status().unwrap().state,
        vec![transport(false, 120.0)]
    );
}

#[test]
fn commands_find_the_server_through_the_user_data_folder() {
    let running = start();
    assert_eq!(
        running.data.running_server().unwrap(),
        Some(Running::At {
            port: running.server.port()
        })
    );
    let client = Client::find(&running.data).unwrap();
    assert_eq!(client.port(), running.server.port());

    let data = running.data.clone();
    running.server.stop();
    let error = Client::find(&data).err().unwrap().to_string();
    assert!(error.contains("start one with `trama`"), "{error}");
}

#[test]
fn a_second_server_says_where_the_first_one_is() {
    let running = start();
    let second = Server::start(ServerConfig {
        port: 0,
        user_data: running.data.clone(),
        hardware: false,
        audio: AudioOptions::default(),
    });
    let port = running.server.port();
    match second {
        Err(StartError::AlreadyRunning(Running::At { port: at })) => assert_eq!(at, port),
        Err(other) => panic!("expected AlreadyRunning, got {other}"),
        Ok(_) => panic!("a second server started"),
    }

    let data = running.data.clone();
    running.server.stop();
    let again = Server::start(ServerConfig {
        port: 0,
        user_data: data,
        hardware: false,
        audio: AudioOptions::default(),
    });
    assert!(again.is_ok());
}

#[test]
fn a_port_in_use_is_reported() {
    let running = start();
    let folder = tempfile::tempdir().unwrap();
    let other = Server::start(ServerConfig {
        port: running.server.port(),
        user_data: UserData::at(folder.path().join("trama")),
        hardware: false,
        audio: AudioOptions::default(),
    });
    assert!(matches!(other, Err(StartError::PortTaken(port)) if port == running.server.port()));
}

#[test]
fn the_page_is_served_and_kept_to_itself() {
    let running = start();
    let port = running.server.port();
    let host = format!("Host: localhost:{port}\r\n");
    for (path, kind, part) in [
        (
            "/",
            "text/html",
            "<script type=\"module\" src=\"/app/main.js\"",
        ),
        ("/app/main.js", "text/javascript", "/design/parts.js"),
        ("/app/core/api.js", "text/javascript", "/api/changes"),
        ("/trama.css", "text/css", "var(--panel-width)"),
        ("/design", "text/html", "/design/tokens.css"),
        ("/design/tokens.css", "text/css", "--plan-edge"),
        ("/design/parts.js", "text/javascript", "./parts/knob.js"),
        ("/design/parts/knob.js", "text/javascript", "t-knob"),
        (
            "/design/fonts/OFL-carlito.txt",
            "text/plain",
            "Reserved Font Name",
        ),
    ] {
        let response = raw_get(port, path, &host);
        let lower = response.to_lowercase();
        assert!(response.starts_with("HTTP/1.1 200"), "{path}: {response}");
        assert!(lower.contains(&format!("content-type: {kind}")), "{path}");
        assert!(response.contains(part), "{path}");
        assert!(lower.contains("x-frame-options: deny"), "{path}");
        assert!(lower.contains("frame-ancestors 'none'"), "{path}");
        assert!(lower.contains("script-src 'self';"), "{path}");
    }
}

#[test]
fn the_page_serves_only_its_own_files() {
    let running = start();
    let port = running.server.port();
    let host = format!("Host: localhost:{port}\r\n");
    for path in [
        "/design/nothing.js",
        "/design/../Cargo.toml",
        "/design/parts/",
        "/app/nothing.js",
        "/trama.js",
        "/api/nothing",
    ] {
        let response = raw_get(port, path, &host);
        assert!(response.starts_with("HTTP/1.1 404"), "{path}: {response}");
    }
}

#[test]
fn requests_from_pages_of_other_sites_are_refused() {
    let running = start();
    let port = running.server.port();
    let ok = |response: String| response.starts_with("HTTP/1.1 200");
    let refused = |response: String| response.starts_with("HTTP/1.1 403");

    assert!(ok(raw_get(
        port,
        STATUS_PATH,
        &format!("Host: localhost:{port}\r\n")
    )));
    assert!(ok(raw_get(
        port,
        STATUS_PATH,
        &format!("Host: 127.0.0.1:{port}\r\nOrigin: http://localhost:{port}\r\n")
    )));
    // A name that resolves to this computer, as some attacks arrange.
    assert!(refused(raw_get(
        port,
        STATUS_PATH,
        &format!("Host: example.com:{port}\r\n")
    )));
    assert!(refused(raw_get(port, STATUS_PATH, "")));
    assert!(refused(raw_get(
        port,
        STATUS_PATH,
        &format!("Host: localhost:{port}\r\nOrigin: https://example.com\r\n")
    )));
    assert!(refused(raw_get(
        port,
        STATUS_PATH,
        &format!("Host: localhost:{port}\r\nOrigin: null\r\n")
    )));

    // The changes too: a page of another site cannot watch them.
    let mut request = format!("ws://127.0.0.1:{port}{CHANGES_PATH}")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "https://example.com".parse().unwrap());
    assert!(tungstenite::connect(request).is_err());
}

/// A form on another site can post plain text without the browser asking
/// the server first, but not JSON.
#[test]
fn a_control_must_be_json() {
    let running = start();
    let port = running.server.port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    let body = r#"{"module":"clock","input":"play","action":{"press":{"velocity":1.0}}}"#;
    write!(
        stream,
        "POST /api/control HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: text/plain\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 415"), "{response}");
    let client = Client::at(port);
    assert_eq!(
        client.status().unwrap().state,
        vec![transport(false, 120.0)]
    );
}

#[test]
fn a_patch_built_with_requests_is_saved_and_opens_again() {
    let running = start();
    let port = running.server.port();
    let client = Client::at(port);
    let mut socket = watch(port);
    snapshot(&mut socket);

    add_sequencer(&client, "seq");
    let events = wait_for(
        &mut socket,
        |e| matches!(e, Event::Change(Change::ModuleAdded(info)) if info.name == "seq"),
    );
    assert!(events.contains(&Event::Change(Change::ModuleAdded(module(
        "seq",
        "step-sequencer"
    )))));
    add_gain(&client, "monitor");
    assert_eq!(
        connect(&client, "monitor.out", "audio-out.1"),
        vec!["monitor.out -> audio-out.1"]
    );
    assert_eq!(
        connect(&client, "clock.clock", "seq.clock"),
        vec!["clock.clock -> seq.clock"]
    );
    wait_for(&mut socket, |e| {
        matches!(e, Event::Change(Change::Connected { connection })
            if connection.text == "clock.clock -> seq.clock")
    });
    client
        .control(&ControlRequest {
            cell: Some(Cell { row: 3, column: 2 }),
            ..press("seq", "grid")
        })
        .unwrap();
    let ports = client.ports("seq").unwrap();
    let grid = ports.inputs.iter().find(|p| p.name == "grid").unwrap();
    assert_eq!((grid.kind.as_str(), grid.grid), ("control", Some((4, 4))));
    assert!(ports.outputs.iter().any(|p| p.name == "notes"));
    assert!(client.status().unwrap().project.unsaved);

    let folder = running.data.scratch_project().with_file_name("song");
    client
        .save(&SaveRequest {
            folder: Some(folder.display().to_string()),
        })
        .unwrap();
    let saved = std::fs::read_to_string(folder.join("trama.yaml")).unwrap();
    assert!(saved.contains("- monitor.out -> audio-out.1"), "{saved}");
    assert!(saved.contains("- degree: 3\n"), "{saved}");
    let status = client.status().unwrap();
    let folder = std::fs::canonicalize(&folder).unwrap();
    assert_eq!(
        status.project,
        Project {
            folder: Some(folder.display().to_string()),
            unsaved: false,
            autosave: true
        }
    );
    assert!(
        !running.data.scratch_project().join("trama.yaml").exists(),
        "the scratch project was emptied"
    );

    client.unload(&UnloadRequest::default()).unwrap();
    assert!(matches!(
        wait_for(&mut socket, |e| matches!(e, Event::Snapshot(_))).pop(),
        Some(Event::Snapshot(Status { modules, .. })) if modules == vec![module("clock", "clock")]
    ));

    client
        .load(&LoadRequest {
            folder: folder.display().to_string(),
            discard: false,
        })
        .unwrap();
    let Some(Event::Snapshot(opened)) =
        wait_for(&mut socket, |e| matches!(e, Event::Snapshot(_))).pop()
    else {
        unreachable!()
    };
    assert_eq!(
        opened.modules,
        vec![
            module("clock", "clock"),
            module("seq", "step-sequencer"),
            module("monitor", "gain")
        ]
    );
    assert_eq!(
        texts(&opened.connections),
        ["monitor.out -> audio-out.1", "clock.clock -> seq.clock"]
    );
    assert!(opened.state.contains(&Change::Step {
        module: "seq".into(),
        step: 2,
        note: Some(Note {
            pitch: 39,
            velocity: 127
        })
    }));

    let gone = client
        .remove(&RemoveRequest {
            name: "seq".into(),
            discard: false,
        })
        .unwrap();
    assert_eq!(texts(&gone.connections), ["clock.clock -> seq.clock"]);
    let gone = client
        .disconnect(&DisconnectRequest {
            from: "monitor.out".into(),
            to: "audio-out.1".into(),
            lights: true,
        })
        .unwrap();
    assert_eq!(texts(&gone.connections), ["monitor.out -> audio-out.1"]);
    assert!(client.connections().unwrap().connections.is_empty());
}

#[test]
fn leaving_unsaved_changes_needs_a_word() {
    let running = start();
    let client = Client::at(running.server.port());
    let folder = running.data.scratch_project().with_file_name("song");
    client
        .save(&SaveRequest {
            folder: Some(folder.display().to_string()),
        })
        .unwrap();
    client.autosave(false).unwrap();
    add_gain(&client, "monitor");

    let status = client.status().unwrap();
    assert!(status.project.unsaved && !status.project.autosave);
    let refusal = client.unload(&UnloadRequest::default()).unwrap_err();
    assert!(
        refusal.downcast_ref::<Unsaved>().is_some(),
        "{refusal}: refused as unsaved"
    );
    assert!(
        refusal.to_string().ends_with("has unsaved changes"),
        "{refusal}"
    );
    client.unload(&UnloadRequest { discard: true }).unwrap();

    // The scratch project with something in it asks too.
    add_gain(&client, "monitor");
    let load = LoadRequest {
        folder: std::fs::canonicalize(&folder)
            .unwrap()
            .display()
            .to_string(),
        discard: false,
    };
    let refusal = client.load(&load).unwrap_err();
    assert_eq!(refusal.to_string(), "the scratch project has changes");
    client
        .load(&LoadRequest {
            discard: true,
            ..load
        })
        .unwrap();
    // What was saved before autosave went off: no gain.
    let status = client.status().unwrap();
    assert_eq!(status.modules, vec![module("clock", "clock")]);
    assert!(!status.project.autosave);
}

#[test]
fn an_example_turned_up_is_saved_elsewhere_and_stays_as_it_was() {
    let running = start();
    let client = Client::at(running.server.port());
    let example =
        std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/monitor"))
            .unwrap();
    let written = std::fs::read_to_string(example.join("trama.yaml")).unwrap();
    client
        .load(&LoadRequest {
            folder: example.display().to_string(),
            discard: false,
        })
        .unwrap();
    let level = ControlRequest {
        action: Action::Move { value: -6.0 },
        ..press("mix", "level_1")
    };
    for request in [press("mix", "mute_1"), level] {
        client.control(&request).unwrap();
    }
    let status = client.status().unwrap();
    assert!(status.project.unsaved && !status.project.autosave);

    let copy = running.data.scratch_project().with_file_name("my-monitor");
    client
        .save(&SaveRequest {
            folder: Some(copy.display().to_string()),
        })
        .unwrap();
    let saved = std::fs::read_to_string(copy.join("trama.yaml")).unwrap();
    assert!(
        saved.contains("    strips:\n    - level_db: -6.0\n      pan: 0.0\n      muted: false\n"),
        "{saved}"
    );
    assert_eq!(
        std::fs::read_to_string(example.join("trama.yaml")).unwrap(),
        written,
        "the example is as it was"
    );
}

#[test]
fn the_scratch_project_survives_a_restart() {
    let running = start();
    let client = Client::at(running.server.port());
    add_sequencer(&client, "seq");
    let data = running.data.clone();
    running.server.stop();

    let again = start_on(&data);
    let status = Client::at(again.port()).status().unwrap();
    assert_eq!(status.project, scratch(true));
    assert_eq!(
        status.modules,
        vec![module("clock", "clock"), module("seq", "step-sequencer")]
    );
}

#[test]
fn the_scratch_project_keeps_its_devices_over_a_restart() {
    let running = start();
    let client = Client::at(running.server.port());
    client
        .use_device(&UseRequest {
            name: "joy".into(),
            device: DeviceEntry::Gamepad(SystemDevice::default()),
            discard: false,
        })
        .unwrap();
    let data = running.data.clone();
    running.server.stop();

    let again = start_on(&data);
    let status = Client::at(again.port()).status().unwrap();
    assert_eq!(status.project, scratch(true));
    let names: Vec<_> = status.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["joy"]);
}

#[test]
fn a_project_that_cannot_be_read_changes_nothing() {
    let running = start();
    let client = Client::at(running.server.port());
    add_gain(&client, "monitor");
    let folder = running.data.scratch_project().with_file_name("broken");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("trama.yaml"),
        "version: 1\nmodules:\n  seq:\n    kind: step-sequencer\n    scale: lydian\n",
    )
    .unwrap();
    let error = client
        .load(&LoadRequest {
            folder: folder.display().to_string(),
            discard: true,
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("module seq: the scale is one of"), "{error}");
    let refusal = client
        .load(&LoadRequest {
            folder: "song".into(),
            discard: true,
        })
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("absolute"), "{refusal}");
    assert_eq!(
        client.status().unwrap().modules,
        vec![module("clock", "clock"), module("monitor", "gain")]
    );
}

#[test]
fn connections_that_cannot_be_made_say_why() {
    let running = start();
    let client = Client::at(running.server.port());
    add_sequencer(&client, "seq");
    let refusal = |from: &str, to: &str| {
        client
            .connect(&ConnectRequest {
                from: from.into(),
                to: to.into(),
                map: None,
                curve: None,
                lights: true,
            })
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        refusal("controller.pads:1-4,1-4", "seq.grid"),
        "there is no device called controller"
    );
    assert_eq!(
        refusal("seq.notes", "seq.nothing"),
        "module seq has no input or output called nothing"
    );
    assert!(refusal("seq", "seq.grid").contains("a point is a name, a dot"));
    assert_eq!(
        refusal("clock.clock", "audio-out.1"),
        "clock.clock cannot go to audio-out.1"
    );
}

#[test]
fn devices_join_the_project_and_are_saved_in_its_gear() {
    let running = start();
    let client = Client::at(running.server.port());
    let mut socket = watch(running.server.port());
    snapshot(&mut socket);
    add_sequencer(&client, "seq");
    let grid = DeviceEntry::Grid(GridEntry {
        model: "launchpad-x".into(),
        port: None,
    });
    client
        .use_device(&UseRequest {
            name: "pads".into(),
            device: grid.clone(),
            discard: false,
        })
        .unwrap();
    let pads = DeviceInfo {
        name: "pads".into(),
        kind: "grid".into(),
        looks_for: "launchpad-x".into(),
        connected: None,
        offers: Offers {
            pads: Some(GridSize {
                rows: 8,
                columns: 8,
            }),
            named: [
                "up", "down", "left", "right", "session", "note", "custom", "capture",
            ]
            .map(String::from)
            .to_vec(),
            lights: true,
            ..Offers::default()
        },
        channel: None,
    };
    assert!(matches!(
        wait_for(&mut socket, |e| matches!(e, Event::Change(Change::Device(_)))).pop(),
        Some(Event::Change(Change::Device(info))) if info == pads
    ));
    let refused = client.use_device(&UseRequest {
        name: "pads".into(),
        device: grid,
        discard: false,
    });
    assert!(refused.unwrap_err().to_string().contains("already"));
    let synth = DeviceEntry::MidiSynth(SynthEntry {
        port: Some("My Synth".into()),
        channel: 3,
        ..SynthEntry::default()
    });
    client
        .use_device(&UseRequest {
            name: "mono".into(),
            device: synth,
            discard: false,
        })
        .unwrap();
    let devices = client.devices().unwrap().devices;
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[1].channel, Some(3), "the channel it listens on");
    client
        .channel(&ChannelRequest {
            device: "mono".into(),
            channel: 4,
        })
        .unwrap();
    let devices = client.devices().unwrap().devices;
    assert_eq!(devices[1].channel, Some(4));
    let missing = client.probe(&ProbeRequest {
        device: "mono".into(),
        channel: 1,
    });
    assert!(missing.unwrap_err().to_string().contains("not plugged in"));
    assert!(
        devices.iter().all(|d| d.connected.is_none()),
        "a server without hardware has every device missing"
    );
    assert!(
        client
            .status()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.starts_with("pads (grid, launchpad-x) is missing")),
    );

    assert_eq!(
        connect(&client, "pads.pads:1-4,1-4", "seq.grid"),
        [
            "pads.pads:1-4,1-4 -> seq.grid",
            "seq.grid -> pads.pads:1-4,1-4"
        ]
    );
    connect(&client, "seq.notes", "mono.midi");
    let refused = client.connect(&ConnectRequest {
        from: "seq.notes".into(),
        to: "pads.midi".into(),
        map: None,
        curve: None,
        lights: true,
    });
    assert_eq!(
        refused.unwrap_err().to_string(),
        "pads is a grid: it has no MIDI input"
    );
    let refused = client.replace(&ReplaceRequest {
        name: "pads".into(),
        with: "Another Grid".into(),
        discard: false,
    });
    assert!(refused.unwrap_err().to_string().starts_with("no grid here"));

    let folder = running.data.scratch_project().with_file_name("song");
    client
        .save(&SaveRequest {
            folder: Some(folder.display().to_string()),
        })
        .unwrap();
    let gear = std::fs::read_to_string(folder.join("gear.yaml")).unwrap();
    assert_eq!(
        gear,
        "version: 2\ndevices:\n  pads:\n    kind: grid\n    model: launchpad-x\n  mono:\n    \
         kind: midi-synth\n    port: My Synth\n    channel: 4\n"
    );
    client.unload(&UnloadRequest::default()).unwrap();
    client
        .load(&LoadRequest {
            folder: folder.display().to_string(),
            discard: false,
        })
        .unwrap();
    let opened = client.status().unwrap();
    assert_eq!(opened.devices.len(), 2);
    assert_eq!(
        opened.connections.len(),
        3,
        "the devices' connections open too"
    );

    // The sound card opens the project again.
    let card = DeviceEntry::AudioOutput(SystemDevice {
        device: Some("USB Audio".into()),
    });
    client
        .use_device(&UseRequest {
            name: "audio-out".into(),
            device: card,
            discard: false,
        })
        .unwrap();
    let reopened = client.status().unwrap();
    assert_eq!(reopened.devices.len(), 3);
    assert_eq!(reopened.connections.len(), 3);
    assert!(reopened.project.unsaved, "the sound card is not saved yet");
    client
        .remove(&RemoveRequest {
            name: "audio-out".into(),
            discard: false,
        })
        .unwrap();

    let gone = client
        .remove(&RemoveRequest {
            name: "pads".into(),
            discard: false,
        })
        .unwrap();
    assert_eq!(gone.connections.len(), 2, "the pads and their lights");
    client.save(&SaveRequest::default()).unwrap();
    let gear = std::fs::read_to_string(folder.join("gear.yaml")).unwrap();
    assert!(!gear.contains("pads"), "{gear}");
    client
        .remove(&RemoveRequest {
            name: "mono".into(),
            discard: false,
        })
        .unwrap();
    client.save(&SaveRequest::default()).unwrap();
    assert!(
        !folder.join("gear.yaml").exists(),
        "a project without devices has no gear.yaml"
    );
}

#[test]
fn a_synth_from_a_preset_plays_a_sequencer_and_its_settings_are_inputs() {
    let test = start();
    let client = Client::at(test.server.port());
    let bass = client.preset("bass").unwrap();
    assert!(bass.factory);
    client
        .add(&AddRequest {
            name: "bass".into(),
            module: bass.module.clone(),
        })
        .unwrap();
    add_sequencer(&client, "seq");
    assert_eq!(
        connect(&client, "seq.notes", "bass.notes"),
        ["seq.notes -> bass.notes"]
    );
    connect(&client, "bass.out", "audio-out.1");

    let ports = client.ports("bass").unwrap();
    let cutoff = ports.inputs.iter().find(|p| p.name == "cutoff").unwrap();
    assert_eq!(cutoff.span.as_deref(), Some("20..20000"));
    assert_eq!(cutoff.curve.as_deref(), Some("exponential"));
    assert!(trama::api::describe_ports(&ports).contains("cutoff"));

    client
        .control(&ControlRequest {
            module: "bass".into(),
            input: "cutoff".into(),
            cell: None,
            note: None,
            action: Action::Move { value: 600.0 },
        })
        .unwrap();
    let status = client.status().unwrap();
    assert!(status.modules.contains(&module("bass", "synth")));
}

#[test]
fn the_block_size_is_changed_and_kept_for_this_computer() {
    let test = start();
    let client = Client::at(test.server.port());
    let now = client.settings().unwrap();
    assert_eq!(now.block_size, 256);
    assert_eq!(now.block_sizes, [64, 128, 256, 512, 1024]);
    assert!(!test.data.settings().exists());

    client
        .change_settings(&SettingsRequest {
            block_size: 128,
            discard: false,
        })
        .unwrap();
    assert_eq!(client.settings().unwrap().block_size, 128);
    assert_eq!(
        Settings::load(&test.data.settings()).unwrap(),
        Settings {
            block_size: 128,
            ..Settings::default()
        }
    );

    let refused = client
        .change_settings(&SettingsRequest {
            block_size: 100,
            discard: false,
        })
        .unwrap_err();
    assert!(
        refused.to_string().contains("choose from 64, 128"),
        "{refused}"
    );
    assert_eq!(client.settings().unwrap().block_size, 128);
    assert_eq!(
        Settings::load(&test.data.settings()).unwrap().block_size,
        128
    );
}

#[test]
fn presets_are_saved_listed_and_given_to_modules() {
    let test = start();
    let client = Client::at(test.server.port());
    let factory: Vec<_> = client
        .presets()
        .unwrap()
        .presets
        .into_iter()
        .map(|p| (p.name, p.kind, p.factory))
        .collect();
    assert_eq!(
        factory,
        [
            ("bass".into(), "synth".into(), true),
            ("lead".into(), "synth".into(), true),
            ("pad".into(), "synth".into(), true),
        ]
    );

    client
        .add(&AddRequest {
            name: "keys".into(),
            module: client.preset("pad").unwrap().module,
        })
        .unwrap();
    client
        .control(&ControlRequest {
            module: "keys".into(),
            input: "cutoff".into(),
            cell: None,
            note: None,
            action: Action::Move { value: 333.0 },
        })
        .unwrap();
    client
        .save_preset(&SavePresetRequest {
            module: "keys".into(),
            preset: "dark-pad".into(),
        })
        .unwrap();
    let saved = test.data.presets().join("dark-pad.yaml");
    assert!(
        std::fs::read_to_string(saved)
            .unwrap()
            .contains("cutoff: 333.0")
    );
    let mine = client.preset("dark-pad").unwrap();
    assert!(!mine.factory);

    client
        .add(&AddRequest {
            name: "other".into(),
            module: client.preset("lead").unwrap().module,
        })
        .unwrap();
    client
        .use_preset(&UsePresetRequest {
            preset: "dark-pad".into(),
            module: "other".into(),
        })
        .unwrap();
    let song = tempfile::tempdir().unwrap();
    client
        .save(&SaveRequest {
            folder: Some(song.path().display().to_string()),
        })
        .unwrap();
    let written = std::fs::read_to_string(song.path().join("trama.yaml")).unwrap();
    assert_eq!(written.matches("cutoff: 333.0").count(), 2, "{written}");

    add_gain(&client, "level");
    let refused = client
        .use_preset(&UsePresetRequest {
            preset: "dark-pad".into(),
            module: "level".into(),
        })
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "level is a gain, and the preset is for a synth"
    );
    let refused = client
        .save_preset(&SavePresetRequest {
            module: "clock".into(),
            preset: "tempo".into(),
        })
        .unwrap_err();
    assert!(refused.to_string().contains("main clock"));
    assert!(client.preset("../secrets").is_err());
    assert!(
        client
            .preset("nothing")
            .unwrap_err()
            .to_string()
            .contains("no preset")
    );
}

#[test]
fn a_module_tells_its_settings_as_add_takes_them() {
    let test = start();
    let client = Client::at(test.server.port());
    client
        .add(&AddRequest {
            name: "keys".into(),
            module: client.preset("pad").unwrap().module,
        })
        .unwrap();
    client
        .control(&ControlRequest {
            module: "keys".into(),
            input: "cutoff".into(),
            cell: None,
            note: None,
            action: Action::Move { value: 333.0 },
        })
        .unwrap();

    let keys = client.module("keys").unwrap();
    assert_eq!(keys.name, "keys");
    let fields = serde_json::to_value(&keys.module).unwrap();
    assert_eq!(fields["kind"], "synth");
    assert_eq!(fields["cutoff"], 333.0);

    client
        .add(&AddRequest {
            name: "copy".into(),
            module: keys.module.clone(),
        })
        .unwrap();
    assert_eq!(client.module("copy").unwrap().module, keys.module);

    let clock = serde_json::to_value(client.module("clock").unwrap().module).unwrap();
    assert_eq!(clock["kind"], "clock");
    let refused = client.module("nothing").unwrap_err();
    assert!(refused.to_string().contains("no module"), "{refused}");
}

#[test]
fn samples_are_imported_and_put_on_pads_through_the_api() {
    let running = start();
    let port = running.server.port();
    let client = Client::at(port);
    let drive = running._folder.path().join("drive");
    std::fs::create_dir_all(drive.join("kicks")).unwrap();
    std::fs::write(drive.join("notes.txt"), "not audio").unwrap();
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(drive.join("kicks/808.wav"), spec).unwrap();
    for i in 0..9600 {
        writer.write_sample((i % 200) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut socket = watch(port);
    snapshot(&mut socket);

    let relative = ImportRequest {
        paths: vec!["drive".into()],
    };
    assert!(client.import(&relative).is_err());
    let reply = client
        .import(&ImportRequest {
            paths: vec![drive.display().to_string()],
        })
        .unwrap();
    assert_eq!(reply.samples.len(), 1);
    assert!(reply.skipped.is_empty(), "{:?}", reply.skipped);
    let file = "drive/kicks/808.wav";
    assert_eq!(reply.samples[0].file, file);
    assert_eq!(reply.samples[0].frames, 4800);
    wait_for(&mut socket, |e| {
        matches!(e, Event::Change(Change::SampleAdded(_)))
    });
    assert_eq!(client.samples().unwrap().samples, reply.samples);

    client
        .add(&AddRequest {
            name: "drums".into(),
            module: ModuleEntry::Sampler(SamplerEntry::default()),
        })
        .unwrap();
    client
        .sample(&SampleRequest {
            module: "drums".into(),
            pad: Some(2),
            file: Some(file.into()),
            start: None,
            end: None,
        })
        .unwrap();
    let held = Change::Pad {
        module: "drums".into(),
        pad: 2,
        sample: Some(PadSample {
            file: file.into(),
            start: 0,
            end: None,
        }),
    };
    wait_for(&mut socket, |e| *e == Event::Change(held.clone()));
    client
        .chop(&ChopRequest {
            module: "drums".into(),
            file: file.into(),
            slices: Some(2),
            first: Some(3),
        })
        .unwrap();
    let status = snapshot(&mut watch(port));
    let pads: Vec<&Change> = status
        .state
        .iter()
        .filter(|c| matches!(c, Change::Pad { .. }))
        .collect();
    assert_eq!(pads.len(), 3);
    assert_eq!(*pads[0], held);

    let error = client
        .resample(&ResampleRequest {
            looper: "loops".into(),
            scene: 1,
            track: 1,
            sampler: "drums".into(),
            pad: Some(1),
        })
        .unwrap_err();
    assert!(error.to_string().contains("no looper"), "{error}");
}

#[test]
fn connections_come_as_text_and_in_parts() {
    let running = start();
    let client = Client::at(running.server.port());
    add_sequencer(&client, "seq");
    client
        .use_device(&UseRequest {
            name: "pads".into(),
            device: DeviceEntry::Grid(GridEntry {
                model: "launchpad-x".into(),
                port: None,
            }),
            discard: false,
        })
        .unwrap();
    connect(&client, "clock.clock", "seq.clock");
    connect(&client, "pads.pads:1-4,1-4", "seq.grid");
    let connections = client.status().unwrap().connections;
    let clock = &connections[0];
    assert_eq!(clock.text, "clock.clock -> seq.clock");
    assert_eq!(
        (clock.from.of.as_str(), &clock.from.part),
        (
            "clock",
            &Part::Port {
                port: "clock".into()
            }
        )
    );
    let zone = &connections[1];
    assert_eq!(zone.from.text, "pads.pads:1-4,1-4");
    assert_eq!(
        zone.from.part,
        Part::Pads {
            rows: [1, 4],
            columns: [1, 4]
        }
    );
    assert_eq!(connections[2].to.of, "pads", "the light back");
}

#[test]
fn connecting_again_changes_the_transform() {
    let running = start();
    let port = running.server.port();
    let client = Client::at(port);
    add_gain(&client, "fader");
    client
        .use_device(&UseRequest {
            name: "joy".into(),
            device: DeviceEntry::Gamepad(SystemDevice::default()),
            discard: false,
        })
        .unwrap();
    connect(&client, "joy.left_stick_y", "fader.level");
    let mut socket = watch(port);
    snapshot(&mut socket);
    let made = client
        .connect(&ConnectRequest {
            from: "joy.left_stick_y".into(),
            to: "fader.level".into(),
            map: Some("-1..1:-60..0".into()),
            curve: None,
            lights: true,
        })
        .unwrap();
    assert_eq!(
        texts(&made.connections),
        ["joy.left_stick_y -> fader.level, map -1..1:-60..0"]
    );
    let events = wait_for(&mut socket, |e| {
        matches!(e, Event::Change(Change::Connected { .. }))
    });
    let changes: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            Event::Change(Change::Disconnected { connection }) => {
                Some(format!("- {}", connection.text))
            }
            Event::Change(Change::Connected { connection }) => {
                Some(format!("+ {}", connection.text))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        [
            "- joy.left_stick_y -> fader.level",
            "+ joy.left_stick_y -> fader.level, map -1..1:-60..0"
        ]
    );
    let connections = client.status().unwrap().connections;
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].map.as_deref(), Some("-1..1:-60..0"));
}

#[test]
fn a_module_without_a_clock_is_a_warning() {
    let running = start();
    let client = Client::at(running.server.port());
    add_sequencer(&client, "seq");
    let warned = |client: &Client| {
        client
            .status()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w == "seq has no clock connected, so it does not play")
    };
    assert!(warned(&client));
    connect(&client, "clock.clock", "seq.clock");
    assert!(!warned(&client));
}

#[test]
fn a_metronome_follows_the_clock_connected_to_it_and_sounds_through_a_gain() {
    let running = start();
    let client = Client::at(running.server.port());
    client
        .add(&AddRequest {
            name: "click".into(),
            module: ModuleEntry::Metronome(MetronomeEntry::default()),
        })
        .unwrap();
    add_gain(&client, "volume");
    let warned = |client: &Client| {
        client
            .status()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w == "click has no clock connected, so it does not play")
    };
    assert!(warned(&client));
    connect(&client, "clock.clock", "click.clock");
    assert!(!warned(&client));
    assert_eq!(
        connect(&client, "click.out", "volume.in"),
        ["click.out -> volume.in"]
    );
    connect(&client, "volume.out", "audio-out.1");
    client.control(&press("clock", "play")).unwrap();
    let status = client.status().unwrap();
    assert!(status.modules.contains(&module("click", "metronome")));
}

#[test]
fn boxes_keep_their_places_in_the_project() {
    let running = start();
    let port = running.server.port();
    let client = Client::at(port);
    add_sequencer(&client, "seq");
    let mut socket = watch(port);
    snapshot(&mut socket);
    let place = Place {
        name: "seq".into(),
        x: 340,
        y: -20,
    };
    client.layout(&place).unwrap();
    wait_for(&mut socket, |e| {
        *e == Event::Change(Change::Layout(place.clone()))
    });
    assert!(
        client
            .layout(&Place {
                name: "nothing".into(),
                x: 0,
                y: 0
            })
            .is_err()
    );
    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("song");
    client
        .save(&SaveRequest {
            folder: Some(song.display().to_string()),
        })
        .unwrap();
    let file = std::fs::read_to_string(song.join("trama.yaml")).unwrap();
    assert!(
        file.ends_with("layout:\n  seq:\n  - 340\n  - -20\n"),
        "{file}"
    );
    client.autosave(false).unwrap();
    client
        .layout(&Place {
            name: "clock".into(),
            x: 20,
            y: 20,
        })
        .unwrap();
    assert!(
        client.status().unwrap().project.unsaved,
        "moving a box is a change"
    );
    client
        .load(&LoadRequest {
            folder: song.display().to_string(),
            discard: true,
        })
        .unwrap();
    assert_eq!(client.status().unwrap().layout, [place]);
    client
        .remove(&RemoveRequest {
            name: "seq".into(),
            discard: false,
        })
        .unwrap();
    assert!(client.status().unwrap().layout.is_empty());
}

#[test]
fn every_kind_is_described_with_what_add_takes() {
    let running = start();
    let client = Client::at(running.server.port());
    let kinds = client.kinds().unwrap().kinds;
    assert!(kinds.iter().all(|k| k.kind != "clock"));
    for (index, kind) in kinds.iter().enumerate() {
        let mut module = serde_json::Map::new();
        module.insert("kind".into(), kind.kind.clone().into());
        for setting in &kind.settings {
            module.insert(setting.name.clone(), setting.default.clone());
        }
        let module: ModuleEntry = serde_json::from_value(module.into()).unwrap();
        client
            .add(&AddRequest {
                name: format!("m-{index}"),
                module,
            })
            .unwrap_or_else(|e| panic!("{}: {e}", kind.kind));
    }
}

#[test]
fn folders_are_listed_with_the_projects_among_them() {
    let running = start();
    let client = Client::at(running.server.port());
    let folder = tempfile::tempdir().unwrap();
    for name in ["beats", ".hidden", "Album"] {
        std::fs::create_dir(folder.path().join(name)).unwrap();
    }
    std::fs::write(folder.path().join("a file"), "").unwrap();
    client
        .save(&SaveRequest {
            folder: Some(folder.path().join("song").display().to_string()),
        })
        .unwrap();
    let path = std::fs::canonicalize(folder.path()).unwrap();
    let list = client.folders(Some(&path.display().to_string())).unwrap();
    assert_eq!(list.path, path.display().to_string());
    assert_eq!(
        list.parent.as_deref(),
        path.parent().map(|p| p.display().to_string()).as_deref()
    );
    let found: Vec<(&str, bool)> = list
        .folders
        .iter()
        .map(|f| (f.name.as_str(), f.project))
        .collect();
    assert_eq!(found, [("Album", false), ("beats", false), ("song", true)]);
    assert_eq!(
        client.folders(None).unwrap(),
        list,
        "the folder that holds the open project"
    );
    assert!(client.folders(Some("relative")).is_err());
}

#[test]
fn a_project_is_sketched_without_opening_it() {
    let running = start();
    let client = Client::at(running.server.port());
    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("song");
    add_sequencer(&client, "seq");
    add_gain(&client, "level");
    connect(&client, "clock.clock", "seq.clock");
    connect(&client, "level.out", "audio-out.1");
    connect(&client, "level.out", "audio-out.2");
    client
        .layout(&Place {
            name: "seq".into(),
            x: 40,
            y: 80,
        })
        .unwrap();
    client
        .save(&SaveRequest {
            folder: Some(song.display().to_string()),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    client.unload(&UnloadRequest { discard: false }).unwrap();
    let sketch = client.sketch(&song.display().to_string()).unwrap();
    assert_eq!(
        sketch.path,
        std::fs::canonicalize(&song).unwrap().display().to_string()
    );
    let boxes: Vec<_> = sketch
        .boxes
        .iter()
        .map(|b| (b.name.as_str(), b.kind.as_str(), b.device, b.place))
        .collect();
    assert_eq!(
        boxes,
        [
            ("clock", "clock", false, None),
            ("seq", "step-sequencer", false, Some((40, 80))),
            ("level", "gain", false, None),
            ("audio-out", "audio-output", true, None),
        ]
    );
    assert_eq!(
        sketch.cables,
        [
            ("clock".into(), "seq".into()),
            ("level".into(), "audio-out".into())
        ]
    );
    assert_eq!(
        client.status().unwrap().project.folder,
        None,
        "reading it opened nothing"
    );
    assert!(client.sketch(&folder.path().display().to_string()).is_err());
    assert!(client.sketch("relative").is_err());
}

#[test]
fn projects_opened_and_saved_are_kept_as_recent_for_this_computer() {
    let running = start();
    let client = Client::at(running.server.port());
    assert!(client.recent().unwrap().projects.is_empty());
    let folder = tempfile::tempdir().unwrap();
    let place = |name: &str| folder.path().join(name).display().to_string();
    for name in ["night", "day"] {
        client
            .save(&SaveRequest {
                folder: Some(place(name)),
            })
            .unwrap_or_else(|e| panic!("{e}"));
    }
    client
        .load(&LoadRequest {
            folder: place("night"),
            discard: false,
        })
        .unwrap();
    let open = |name: &str| {
        std::fs::canonicalize(folder.path().join(name))
            .unwrap()
            .display()
            .to_string()
    };
    assert_eq!(
        client.recent().unwrap().projects,
        [open("night"), open("day")],
        "newest first, once each"
    );
    let kept = Settings::load(&running.data.settings()).unwrap();
    assert_eq!(kept.recent, [open("night"), open("day")]);
    assert_eq!(kept.block_size, 256, "the rest of the settings stay");

    std::fs::remove_file(folder.path().join("day").join("trama.yaml")).unwrap();
    assert_eq!(
        client.recent().unwrap().projects,
        [open("night")],
        "a folder that no longer holds a project is left out"
    );
}

#[test]
fn takes_are_listed_by_recorder_newest_first() {
    let running = start();
    let client = Client::at(running.server.port());
    assert!(client.takes().unwrap().takes.is_empty());
    let recordings = running.data.scratch_project().join("recordings");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    for (recorder, time, frames) in [
        ("room", "2026-12-06-21-30-05", 96_000),
        ("room", "2026-12-06-21-34-10", 24_000),
        ("room", "2026-12-06-21-34-10-2", 48_000),
        ("desk", "2026-12-06-20-00-00", 12_000),
    ] {
        let take = recordings.join(recorder).join(time);
        std::fs::create_dir_all(&take).unwrap();
        let mut file =
            hound::WavWriter::create(take.join(format!("{recorder}.wav")), spec).unwrap();
        for _ in 0..frames * 2 {
            file.write_sample(0.0_f32).unwrap();
        }
        file.finalize().unwrap();
    }
    std::fs::create_dir_all(recordings.join("room").join("2026-12-06-22-00-00")).unwrap();

    let takes = client.takes().unwrap().takes;
    let listed: Vec<(&str, &str, &str, f64, u16)> = takes
        .iter()
        .map(|t| {
            (
                t.folder.as_str(),
                t.recorder.as_str(),
                t.time.as_str(),
                t.seconds,
                t.channels,
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (
                "desk/2026-12-06-20-00-00",
                "desk",
                "2026-12-06-20-00-00",
                0.25,
                2
            ),
            (
                "room/2026-12-06-21-34-10-2",
                "room",
                "2026-12-06-21-34-10-2",
                1.0,
                2
            ),
            (
                "room/2026-12-06-21-34-10",
                "room",
                "2026-12-06-21-34-10",
                0.5,
                2
            ),
            (
                "room/2026-12-06-21-30-05",
                "room",
                "2026-12-06-21-30-05",
                2.0,
                2
            ),
        ],
        "a folder without its file is left out"
    );
}

#[test]
fn a_learn_whose_client_goes_stops_waiting() {
    let running = start();
    let port = running.server.port();
    let body = r#"{"to": "clock.play"}"#;
    let first = raw_post(port, LEARN_PATH, body);
    std::thread::sleep(Duration::from_millis(200));
    drop(first);
    std::thread::sleep(Duration::from_millis(500));
    let mut second = raw_post(port, LEARN_PATH, body);
    second
        .set_read_timeout(Some(Duration::from_millis(1500)))
        .unwrap();
    let mut answer = [0; 512];
    let read = second.read(&mut answer);
    assert!(
        matches!(&read, Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
        "the second learn waits for a control instead of being refused: {:?}",
        read.map(|n| String::from_utf8_lossy(&answer[..n]).into_owned())
    );
}

#[test]
fn a_pad_taken_out_of_its_zone_keeps_the_zone_s_light() {
    let running = start();
    let client = Client::at(running.server.port());
    add_sequencer(&client, "seq");
    client
        .use_device(&UseRequest {
            name: "pads".into(),
            device: DeviceEntry::Grid(GridEntry {
                model: "launchpad-x".into(),
                port: None,
            }),
            discard: false,
        })
        .unwrap();
    assert_eq!(
        connect(&client, "pads.pads:1-4,1-4", "seq.grid"),
        [
            "pads.pads:1-4,1-4 -> seq.grid",
            "seq.grid -> pads.pads:1-4,1-4"
        ]
    );
    assert_eq!(
        connect(&client, "pads.pad:1,1", "seq.clear"),
        ["pads.pad:1,1 -> seq.clear"],
        "one more connection, without the light"
    );
    assert_eq!(client.status().unwrap().connections.len(), 3);
}
