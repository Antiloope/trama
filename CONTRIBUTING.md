# Contributing to Trama

## Setting up

1. Install Rust with [rustup](https://rustup.rs). `rust-toolchain.toml`
   picks the latest stable release with `rustfmt` and `clippy`.
2. Install the system libraries: ALSA for MIDI, PipeWire for audio,
   libclang to generate PipeWire's Rust bindings, libudev for gamepads.
   - Debian and Ubuntu: `sudo apt install pkg-config libasound2-dev libpipewire-0.3-dev libclang-dev libudev-dev`
     (what CI installs);
   - Fedora: `sudo dnf install alsa-lib-devel pipewire-devel clang-devel systemd-devel`;
   - macOS: `xcode-select --install`.

## Everyday commands

| Command                                     | What it does                               |
|---------------------------------------------|--------------------------------------------|
| `cargo run -- doctor`                       | list the audio outputs and inputs, MIDI ports and gamepads Trama finds |
| `cargo run --release`                       | run the server, in this terminal           |
| `cargo run -- status`                       | ask the running server what it has open    |
| `cargo run -- load examples/sequencer`      | open the example sequencer in the running server |
| `cargo test --workspace`                    | every test in every crate; renders of the synth land in `target/renders/` |
| `TRAMA_UPDATE_SNAPSHOTS=1 cargo test -p trama-engine --test synth` | record the synth's snapshots again, after a change meant to alter its sound |
| `cargo fmt --all`                           | format the code                            |
| `cargo clippy --workspace --all-targets -- -D warnings` | lint                           |
| `cargo deny check`                          | check every dependency's license (install it with `cargo install cargo-deny`) |
| `scripts/check-docs.sh`                     | check the documentation rules below        |

Debug builds are partly optimized (see `[profile.dev]` in `Cargo.toml`),
because audio code without optimizations can be too slow to keep time.
`Cargo.lock` is committed so both systems build with the same library
versions.

## Tests

From fastest to slowest:

1. **Unit tests**, next to the code they test: the building blocks of
   sound in `trama-dsp` (sines and powers of two against the true ones,
   oscillators that alias far below their note, the filter's response,
   envelopes in their times, which voice a note takes), the synth's queue
   of notes and its voices, the sampler's voices, fades and pitch, names,
   MIDI encoding, scales and note names,
   zones, row buttons and transforms, Launchpad bytes, gamepad events, the
   clock map, the cushion between the audio input and output, its round
   trip and the loop that steers its resampler, what the server's log says
   about the audio input, how a command names a module's input, the
   server's lock and how it lets go of a client that falls behind, the
   text of points, `trama.yaml`, `gear.yaml`, presets and WAV files read
   back as they were written, samples read alike from the WAV, AIFF and
   FLAC files in `crates/trama/tests/sounds/`, converted to another rate,
   and imported from a folder tree, and the open project recording a loop,
   saving it and opening it again, and playing an imported sample from a
   pad, chopping one and making one of a clip, with an engine the test
   runs itself. The open
   project also runs on a stand-in for the hardware, whose MIDI ports the
   test plugs in and out: it opens with a device missing, connects it
   when it appears, keeps every connection when another grid replaces
   one, and learns the control that moves.
   `crates/trama-io/src/audio/clocks_apart.rs` runs an input and an output
   offline on clocks that drift apart, for minutes, and checks that the
   cushion stays put and a sine comes out clean.
2. **The core as a black box** (`crates/trama-core/tests`): devices,
   modules and connections set up, inputs in, engine commands,
   notifications and the engine patch out. `step_sequencer.rs` connects the
   sequencer as the example sequencer project does; `looper.rs` presses clips, scenes, stop
   and delete and feeds back what the engine reports; `patch.rs` checks
   what connections accept, refuse and carry, that connecting again
   changes a transform, and that a sequencer plays only with a clock;
   `metronome.rs` follows a clock and flashes its light with the engine's
   reports of each beat; `synth.rs` plays a synth from
   a sequencer and a keyboard, moves its settings with knobs and sticks
   over their spans and gives it presets; `sampler.rs` plays a sampler
   from a grid and a sequencer, lights its pads and checks the samples put
   on them; `describe.rs` checks names,
   what each kind of device offers, the light back of a connection, the
   text of points, and that each module is built again as it was
   described.
3. **The engine offline** (`crates/trama-engine/tests`): it runs without a
   sound card. `offline.rs` checks which MIDI comes out on which sample,
   for several block sizes and while patches are swapped; `graph.rs` feeds
   the audio graph synthetic input and checks exactly what comes out;
   `looper.rs` records loops and checks on which sample they start, what
   they play back, at which speed, and what a full memory, a stopped clock,
   a clock that goes, the latency and a swap do to them, and that a clip copied out or loaded
   in is the clip; `synth.rs` checks on which sample a synth plays its
   notes, that the block size does not change its sound, and what a swap
   and a stopped clock do to it; `sampler.rs` does the same for a
   sampler's pads, on both of its sides, and checks the pads it is given;
   `metronome.rs` checks on which sample each beat's click starts, that
   the first beat of a bar is told apart, and what a new tempo, a stopped
   clock and a swap do to it.
   The renders of these tests, and of `trama-dsp`'s blocks and Trama's
   presets, are written to `target/renders/` as WAV files to listen to.
   Two of the synth's are **snapshots**: they are compared, sample by
   sample, with the recordings in `crates/trama-engine/tests/snapshots/`,
   and fail when one differs by more than -60 dB. A change meant to alter
   the sound records them again with `TRAMA_UPDATE_SNAPSHOTS=1`; listen to
   the new ones before committing them.
4. **The server as a black box** (`crates/trama/tests/server.rs`): it
   starts inside the test with no sound card, on a free port and a
   temporary user data folder, and is driven through its API. Two
   WebSocket clients see the same change, a control a module does not have
   is refused with its reason, requests from other sites are refused, a
   second server says where the first one is, a patch built with requests
   is saved and opens again, leaving unsaved changes is refused, the
   scratch project survives a restart, a broken project changes nothing,
   presets are listed, saved and given to modules, samples are imported
   and put on pads,
   devices join a project, missing, and are saved in its `gear.yaml`, and
   the monitor example, turned up, is saved elsewhere and stays as it was.
   For the web page: it is served with headers that keep it to this
   server, connections come in parts, connecting again changes a
   transform, a pad taken out of its zone keeps the zone's light, a module
   without a clock is a warning, boxes keep their places in the project,
   every kind of module is described with what `POST /api/add` takes,
   folders are listed with the projects among them, projects opened and
   saved are kept as recent for this computer, takes are listed by
   recorder, newest first, and a learn whose client goes stops waiting. The page and the design system are served
   file by file, and only their own files. The page's JavaScript stays thin, with
   nothing to decide, so these tests of the API cover what it relies on;
   no browser runs in CI.
   `crates/trama/tests/examples.rs` opens the examples, checks that they
   read back as they are written and do not save themselves, and plays
   them offline: the sequencer shares the grid with the looper and plays
   its synth, monitoring starts muted, plays each input on both sides once
   turned up, and is muted again on the way out, and the synth example
   plays its bass line with no devices. `presets.rs` plays each of
   Trama's presets.
5. **Real-time safety** (`crates/trama-engine/tests/realtime.rs`): the
   processor runs under `assert_no_alloc`, which aborts the test if the
   audio path allocates, with step players, gains and loopers recording,
   playing, being swapped and having their clips copied out, synths
   playing more notes than they have voices and room for, samplers
   given new samples while they play them, and metronomes following a
   clock that changes tempo, stops and starts. `clocks_apart.rs` does the same for the input's
   resampler and the cushion.
6. **End to end, without hardware**: `cargo run -p trama-io --example
   fake_gear` creates a pretend Launchpad on virtual MIDI ports (Linux and
   macOS). Run the server, open the example sequencer (`cargo run -- load
   examples/sequencer`), whose grid it passes for, and it listens to the
   synth's virtual port, presses pads, plays, stops, and reports the notes
   the synth got and how steady the MIDI clock was.
7. **With the gear**: `trama doctor`, then the server with the examples
   and the real devices (`trama replace synth "My Synth"`).

CI (`.github/workflows/ci.yml`) runs tests 1 to 5 on Linux and macOS for
every push to a pull request that targets `main`, runs formatting and clippy
on Linux only, and checks licenses.
It caches the build of the dependencies between runs. Tests 6 and 7 need a
MIDI system and hardware, so they are run by hand.

## Documentation

The repository describes Trama as it is today. Plans, ideas, bugs and
things to try live in [GitHub issues](https://github.com/Antiloope/trama/issues),
labelled `enhancement`, `bug` or `testing`.

| Where                       | What goes there                                                         | What does not                          |
|-----------------------------|-------------------------------------------------------------------------|----------------------------------------|
| Names in the code           | The first documentation: types, functions and variables that explain themselves | —                              |
| `//!` on a crate or module  | What it is responsible for and its rules, in a few lines                | History, links to document sections    |
| `///` on public items       | What the signature cannot say: units, ranges, edge cases, invariants    | The name restated                      |
| `//` inside a function      | A non-obvious *why*                                                     | *What* the code does, to-do notes, plans |
| `README.md`                 | What Trama is, requirements, how to build, run and play                 | Project status, phases                 |
| `CONTRIBUTING.md`           | How to work on the repository                                           | —                                      |
| `docs/architecture.md`      | How Trama is built: layers, messages, time, threads, crates             | Features that do not exist             |
| `docs/decisions.md`         | Why it is built this way: decisions the code reflects, in the present tense | Decisions about work not done      |
| GitHub issues               | Plans, ideas, bugs, things to try                                       | —                                      |

A few more rules:

- No to-do or fix-me comments: open an issue.
- Code never points at issues, plans or numbered document sections.
- A change that alters behaviour updates the README and `docs/` too.

`scripts/check-docs.sh` looks for the words that usually break these rules
(project phases, reminders, section numbers) in every tracked file. Run it
before opening a pull request. Claude Code runs it automatically: the hooks
in `.claude/settings.json` check each file an agent edits, and every changed
file before the agent finishes. Agents read the same rules from `AGENTS.md`
(`CLAUDE.md` imports it).

## Code conventions

- Code, comments, docs, commit messages and issues are in English.
- Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- Trama is GPL-3.0-or-later, so every dependency must be compatible (MIT,
  Apache-2.0, BSD, ISC, Zlib, MPL-2.0, LGPL, GPL-2.0-or-later, ...).
  `cargo deny check` enforces the list in `deny.toml`; check a new license
  before adding it there.
- No `unsafe`: the workspace lints forbid it.
- Crates depend on each other only as `docs/architecture.md` describes.
- Trama works with whatever gear its user has:
  - code that knows a particular model of device lives only in that model's
    adapter in `trama-io`;
  - the protocol, the core and the engine talk about kinds of controls
    (pads, row buttons, arrows, gamepad buttons and sticks), never about
    models;
  - defaults never assume a particular device;
  - code, comments and docs name a model only where Trama has an adapter
    for it; examples use made-up names ("My Synth").
- Nothing on the audio thread may allocate, lock, block, print or touch
  files.
- The web page is drawn with the design system's parts
  (`docs/design-system.md`), and its CSS takes its colours, typefaces,
  radii and durations from the tokens. Its modules in
  `crates/trama/src/page/app` keep to their layers, as
  `docs/architecture.md` describes: `lib/`, `core/`, `actions/`, `ui/`,
  each using only those below; `core/` and `actions/` never touch the
  DOM. A new file is listed in `crates/trama/src/server/page.rs`.

## Changes

- One branch and one pull request per change.
- The pull request says what changed and how it was tested, including what
  could not be tested (for example, hardware that was not connected).
- CI must pass before merging.
