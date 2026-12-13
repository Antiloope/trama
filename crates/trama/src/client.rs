// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line as a client of the running server: it finds the
//! server through the user data folder and talks to its API.

use std::fmt;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;

use crate::api::{
    ADD_PATH, AUTOSAVE_PATH, AddRequest, AutosaveRequest, CHOP_PATH, CONNECT_PATH,
    CONNECTIONS_PATH, CONTROL_PATH, ChopRequest, ConnectRequest, Connections, ControlRequest,
    DEVICES_PATH, DISCONNECT_PATH, Devices, DisconnectRequest, ErrorReply, IMPORT_PATH,
    ImportReply, ImportRequest, LEARN_PATH, LOAD_PATH, LearnRequest, LoadRequest, PORTS_PATH,
    PRESETS_PATH, Ports, PresetList, PresetReply, REMOVE_PATH, REPLACE_PATH, RESAMPLE_PATH,
    RemoveRequest, ReplaceRequest, ResampleReply, ResampleRequest, SAMPLE_PATH, SAMPLES_PATH,
    SAVE_PATH, SAVE_PRESET_PATH, SETTINGS_PATH, STATUS_PATH, SampleList, SampleRequest,
    SavePresetRequest, SaveRequest, SettingsReply, SettingsRequest, Status, UNLOAD_PATH, USE_PATH,
    USE_PRESET_PATH, UnloadRequest, UsePresetRequest, UseRequest,
};
use crate::api::{
    CHANNEL_PATH, CONFIGURE_PATH, ChannelRequest, ConfigureRequest, PROBE_PATH, ProbeRequest,
    RENAME_PATH, RenameRequest,
};
use crate::api::{
    FOLDERS_PATH, FolderList, KINDS_PATH, KindList, LAYOUT_PATH, MODULES_PATH, ModuleReply, Place,
    RECENT_PATH, RecentList, SKETCH_PATH, Sketch, TAKES_PATH, TakeList,
};
use crate::user_data::{Running, UserData};

/// How long a client waits for the server to answer. Saving waits for
/// every loop to be copied out of the engine and written, and learning a
/// connection for a control to move.
const TIMEOUT: Duration = Duration::from_secs(45);

/// How long a client waits for an import, which copies whole folders, a
/// drive's included.
const IMPORT_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The running server, as a client sees it.
pub struct Client {
    port: u16,
    agent: Agent,
}

/// The server refused because what is open has unsaved changes.
#[derive(Debug)]
pub struct Unsaved(pub String);

impl fmt::Display for Unsaved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsaved {}

impl Client {
    /// The server running on `user_data`, or an error that says how to
    /// start one.
    pub fn find(user_data: &UserData) -> anyhow::Result<Client> {
        let running = user_data
            .running_server()
            .context("reading the user data folder")?;
        match running {
            Some(Running::At { port }) => Ok(Client::at(port)),
            Some(Running::Starting) => bail!("Trama is starting; try again in a moment"),
            None => bail!("no Trama server is running; start one with `trama` in another terminal"),
        }
    }

    /// The server listening on `port` of localhost.
    pub fn at(port: u16) -> Client {
        let agent = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            // Refusals carry a reason, which the client reads.
            .http_status_as_error(false)
            .build()
            .into();
        Client { port, agent }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn status(&self) -> anyhow::Result<Status> {
        self.get(STATUS_PATH)
    }

    /// Sends a press, release or value to a control input of a module.
    pub fn control(&self, request: &ControlRequest) -> anyhow::Result<()> {
        self.post(CONTROL_PATH, request)
    }

    /// Opens the project in `folder`, an absolute path. Fails with
    /// [`Unsaved`] if what is open has unsaved changes and `discard` is
    /// false.
    pub fn load(&self, request: &LoadRequest) -> anyhow::Result<()> {
        self.post(LOAD_PATH, request)
    }

    pub fn unload(&self, request: &UnloadRequest) -> anyhow::Result<()> {
        self.post(UNLOAD_PATH, request)
    }

    pub fn save(&self, request: &SaveRequest) -> anyhow::Result<()> {
        self.post(SAVE_PATH, request)
    }

    pub fn autosave(&self, on: bool) -> anyhow::Result<()> {
        self.post(AUTOSAVE_PATH, &AutosaveRequest { on })
    }

    pub fn add(&self, request: &AddRequest) -> anyhow::Result<()> {
        self.post(ADD_PATH, request)
    }

    pub fn rename(&self, request: &RenameRequest) -> anyhow::Result<()> {
        self.post(RENAME_PATH, request)
    }

    pub fn configure(&self, request: &ConfigureRequest) -> anyhow::Result<()> {
        self.post(CONFIGURE_PATH, request)
    }

    /// Removes a module or a device, and answers the connections that went
    /// with it.
    pub fn remove(&self, request: &RemoveRequest) -> anyhow::Result<Connections> {
        self.ask(REMOVE_PATH, request)
    }

    /// Connects, and answers the connections made.
    pub fn connect(&self, request: &ConnectRequest) -> anyhow::Result<Connections> {
        self.ask(CONNECT_PATH, request)
    }

    /// Disconnects, and answers the connections removed.
    pub fn disconnect(&self, request: &DisconnectRequest) -> anyhow::Result<Connections> {
        self.ask(DISCONNECT_PATH, request)
    }

    /// Waits for a control to move and connects it, and answers the
    /// connections made.
    pub fn learn(&self, request: &LearnRequest) -> anyhow::Result<Connections> {
        self.ask(LEARN_PATH, request)
    }

    pub fn devices(&self) -> anyhow::Result<Devices> {
        self.get(DEVICES_PATH)
    }

    /// Adds a device to the project. Fails with [`Unsaved`] when it is the
    /// sound card, which opens the project again, the project has unsaved
    /// changes and `discard` is false.
    pub fn use_device(&self, request: &UseRequest) -> anyhow::Result<()> {
        self.post(USE_PATH, request)
    }

    pub fn replace(&self, request: &ReplaceRequest) -> anyhow::Result<()> {
        self.post(REPLACE_PATH, request)
    }

    pub fn channel(&self, request: &ChannelRequest) -> anyhow::Result<()> {
        self.post(CHANNEL_PATH, request)
    }

    pub fn probe(&self, request: &ProbeRequest) -> anyhow::Result<()> {
        self.post(PROBE_PATH, request)
    }

    pub fn settings(&self) -> anyhow::Result<SettingsReply> {
        self.get(SETTINGS_PATH)
    }

    /// Changes the settings of this computer. Fails with [`Unsaved`] when
    /// that opens the project again, the project has unsaved changes and
    /// `discard` is false.
    pub fn change_settings(&self, request: &SettingsRequest) -> anyhow::Result<()> {
        self.post(SETTINGS_PATH, request)
    }

    pub fn connections(&self) -> anyhow::Result<Connections> {
        self.get(CONNECTIONS_PATH)
    }

    pub fn ports(&self, module: &str) -> anyhow::Result<Ports> {
        self.get(&format!("{PORTS_PATH}/{module}"))
    }

    /// Module `module`'s settings, as `POST /api/add` takes them.
    pub fn module(&self, module: &str) -> anyhow::Result<ModuleReply> {
        self.get(&format!("{MODULES_PATH}/{module}"))
    }

    pub fn kinds(&self) -> anyhow::Result<KindList> {
        self.get(KINDS_PATH)
    }

    /// Says where a box sits on the web page's canvas.
    pub fn layout(&self, place: &Place) -> anyhow::Result<()> {
        self.post(LAYOUT_PATH, place)
    }

    /// The project in `folder`, an absolute path, read without opening it.
    pub fn sketch(&self, folder: &str) -> anyhow::Result<Sketch> {
        let query: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("path", folder)
            .finish();
        self.get(&format!("{SKETCH_PATH}?{query}"))
    }

    /// The folders in `folder`, an absolute path; without one, in the
    /// folder that holds the open project.
    pub fn folders(&self, folder: Option<&str>) -> anyhow::Result<FolderList> {
        let path = match folder {
            Some(folder) => {
                let query: String = form_urlencoded::Serializer::new(String::new())
                    .append_pair("path", folder)
                    .finish();
                format!("{FOLDERS_PATH}?{query}")
            }
            None => FOLDERS_PATH.into(),
        };
        self.get(&path)
    }

    /// The projects opened or saved lately on this computer, newest first.
    pub fn recent(&self) -> anyhow::Result<RecentList> {
        self.get(RECENT_PATH)
    }

    pub fn presets(&self) -> anyhow::Result<PresetList> {
        self.get(PRESETS_PATH)
    }

    /// The preset called `name`, with the module it describes.
    pub fn preset(&self, name: &str) -> anyhow::Result<PresetReply> {
        self.get(&format!("{PRESETS_PATH}/{name}"))
    }

    pub fn save_preset(&self, request: &SavePresetRequest) -> anyhow::Result<()> {
        self.post(SAVE_PRESET_PATH, request)
    }

    pub fn use_preset(&self, request: &UsePresetRequest) -> anyhow::Result<()> {
        self.post(USE_PRESET_PATH, request)
    }

    /// Copies files and folders into the samples of what is open, and
    /// answers what was imported and what was left out.
    pub fn import(&self, request: &ImportRequest) -> anyhow::Result<ImportReply> {
        let mut response = self
            .agent
            .post(self.url(IMPORT_PATH))
            .config()
            .timeout_global(Some(IMPORT_TIMEOUT))
            .build()
            .send_json(request)
            .with_context(|| self.unreachable())?;
        if !response.status().is_success() {
            return Err(refusal(&mut response));
        }
        Ok(response.body_mut().read_json()?)
    }

    pub fn samples(&self) -> anyhow::Result<SampleList> {
        self.get(SAMPLES_PATH)
    }

    /// The takes the recorders of what is open have written.
    pub fn takes(&self) -> anyhow::Result<TakeList> {
        self.get(TAKES_PATH)
    }

    pub fn sample(&self, request: &SampleRequest) -> anyhow::Result<()> {
        self.post(SAMPLE_PATH, request)
    }

    pub fn chop(&self, request: &ChopRequest) -> anyhow::Result<()> {
        self.post(CHOP_PATH, request)
    }

    /// Makes a looper's clip a sample on a pad, and answers its name.
    pub fn resample(&self, request: &ResampleRequest) -> anyhow::Result<ResampleReply> {
        self.ask(RESAMPLE_PATH, request)
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        let mut response = self
            .agent
            .get(self.url(path))
            .call()
            .with_context(|| self.unreachable())?;
        if !response.status().is_success() {
            return Err(refusal(&mut response));
        }
        Ok(response.body_mut().read_json()?)
    }

    /// A request whose answer says nothing.
    fn post<R: Serialize>(&self, path: &str, request: &R) -> anyhow::Result<()> {
        let mut response = self
            .agent
            .post(self.url(path))
            .send_json(request)
            .with_context(|| self.unreachable())?;
        if !response.status().is_success() {
            return Err(refusal(&mut response));
        }
        Ok(())
    }

    /// A request answered with JSON.
    fn ask<R: Serialize, T: DeserializeOwned>(&self, path: &str, request: &R) -> anyhow::Result<T> {
        let mut response = self
            .agent
            .post(self.url(path))
            .send_json(request)
            .with_context(|| self.unreachable())?;
        if !response.status().is_success() {
            return Err(refusal(&mut response));
        }
        Ok(response.body_mut().read_json()?)
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn unreachable(&self) -> String {
        format!("the Trama server on port {} does not answer", self.port)
    }
}

/// What a refusal says, or its status when it says nothing readable.
fn refusal(response: &mut ureq::http::Response<ureq::Body>) -> anyhow::Error {
    let status = response.status();
    match response.body_mut().read_json::<ErrorReply>() {
        Ok(reply) if reply.unsaved => Unsaved(reply.error).into(),
        Ok(reply) => anyhow::Error::msg(reply.error),
        Err(_) => anyhow::anyhow!("the server answered {status}"),
    }
}
