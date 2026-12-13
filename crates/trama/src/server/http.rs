// SPDX-License-Identifier: GPL-3.0-or-later

//! The API over HTTP and a WebSocket (axum, on a tokio runtime of one
//! thread). Handlers hold no state of their own: each request becomes a
//! message for the project, and each WebSocket client gets the project's
//! changes through a queue of its own. Presets are files of the user's,
//! which the handlers read and write themselves, off the project's
//! thread, as they do the settings of this computer.
//!
//! It listens on 127.0.0.1 and ::1 only. Any page open in a browser on the
//! same computer can send requests to localhost, so a request whose `Host`
//! is not this server, or whose `Origin` is another site, is refused.
//!
//! The settings file is changed one request at a time: a new block size,
//! and each project opened or saved, which it keeps among the recent ones.
//!
//! It also serves the web page, embedded in the program: `/`, the files it
//! is made of, and the design system under `/design`. Their headers keep
//! the pages from loading anything from elsewhere and other sites from
//! framing them.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Json, Path, RawQuery, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use crossbeam_channel::Sender;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;

use serde::Serialize;

use super::project::{Refusal, Reply, ToProject};
use super::{StartError, log, page, recordings};
use crate::api::{
    self, ADD_PATH, AUTOSAVE_PATH, CHANGES_PATH, CHANNEL_PATH, CHOP_PATH, CONNECT_PATH,
    CONNECTIONS_PATH, CONTROL_PATH, DEVICES_PATH, DISCONNECT_PATH, ErrorReply, IMPORT_PATH,
    LEARN_PATH, LOAD_PATH, PORTS_PATH, PRESETS_PATH, PROBE_PATH, PresetInfo, PresetList,
    PresetReply, REMOVE_PATH, REPLACE_PATH, RESAMPLE_PATH, SAMPLE_PATH, SAMPLES_PATH, SAVE_PATH,
    SAVE_PRESET_PATH, SETTINGS_PATH, STATUS_PATH, UNLOAD_PATH, USE_PATH, USE_PRESET_PATH,
};
use crate::api::{CONFIGURE_PATH, RENAME_PATH};
use crate::api::{
    FOLDERS_PATH, KINDS_PATH, LAYOUT_PATH, MODULES_PATH, ModuleReply, RECENT_PATH, RecentList,
    SKETCH_PATH, TAKES_PATH,
};
use crate::presets::{Preset, Presets};
use crate::settings::Settings;

/// The changes a WebSocket client may have waiting before it is let go.
const WATCHER_QUEUE: usize = 4096;

/// How long connections get to close once the server stops.
const CLOSING_TIME: Duration = Duration::from_secs(1);

/// Listens on localhost at `port`, or any free port for 0. Returns the
/// listeners and the port they share.
pub(super) fn bind(port: u16) -> Result<(Vec<TcpListener>, u16), StartError> {
    let failed = |error| StartError::Io {
        doing: "listening on localhost",
        error,
    };
    // A free port on 127.0.0.1 may be taken on ::1; then another is tried.
    let mut attempts = if port == 0 { 8 } else { 1 };
    loop {
        attempts -= 1;
        let ipv4 = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(ipv4) => ipv4,
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                return Err(StartError::PortTaken(port));
            }
            Err(error) => return Err(failed(error)),
        };
        let bound = ipv4.local_addr().map_err(failed)?.port();
        let mut listeners = vec![ipv4];
        // Browsers may try ::1 first for localhost. A system without IPv6
        // cannot listen there, and is reached on 127.0.0.1 alone.
        match TcpListener::bind((Ipv6Addr::LOCALHOST, bound)) {
            Ok(ipv6) => listeners.push(ipv6),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                if attempts == 0 {
                    return Err(StartError::PortTaken(bound));
                }
                continue;
            }
            Err(_) => {}
        }
        for listener in &listeners {
            listener.set_nonblocking(true).map_err(failed)?;
        }
        return Ok((listeners, bound));
    }
}

/// Serves the API on its own thread until `stopping` turns true.
pub(super) fn start(
    listeners: Vec<TcpListener>,
    port: u16,
    to_project: Sender<ToProject>,
    presets: Presets,
    settings: PathBuf,
    stopping: watch::Receiver<bool>,
) -> io::Result<JoinHandle<()>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    thread::Builder::new().name("api".into()).spawn(move || {
        let api = Api {
            to_project,
            port,
            presets,
            settings,
            settings_file: Arc::default(),
        };
        if let Err(error) = runtime.block_on(serve(listeners, api, stopping)) {
            log("api", error);
        }
    })
}

async fn serve(
    listeners: Vec<TcpListener>,
    api: Api,
    stopping: watch::Receiver<bool>,
) -> io::Result<()> {
    let app = Router::new()
        .route("/", get(home))
        .route("/design", get(design_page))
        .route("/{*file}", get(page_file))
        .route(KINDS_PATH, get(kinds))
        .route(LAYOUT_PATH, post(layout))
        .route(FOLDERS_PATH, get(folders))
        .route(SKETCH_PATH, get(sketch))
        .route(RECENT_PATH, get(recent))
        .route(TAKES_PATH, get(takes))
        .route(STATUS_PATH, get(status))
        .route(CONTROL_PATH, post(control))
        .route(LOAD_PATH, post(load))
        .route(UNLOAD_PATH, post(unload))
        .route(SAVE_PATH, post(save))
        .route(AUTOSAVE_PATH, post(autosave))
        .route(ADD_PATH, post(add))
        .route(REMOVE_PATH, post(remove))
        .route(CONNECT_PATH, post(connect))
        .route(DISCONNECT_PATH, post(disconnect))
        .route(CONNECTIONS_PATH, get(connections))
        .route(LEARN_PATH, post(learn))
        .route(DEVICES_PATH, get(devices))
        .route(USE_PATH, post(use_device))
        .route(REPLACE_PATH, post(replace))
        .route(CHANNEL_PATH, post(channel))
        .route(PROBE_PATH, post(probe))
        .route(RENAME_PATH, post(rename))
        .route(CONFIGURE_PATH, post(configure))
        .route(&format!("{PORTS_PATH}/{{module}}"), get(ports))
        .route(&format!("{MODULES_PATH}/{{module}}"), get(module))
        .route(PRESETS_PATH, get(presets))
        .route(&format!("{PRESETS_PATH}/{{name}}"), get(preset))
        .route(SAVE_PRESET_PATH, post(save_preset))
        .route(USE_PRESET_PATH, post(use_preset))
        .route(IMPORT_PATH, post(import))
        .route(SAMPLES_PATH, get(samples))
        .route(SAMPLE_PATH, post(sample))
        .route(CHOP_PATH, post(chop))
        .route(RESAMPLE_PATH, post(resample))
        .route(SETTINGS_PATH, get(get_settings).post(change_settings))
        .route(CHANGES_PATH, get(changes))
        .layer(middleware::from_fn_with_state(
            api.clone(),
            only_this_server,
        ))
        .with_state(api);
    let mut servers = JoinSet::new();
    for listener in listeners {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let (app, stopped) = (app.clone(), stopped(stopping.clone()));
        servers.spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(stopped)
                .await
        });
    }
    tokio::select! {
        _ = async { while servers.join_next().await.is_some() {} } => {}
        _ = async {
            stopped(stopping).await;
            tokio::time::sleep(CLOSING_TIME).await;
        } => {}
    }
    Ok(())
}

async fn stopped(mut stopping: watch::Receiver<bool>) {
    let _ = stopping.wait_for(|stopping| *stopping).await;
}

#[derive(Clone)]
struct Api {
    to_project: Sender<ToProject>,
    port: u16,
    presets: Presets,
    /// The file of this computer's settings.
    settings: PathBuf,
    /// Held while the settings file is read and written again.
    settings_file: Arc<Mutex<()>>,
}

impl Api {
    /// The project's answer, or `None` once it has stopped.
    async fn ask<T>(&self, message: impl FnOnce(oneshot::Sender<T>) -> ToProject) -> Option<T> {
        let (reply, answer) = oneshot::channel();
        self.to_project.send(message(reply)).ok()?;
        answer.await.ok()
    }

    /// Reads the settings file, changes it with `change` and writes it
    /// again, one change at a time.
    async fn keep_settings(
        &self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
    ) -> Result<(), String> {
        let path = self.settings.clone();
        let file = Arc::clone(&self.settings_file);
        tokio::task::spawn_blocking(move || {
            let _held = file.lock().unwrap_or_else(PoisonError::into_inner);
            let mut settings = Settings::load(&path)?;
            change(&mut settings);
            settings.save(&path)
        })
        .await
        .unwrap_or_else(|_| Err("the settings could not be kept".into()))
    }

    /// Keeps the open project, if it has a folder, first among the recent
    /// ones. A file that cannot be kept is reported, and the request that
    /// opened or saved the project has worked all the same.
    async fn remember_open_project(&self) {
        let Some(status) = self.ask(ToProject::Status).await else {
            return;
        };
        let Some(folder) = status.project.folder else {
            return;
        };
        if let Err(reason) = self
            .keep_settings(move |settings| settings.remember(&folder))
            .await
        {
            log(
                "settings",
                format!("the recent projects were not kept: {reason}"),
            );
        }
    }

    /// Whether a request was sent to this server, and not by a page of
    /// another site.
    fn sent_here(&self, headers: &HeaderMap) -> bool {
        let header = |name| headers.get(name).map(|value| value.to_str());
        let host = matches!(header(header::HOST), Some(Ok(host)) if self.is_this_server(host));
        let origin = match header(header::ORIGIN) {
            // Only browsers send an origin; other clients are programs on
            // this computer.
            None => true,
            Some(Ok(origin)) => origin
                .strip_prefix("http://")
                .is_some_and(|host| self.is_this_server(host)),
            Some(Err(_)) => false,
        };
        host && origin
    }

    /// Whether `host`, as a `Host` header or an origin without its scheme,
    /// names this server.
    fn is_this_server(&self, host: &str) -> bool {
        let Some((name, port)) = host.rsplit_once(':') else {
            return false;
        };
        port.parse() == Ok(self.port) && matches!(name, "localhost" | "127.0.0.1" | "[::1]")
    }
}

fn error(status: StatusCode, error: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorReply {
            error: error.into(),
            unsaved: false,
        }),
    )
        .into_response()
}

fn refused(refusal: Refusal) -> Response {
    match refusal {
        Refusal::Bad(reason) => error(StatusCode::BAD_REQUEST, reason),
        Refusal::Unsaved(reason) => (
            StatusCode::CONFLICT,
            Json(ErrorReply {
                error: reason,
                unsaved: true,
            }),
        )
            .into_response(),
    }
}

/// Hands the project a request whose answer has nothing to say: 204.
async fn done<R>(
    api: &Api,
    body: Result<Json<R>, JsonRejection>,
    message: fn(R, Reply<()>) -> ToProject,
) -> Response {
    let Json(body) = match body {
        Ok(body) => body,
        Err(rejection) => return error(rejection.status(), rejection.body_text()),
    };
    match api.ask(|reply| message(body, reply)).await {
        Some(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Some(Err(refusal)) => refused(refusal),
        None => stopping(),
    }
}

/// Hands the project a request whose answer is JSON.
async fn answered<R, T: Serialize>(
    api: &Api,
    body: Result<Json<R>, JsonRejection>,
    message: fn(R, Reply<T>) -> ToProject,
) -> Response {
    let Json(body) = match body {
        Ok(body) => body,
        Err(rejection) => return error(rejection.status(), rejection.body_text()),
    };
    match api.ask(|reply| message(body, reply)).await {
        Some(Ok(answer)) => Json(answer).into_response(),
        Some(Err(refusal)) => refused(refusal),
        None => stopping(),
    }
}

fn stopping() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "Trama is stopping")
}

async fn only_this_server(State(api): State<Api>, request: Request, next: Next) -> Response {
    if api.sent_here(request.headers()) {
        next.run(request).await
    } else {
        error(
            StatusCode::FORBIDDEN,
            "Trama answers on localhost only, and only to its own pages",
        )
    }
}

/// A file of the web page, with headers that let it load only from this
/// server, talk only to it, and keep other sites from framing it.
fn asset(port: u16, content_type: &str, body: &'static [u8]) -> Response {
    // Browsers take no IPv6 address here; 'self' covers a page opened on
    // one.
    let sockets: Vec<String> = ["localhost", "127.0.0.1"]
        .iter()
        .map(|host| format!("ws://{host}:{port}"))
        .collect();
    let policy = format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data:; connect-src 'self' {}; frame-ancestors 'none'; \
         base-uri 'none'; form-action 'none'",
        sockets.join(" ")
    );
    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CONTENT_SECURITY_POLICY, policy),
            (header::X_FRAME_OPTIONS, "DENY".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::REFERRER_POLICY, "no-referrer".into()),
            (header::CACHE_CONTROL, "no-cache".into()),
        ],
        body,
    )
        .into_response()
}

async fn home(State(api): State<Api>) -> Response {
    page_file(State(api), Path("index.html".into())).await
}

async fn design_page(State(api): State<Api>) -> Response {
    page_file(State(api), Path("design/index.html".into())).await
}

async fn page_file(State(api): State<Api>, Path(file): Path<String>) -> Response {
    match page::file(&file) {
        Some((kind, body)) => asset(api.port, kind, body),
        None => error(StatusCode::NOT_FOUND, format!("the page has no /{file}")),
    }
}

async fn kinds() -> Response {
    Json(crate::kinds::list()).into_response()
}

async fn layout(State(api): State<Api>, body: Result<Json<api::Place>, JsonRejection>) -> Response {
    done(&api, body, ToProject::Layout).await
}

/// The `?path=` of a request.
fn asked_path(query: Option<String>) -> Option<PathBuf> {
    query.and_then(|query| {
        form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "path")
            .map(|(_, value)| PathBuf::from(value.into_owned()))
    })
}

/// The folders in `?path=`, or in the folder that holds the open project,
/// or in the home folder.
async fn folders(State(api): State<Api>, RawQuery(query): RawQuery) -> Response {
    let asked = asked_path(query);
    let folder = match asked {
        Some(folder) => folder,
        None => {
            let Some(status) = api.ask(ToProject::Status).await else {
                return stopping();
            };
            status
                .project
                .folder
                .and_then(|open| std::path::Path::new(&open).parent().map(PathBuf::from))
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/"))
        }
    };
    match tokio::task::spawn_blocking(move || crate::project::folders(&folder)).await {
        Ok(Ok(list)) => Json(list).into_response(),
        Ok(Err(reason)) => error(StatusCode::BAD_REQUEST, reason),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the folders could not be read",
        ),
    }
}

/// The project in `?path=`, read without opening it.
async fn sketch(RawQuery(query): RawQuery) -> Response {
    let Some(folder) = asked_path(query) else {
        return error(
            StatusCode::BAD_REQUEST,
            "say the project's folder as ?path=",
        );
    };
    match tokio::task::spawn_blocking(move || crate::project::sketch(&folder)).await {
        Ok(Ok(sketch)) => Json(sketch).into_response(),
        Ok(Err(reason)) => error(StatusCode::BAD_REQUEST, reason),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the project could not be read",
        ),
    }
}

/// The projects opened or saved lately on this computer, those whose
/// folder no longer holds one left out. The open project comes first even
/// before the settings file keeps it, as clients ask as soon as it opens.
async fn recent(State(api): State<Api>) -> Response {
    let Some(status) = api.ask(ToProject::Status).await else {
        return stopping();
    };
    let path = api.settings.clone();
    let read = tokio::task::spawn_blocking(move || {
        Settings::load(&path).map(|mut settings| {
            if let Some(open) = status.project.folder {
                settings.remember(&open);
            }
            RecentList {
                projects: settings
                    .recent
                    .into_iter()
                    .filter(|folder| crate::project::is_project(std::path::Path::new(folder)))
                    .collect(),
            }
        })
    })
    .await;
    match read {
        Ok(Ok(list)) => Json(list).into_response(),
        Ok(Err(reason)) => error(StatusCode::INTERNAL_SERVER_ERROR, reason),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the settings could not be read",
        ),
    }
}

/// The takes the recorders of what is open have written.
async fn takes(State(api): State<Api>) -> Response {
    let Some(folder) = api.ask(ToProject::Place).await else {
        return stopping();
    };
    match tokio::task::spawn_blocking(move || recordings::takes(&folder)).await {
        Ok(list) => Json(list).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the takes could not be read",
        ),
    }
}

async fn status(State(api): State<Api>) -> Response {
    match api.ask(ToProject::Status).await {
        Some(status) => Json(status).into_response(),
        None => stopping(),
    }
}

async fn control(
    State(api): State<Api>,
    body: Result<Json<api::ControlRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Control).await
}

async fn load(
    State(api): State<Api>,
    body: Result<Json<api::LoadRequest>, JsonRejection>,
) -> Response {
    let response = done(&api, body, ToProject::Load).await;
    if response.status().is_success() {
        api.remember_open_project().await;
    }
    response
}

async fn unload(
    State(api): State<Api>,
    body: Result<Json<api::UnloadRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Unload).await
}

async fn save(
    State(api): State<Api>,
    body: Result<Json<api::SaveRequest>, JsonRejection>,
) -> Response {
    let response = done(&api, body, ToProject::Save).await;
    if response.status().is_success() {
        api.remember_open_project().await;
    }
    response
}

async fn autosave(
    State(api): State<Api>,
    body: Result<Json<api::AutosaveRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Autosave).await
}

async fn add(
    State(api): State<Api>,
    body: Result<Json<api::AddRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Add).await
}

async fn rename(
    State(api): State<Api>,
    body: Result<Json<api::RenameRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Rename).await
}

async fn configure(
    State(api): State<Api>,
    body: Result<Json<api::ConfigureRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Configure).await
}

async fn remove(
    State(api): State<Api>,
    body: Result<Json<api::RemoveRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Remove).await
}

async fn connect(
    State(api): State<Api>,
    body: Result<Json<api::ConnectRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Connect).await
}

async fn disconnect(
    State(api): State<Api>,
    body: Result<Json<api::DisconnectRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Disconnect).await
}

async fn learn(
    State(api): State<Api>,
    body: Result<Json<api::LearnRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Learn).await
}

async fn devices(State(api): State<Api>) -> Response {
    match api.ask(ToProject::Devices).await {
        Some(devices) => Json(devices).into_response(),
        None => stopping(),
    }
}

async fn use_device(
    State(api): State<Api>,
    body: Result<Json<api::UseRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Use).await
}

async fn replace(
    State(api): State<Api>,
    body: Result<Json<api::ReplaceRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Replace).await
}

async fn channel(
    State(api): State<Api>,
    body: Result<Json<api::ChannelRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Channel).await
}

async fn probe(
    State(api): State<Api>,
    body: Result<Json<api::ProbeRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Probe).await
}

async fn connections(State(api): State<Api>) -> Response {
    match api.ask(ToProject::Connections).await {
        Some(connections) => Json(connections).into_response(),
        None => stopping(),
    }
}

async fn module(State(api): State<Api>, Path(name): Path<String>) -> Response {
    match api
        .ask(|reply| ToProject::Module(name.clone(), reply))
        .await
    {
        Some(Ok(module)) => Json(ModuleReply { name, module }).into_response(),
        Some(Err(refusal)) => refused(refusal),
        None => stopping(),
    }
}

async fn ports(State(api): State<Api>, Path(module): Path<String>) -> Response {
    match api.ask(|reply| ToProject::Ports(module, reply)).await {
        Some(Ok(ports)) => Json(ports).into_response(),
        Some(Err(refusal)) => refused(refusal),
        None => stopping(),
    }
}

/// Runs `work` on the presets off this thread, which serves every other
/// request meanwhile.
async fn with_presets<T: Send + 'static>(
    api: &Api,
    work: impl FnOnce(&Presets) -> T + Send + 'static,
) -> Option<T> {
    let presets = api.presets.clone();
    tokio::task::spawn_blocking(move || work(&presets))
        .await
        .ok()
}

fn unread() -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "the presets could not be read",
    )
}

async fn presets(State(api): State<Api>) -> Response {
    match with_presets(&api, Presets::list).await {
        Some(list) => Json(PresetList {
            presets: list
                .into_iter()
                .map(|preset| PresetInfo {
                    kind: preset.module.kind().into(),
                    name: preset.name,
                    factory: preset.factory,
                })
                .collect(),
        })
        .into_response(),
        None => unread(),
    }
}

async fn preset(State(api): State<Api>, Path(name): Path<String>) -> Response {
    match with_presets(&api, move |presets| presets.get(&name)).await {
        Some(Ok(Preset {
            name,
            factory,
            module,
        })) => Json(PresetReply {
            name,
            factory,
            module,
        })
        .into_response(),
        Some(Err(reason)) => error(StatusCode::BAD_REQUEST, reason),
        None => unread(),
    }
}

async fn save_preset(
    State(api): State<Api>,
    body: Result<Json<api::SavePresetRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match body {
        Ok(body) => body,
        Err(rejection) => return error(rejection.status(), rejection.body_text()),
    };
    let module = match api
        .ask(|reply| ToProject::Preset(request.module.clone(), reply))
        .await
    {
        Some(Ok(module)) => module,
        Some(Err(refusal)) => return refused(refusal),
        None => return stopping(),
    };
    let name = request.preset.clone();
    match with_presets(&api, move |presets| presets.save(&name, &module)).await {
        Some(Ok(())) => {
            log(
                "preset",
                format!("{} saved from {}", request.preset, request.module),
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Some(Err(reason)) => error(StatusCode::BAD_REQUEST, reason),
        None => unread(),
    }
}

async fn use_preset(
    State(api): State<Api>,
    body: Result<Json<api::UsePresetRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match body {
        Ok(body) => body,
        Err(rejection) => return error(rejection.status(), rejection.body_text()),
    };
    let name = request.preset.clone();
    let module = match with_presets(&api, move |presets| presets.get(&name)).await {
        Some(Ok(preset)) => preset.module,
        Some(Err(reason)) => return error(StatusCode::BAD_REQUEST, reason),
        None => return unread(),
    };
    match api
        .ask(|reply| ToProject::UsePreset(request, module, reply))
        .await
    {
        Some(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Some(Err(refusal)) => refused(refusal),
        None => stopping(),
    }
}

async fn import(
    State(api): State<Api>,
    body: Result<Json<api::ImportRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Import).await
}

async fn samples(State(api): State<Api>) -> Response {
    match api.ask(ToProject::Samples).await {
        Some(list) => Json(list).into_response(),
        None => stopping(),
    }
}

async fn sample(
    State(api): State<Api>,
    body: Result<Json<api::SampleRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Sample).await
}

async fn chop(
    State(api): State<Api>,
    body: Result<Json<api::ChopRequest>, JsonRejection>,
) -> Response {
    done(&api, body, ToProject::Chop).await
}

async fn resample(
    State(api): State<Api>,
    body: Result<Json<api::ResampleRequest>, JsonRejection>,
) -> Response {
    answered(&api, body, ToProject::Resample).await
}

async fn get_settings(State(api): State<Api>) -> Response {
    match api.ask(ToProject::Settings).await {
        Some(settings) => Json(settings).into_response(),
        None => stopping(),
    }
}

/// The project makes the change, and then the settings file keeps it.
async fn change_settings(
    State(api): State<Api>,
    body: Result<Json<api::SettingsRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match body {
        Ok(body) => body,
        Err(rejection) => return error(rejection.status(), rejection.body_text()),
    };
    let block_size = request.block_size;
    match api
        .ask(|reply| ToProject::ChangeSettings(request, reply))
        .await
    {
        Some(Ok(())) => {}
        Some(Err(refusal)) => return refused(refusal),
        None => return stopping(),
    }
    match api
        .keep_settings(move |settings| settings.block_size = block_size)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(reason) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the settings were not kept ({reason}), so they hold until the server stops"),
        ),
    }
}

async fn changes(State(api): State<Api>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| watch_changes(api, socket))
}

async fn watch_changes(api: Api, mut socket: WebSocket) {
    let (watcher, mut events) = mpsc::channel(WATCHER_QUEUE);
    if api.to_project.send(ToProject::Watch(watcher)).is_err() {
        return;
    }
    log("client", "watching");
    loop {
        tokio::select! {
            event = events.recv() => {
                // The project lets a client go when it falls behind, and
                // every client when Trama stops.
                let Some(event) = event else {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                };
                let Ok(text) = serde_json::to_string(&event) else {
                    break;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                // Clients have nothing to say here; requests go over HTTP.
                Some(Ok(_)) => {}
            },
        }
    }
    log("client", "gone");
}
