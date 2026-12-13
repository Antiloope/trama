# Trama

Trama connects synths, MIDI controllers and gamepads and plays them together,
in time with the sound card, without a DAW, and has a synth and a sampler of
its own. It is free software written in Rust, and runs on Linux and macOS.

Trama runs as a server with one project open, a folder that holds
everything a song needs, which commands in other terminals build, play,
save and open through its API. A project is a patch: modules such as a step
sequencer, a looper, a gain, a mixer, a synth, a sampler, a recorder or a
metronome,
connected to the devices the way a patchbay connects gear; [the
architecture](docs/architecture.md) explains modules and connections.

Three example projects come with it. In one, an 8-step sequencer and a
looper share a grid controller: the grid edits the pattern and shows the
playhead, a gamepad adds pitch bend and modulation, a synth with a MIDI
input plays the notes and follows Trama's MIDI clock, and the looper
records what reaches the sound card's inputs into loops that follow the
tempo. In another, the sound card's inputs, a synth's audio or a
microphone, play through Trama's mixer to its outputs. In the third, a sequencer
plays a bass line on Trama's own synth, with no gear but the sound card.

## Supported devices

| Kind             | What works                                                            |
|------------------|-----------------------------------------------------------------------|
| Sound cards      | any output and input the system offers (PipeWire or ALSA on Linux, CoreAudio on macOS), with every channel they have; an input on another clock than the output is resampled (see below) |
| Synths           | anything with a MIDI input: hardware, or a program on a virtual MIDI port; and Trama's own (see "Trama's synth") |
| Grid controllers | Novation Launchpad X                                                  |
| MIDI controllers | any keyboard, pad box or box of knobs, faders and pedals that sends MIDI notes, control changes or pitch bend |
| Gamepads         | those gilrs recognises (evdev on Linux, IOKit on macOS)               |

## Build

Install Rust from [rustup.rs](https://rustup.rs) and the system libraries:

- Debian and Ubuntu: `sudo apt install pkg-config libasound2-dev libpipewire-0.3-dev libclang-dev libudev-dev`
- Fedora: `sudo dnf install alsa-lib-devel pipewire-devel clang-devel systemd-devel`
- macOS: `xcode-select --install`

## Run

See what Trama can find (audio outputs and inputs with their channels, MIDI
ports, gamepads):

```sh
cargo run -- doctor
```

### The server

Without a command, Trama runs its server in the terminal, prints its log
there and stops on Ctrl+C:

```sh
cargo run --release
```

The server has one project open. It starts on the scratch project, as it
was left: what is made there is saved, as it changes, in the user data
folder (`~/.local/share/trama`, or `$XDG_DATA_HOME/trama`, on Linux;
`~/Library/Application Support/trama` on macOS), until it is saved as a
project. It opens the sound card and the devices the project uses (see
"Devices"). Other terminals are its clients:

```sh
cargo run -- status
```

```
trama 0.1.0
  address:    http://localhost:8726
  project:    the scratch project
  sound card: My Card (48000 Hz, 2 channels)
  modules:    clock (clock)
  devices:    none
  connections: none
  clock:      stopped, 120 BPM
```

Commands build the patch while it plays:

```sh
trama add step-sequencer seq --steps 16
trama ports seq
trama connect clock.clock seq.clock
trama connect loops.out_1_left audio-out.1
trama connections
trama press clock.play       # as a button would
trama set clock.tempo 96     # as a knob would
trama configure seq steps=8 scale=minor
trama rename seq bassline    # its connections follow it
trama remove bassline
```

A step sequencer, a metronome, and a looper on a clock, play only with a
clock connected to their `clock` input, as `trama connect clock.clock
seq.clock` does; `trama status` warns about one without.

`trama connect` takes what produces first and what receives second. Points
are written `device.control`, `device.pad:4,5`, `device.pads:1-4,1-8` (rows 1
to 4, columns 1 to 8), `device.row_buttons:5-8`, `device.midi`,
`audio-in.1`, `audio-out.2` or `module.port`, counting from 1 from the
bottom-left. A MIDI controller's controls are written by their MIDI channel,
from 1, and their MIDI number, 0 to 127 as every manual prints it:
`keys.key:1,60` (key 60 on channel 1), `keys.keys:1,36-59` (keys 36 to 59;
`keys.keys:1` is every key), `keys.knob:1,74` (control change 74) and
`keys.bend:1` (the pitch bend wheel). Connecting controls to a module's
input also lights them with the module's light of the same name, when they
have lights and no other connection lights them already; `--no-lights`
connects only the presses. `--map 0..1:60..180` and `--curve exponential`
transform a moving value on its way; without them, a control's whole travel
covers a span that suits the input, which `trama ports` shows: a knob turns
`clock.tempo` from 60 to 180 BPM. Connecting again what is connected
already changes its transform, without cutting it on the way. `trama
connect --learn seq.play` waits for a control to move and connects it, so
no one needs to know what it is called; for an input shaped like a grid, it
waits for two pads at opposite corners of the zone, or the first and last
keys of a range.

`trama press` presses and releases a module's input, and `trama set` gives
one a value in its own unit: BPM for a clock's `tempo`, decibels for a
gain's `level`, Hz for a synth's `cutoff`. An input shaped like a grid takes a cell, so `trama press
seq.grid:3,1` puts the third scale degree on the first step, and one shaped
like a keyboard takes a MIDI note: `trama press kb.keys:60`.

A project is a folder:

```
my-song/
├── trama.yaml   the modules, with their settings and what was played into them, the connections, and where the web page draws them
├── gear.yaml    the devices it uses and how to recognise them
├── loops/       what the loopers recorded, one WAV file per clip
├── samples/     the sound files its samplers play (see "Trama's sampler")
└── recordings/  what its recorders recorded, a folder per take (see "Recording")
```

```sh
trama save ~/music/my-song     # the scratch project becomes this project
trama load ~/music/other-song  # the music stops, and the other one opens
trama unload                   # back to an empty scratch project
trama autosave off             # then `trama save` saves it
```

Autosave is on unless a project turns it off. Leaving a project with
unsaved changes, or the scratch project with anything in it, asks whether
to save or discard them; `--save` and `--discard` answer for scripts. With
autosave off and unsaved changes, the first Ctrl+C on the server says so,
and a second one quits without saving.

The server listens on localhost only, and answers only programs on this
computer and its own pages. Its address opens its web page in a browser
(see "The web page"). `--port` picks another port; commands find the server
whatever its port. One server runs at a time. [The
architecture](docs/architecture.md#the-server) describes the API.

Two more options say how this computer runs the sound card, whatever
project is open: `--block-size`, which takes the place of the block size
the computer has set (256 frames until the page's Settings change it), and
`--latency-trim` (see "Playing the sound card's inputs" and "Looping"):

```sh
cargo run --release -- --block-size 128 --latency-trim -2
```

### The web page

The server's address, `http://localhost:8726`, opens Trama's web page in a
browser on the same computer. The page is one more client of the server,
like the commands: what it does, a command can do too, and several pages at
once see the same project and its changes.

- The side panel's Modules view lists the kinds of module, and its Gear
  view the devices the project uses and the gear plugged in that it does
  not, one row for each piece of gear. Dragging a row onto the canvas, or
  clicking it, adds it at once: a module with its defaults, or a piece of
  gear as a box for each of its parts, such as `my-synth-midi-in` and
  `my-synth-midi-out` for a synth Trama reads and plays, or one box,
  `my-grid-pads`, for gear Trama has an adapter for. A double click on a
  box's name renames it, and a module's settings change in its detail.
  Resting the pointer on a row shows it at a glance, beside the list: a
  small face with its jacks named, and a line on what it does, or which
  boxes a piece of gear adds.
  The Takes view lists what the project's recorders wrote, by recorder,
  newest first, each take with its length; a recorder that records says
  so with a red light. The Sounds view lists the project's samples. The
  Projects view lists the projects opened or saved lately on this
  computer, then those beside the open one; clicking one opens it. At the
  panel's foot are the main clock, to play and stop it, record and set its
  tempo, with sixteen lights that follow its bar, a sixteenth note each;
  the warnings that belong to no box; and the sound card. Record starts a
  take with every recorder of the project, or stops those that record;
  with no recorder it says so and offers to find one.
- ⌘K (Ctrl+K), or the Find field of the panel, opens the finder. What is
  typed finds kinds of module and the patch's modules, gear, presets, the
  projects beside the open one, settings and actions, each under its tab
  with how many it found; All shows the best match first, then up to three
  of each tab. With nothing typed, it suggests what goes with what is
  selected, gear just plugged in, and what was chosen lately. A pane at
  the right previews the highlighted result: a box at a glance, a project
  as a sketch of its boxes and cables, an action with its shortcut, or a
  setting (the tempo, autosave, the block size, the theme, whether the
  system's gear is listed), which ← → change right there. ↑ ↓ move, ⇥ goes
  to the next tab and ⌘1 to ⌘7 to one, ↵ places, shows, opens or does the
  result, and ⌘↵ also connects it to what is selected: to a box, by the
  first kind of cable, notes, audio or clock, that one sends and the other
  takes; to a jack, by the first jack of the box that meets it. A box the
  finder places lands beside what is selected, or in the view.
- The patch is a canvas: a box for each device and module, a cable for each
  connection, coloured by what it carries: audio, control, notes, clock,
  and the light back to a control, drawn over its press. A grid's box draws
  its pads, coloured by the zone each one goes to. A missing device and its
  cables stand out, and so does a `clock` input with no clock connected; a
  box with a warning lights red. The buttons at the bottom hide or show
  the cables of each kind; the finder's Arrange lays every box out in
  columns again.
- Clicking a box, a jack or a cable shows its detail on a sheet at the top
  of the view, with a line down to what is selected. A module's detail
  lists its jacks, each with where it goes, and its settings, each with a
  ladder; a device's lists its jacks and what it offers, and a synth's
  the MIDI channel it listens on, with "Find channel…", which plays it
  middle C one channel at a time until the person hears it. A problem turns
  the sheet red, says what is wrong and offers its fix: connect the main
  clock to a module that has none, use another device in place of a
  missing one. From the detail a module takes a preset or is kept as one,
  is duplicated or removed; a device is replaced or removed; an input
  learns the next control that moves; a cable gets a map and a curve, its
  light back, or is disconnected.
- Right-clicking a box opens its menu: Preset, Duplicate, Learn a control
  and Remove, or Replace and Remove for a device; right-clicking a cable
  offers its light back and Disconnect. Removing a module or disconnecting
  cables says so with an Undo, which puts back the module, its settings,
  its place and its cables, or the cables. Delete or Backspace removes
  what is selected, ⌘D (Ctrl+D) duplicates a module, and Escape clears the
  selection.
- Every box, and every jack that has a cable or can start one, takes the
  keyboard's focus. Enter on a jack lists the jacks a cable from it can go
  to, and connects the one chosen; Space does what a click does: shows its
  detail, or folds and unfolds a group. Enter on a box selects it, the
  arrows move it (Shift moves it further), and the menu key or Shift+F10
  opens its menu.
- The canvas zooms from 25% to 200%: with the buttons at its bottom right,
  ⌘ (Ctrl) and the wheel or a trackpad's pinch, which keep the point
  under the pointer still, or the keys `-`, `=`, `0` for 100% and `1` to
  fit every box. Boxes keep their places at any zoom.
- On a touch screen one finger drags a box, a cable or the background, two
  fingers pinch to zoom, and what a finger presses is at least 44 px.
- Dragging from what produces to what receives connects them; dragging
  from an input with one cable moves that cable, or lets it go. Dragging
  across a grid's pads marks a zone, or one pad. Dragging the bare
  background pans the canvas.
- Many audio cables go in one drag. A folded group of audio jacks (`×16`)
  is one end: dropped on another folded group it connects them in order;
  dropped on a channel of the sound card it goes on from there, one channel
  after another, and comes round to the first after the last, so a
  sampler's outputs spread over left and right; one cable dropped on a
  folded group feeds every port of it. Shift+click picks jacks, in the
  order they are clicked, and dragging one of the picked jacks makes all
  their cables the same way; Escape or a click on the background drops
  the picks. A click unfolds a group, which then works one jack at a time,
  and a button before its jacks folds it back.
- The project's name, at the top of the panel, opens its menu: save, save
  as, open and close projects, choosing folders with a browser of this
  computer's, the recent projects, and autosave.
- `http://localhost:8726/design` shows Trama's design system: its tokens,
  and each of its parts in every state, in the light and the dark theme.
- The settings button, at the foot of the panel, opens what belongs to this
  computer and not to the project, kept for the next time Trama runs on it.
  The block size of the sound card is chosen there, from 64 to 1024
  frames. A new block size opens the project again with the sound card, so
  the music stops, and the page asks first if that would lose unsaved
  changes. The theme, the system's, dark or light, is chosen there too, and
  kept by the browser.

Where each box sits is saved in the project's `trama.yaml`, so moving one is
a change like any other. A project without places is laid out in columns:
devices that send, modules, devices that receive.

### Devices

A project says which devices it uses in `gear.yaml`, so it opens on
another computer or with other gear and says what is missing. Each device
has a name its connections call it by, a kind, and part of the name the
system gives it, as `trama doctor` lists it:

```yaml
version: 2
devices:
  audio-out:
    kind: audio-output
    device: USB Audio
  pads:
    kind: grid
    model: launchpad-x
  mono:
    kind: midi-synth
    port: My Synth
    channel: 2
  keys:
    kind: midi-controller
    port: My Keyboard
  joy:
    kind: gamepad
```

| Kind              | What it is                     | Recognised by                                         |
|-------------------|--------------------------------|-------------------------------------------------------|
| `grid`            | pads in rows and columns, lit  | `model` (`launchpad-x`), and `port` to tell two apart |
| `midi-synth`      | anything with a MIDI input, on the MIDI `channel` it listens on (1 without one) | `port`, or `virtual`: a port Trama creates |
| `midi-controller` | keys, knobs, faders, pedals and a pitch bend wheel that send MIDI, no lights | `port` |
| `gamepad`         | buttons and sticks, no lights  | `device`; without it, any gamepad                     |
| `audio-output` | the sound card's output, `audio-out`, Trama's clock | `device`; without it, the system's default |
| `audio-input`  | the sound card's input, `audio-in` | `device`; without it, the system's default        |

Without `audio-out` the server plays through the system's default output,
and without `audio-in` it opens no input.

```sh
trama devices                                  # the project's devices, connected or missing, and the others here
trama use grid pads --model launchpad-x        # add a device, under the name its connections use
trama use midi-synth mono --port "My Synth" --channel 2
trama use midi-synth soft --virtual "trama synth"
trama channel mono 3                           # the MIDI channel it listens on
trama probe mono                               # middle C on each channel in turn, to hear which it answers
trama use midi-controller keys --port "My Keyboard"
trama use gamepad joy
trama use audio-output --device "USB Audio"    # the project opens again with it
trama replace pads "LPX MIDI 2"                # another grid as pads; every connection stays
trama remove joy                               # the device and its connections
```

When a project opens, every device that is there is connected. One that
is missing is a warning in the log and in `trama status`; the project opens
anyway, and that device's connections do nothing until it is plugged in,
when it connects by itself. Trama never puts another device in a missing
one's place: `trama replace` does, with a device of the same kind, and
saving writes it to `gear.yaml`. A device plugged in that the project does
not use is listed by `trama devices`, and nothing is connected to it. In
the web page, the panel's Gear view lists them a row for each piece of
gear, with its ports and sound card devices, such as a card's outputs and
inputs, together; the system's own (the
MIDI loopback, Trama's ports, the sound card's default, and on PipeWire
programs' streams, speakers on the network, and of a card that PipeWire
also splits into parts, the whole of its output and the parts of its
input) stay out of the list until "Show all". A card's input is listed
whole, with every channel, since a project opens one input.

A synth listens on one MIDI channel, which it keeps in `gear.yaml`:
whatever plays it, a keyboard or a sequencer, reaches it on that channel,
so the channel is set once, on the synth. A synth's own keys may send on
another channel than the one it listens on. To find the one it listens
on, `trama probe` plays middle C on each channel in turn, and in the web
page "Find channel…", in the synth's detail, plays one channel at a time
until it sounds. A project from before a synth kept its channel gives each
synth the channel its keyboards and sequencers played on, when it opens.

A device plugged out and in again, or one that restarts, is connected
again, even when it comes back between two looks at the MIDI ports with
the same name; on Linux the ALSA sequencer says when a port goes.

A MIDI port has two sides: a synth with keys can be a `midi-controller` on
the port it sends on and a `midi-synth` on the one it listens to, two
devices of the project. Connections name a MIDI controller's keys and
knobs by the notes and control numbers it sends, so another controller in
its place keeps them only if it sends the same ones.

The sound card is the engine's clock, so another sound card stops the music
and opens the project again with it, after saving what saves itself. A
named output that is not there gives way to the system's default, since
without one nothing plays; once it is plugged in, `trama replace audio-out
"USB Audio"` opens the project with it.

### Playing a keyboard

A `keyboard` module plays the keys connected to it as notes, the moment
they are pressed, with the pitch bend and modulation wheels and a sustain
pedal. The synth it plays hears them on the channel it listens on:

```sh
trama add keyboard kb
trama connect keys.keys:1 kb.keys        # every key of channel 1
trama connect keys.bend:1 kb.pitch_bend
trama connect keys.knob:1,1 kb.modulation
trama connect keys.knob:1,64 kb.sustain  # the sustain pedal
trama connect kb.notes mono.midi
```

A zone of a grid's pads plays it too: its bottom-left pad plays the
keyboard's `root`, each pad to the right a semitone higher and each row
up a fourth, and the pads light up as they play.

```sh
trama add keyboard notes --root C2
trama connect pads.pads:1-4,1-8 notes.pads   # the bottom four rows
trama connect notes.notes mono.midi
```

Each key plays its own note, so two keyboard modules, each on a range of
keys, split one keyboard in two: `keys.keys:1,0-59 -> low.keys` and
`keys.keys:1,60-127 -> high.keys`. Any key or knob also reaches any other
input: `keys.key:1,36` presses `clock.play`, `keys.knob:1,74` with `--map
0..1:60..180` turns the tempo, and a range of keys meets an input of one
row or one column, such as a looper's scenes, from its lowest key. A knob,
a fader or a pedal presses when it goes past the middle, so a button or a
pedal that sends a control change presses an input such as `play` or
`mute`.

### Trama's synth

A `synth` module is Trama's own instrument. Each of its voices mixes two
oscillators and noise, sends them through a filter that an envelope of its
own opens, and shapes them with a loudness envelope; an LFO adds vibrato,
as deep as the modulation wheel says, and moves the filter. Sequencers and
keyboards play it through a connection between modules, and its sound goes
wherever its `out` is connected:

```sh
trama add synth bass --preset bass
trama connect seq.notes bass.notes
trama connect kb.notes bass.notes
trama connect bass.out audio-out.1
trama connect bass.out audio-out.2
trama set bass.cutoff 800
trama connect keys.knob:1,74 bass.cutoff   # a knob covers 20 Hz to 20 kHz
```

It plays every note it is sent, whatever its MIDI channel, with up to as
many at once as its voices (`--voices`, 1 to 16, 8 unless a preset or the
command says otherwise); a new note takes the voice of the oldest when they
all sound. The pitch bend wheel bends two semitones either way, and the
sustain pedal holds notes. Every other setting is an input of the same
name, in its own unit, which glides to a new value over 10 ms:

| Input | What it sets | Unit and limits |
|-------|--------------|-----------------|
| `osc1`, `osc2` | each oscillator's waveform | `sine` (0), `triangle` (1), `saw` (2), `pulse` (3); a press moves to the next |
| `detune` | how far the second oscillator is from the first | semitones, -48 to 48 |
| `mix` | how much of the second oscillator is heard | 0, only the first, to 1, only the second |
| `pulse_width` | the part of each cycle a pulse is high | 0.01 to 0.99 |
| `noise` | white noise beside the oscillators | 0 to 1 |
| `filter` | the filter's mode | `lowpass` (0), `highpass` (1), `bandpass` (2); a press moves to the next |
| `cutoff` | where the filter cuts | Hz, 20 to 20 000 |
| `resonance` | a peak at the cutoff | 0 to 1 |
| `filter_env` | how far the filter's envelope moves the cutoff | octaves, -10 to 10 |
| `filter_attack`, `filter_decay`, `filter_release` | the filter's envelope | seconds, 0.001 to 30 |
| `filter_sustain` | the level the filter's envelope holds | 0 to 1 |
| `attack`, `decay`, `release` | the loudness envelope | seconds, 0.001 to 30 |
| `sustain` | the level a held note keeps | 0 to 1 |
| `lfo_rate` | how fast the LFO goes | Hz, 0.01 to 50 |
| `lfo_filter` | how far the LFO moves the cutoff | octaves, 0 to 10 |
| `vibrato` | how far the LFO moves the pitch with the modulation wheel all the way up | semitones, 0 to 12 |
| `level` | how loud it is | decibels, -96 to 12 |

#### Presets

A preset keeps a module's settings to use in another module or another
project. Trama has three synths of its own, `bass`, `lead` and `pad`;
yours are files in `presets/` in the user data folder, and one of yours
comes before Trama's of the same name.

```sh
trama presets                          # yours and Trama's
trama add synth lead --preset lead     # start from one; the other options change it
trama preset save bass my-bass         # keep a module's settings as one of yours
trama preset use pad bass              # give one to a synth while it plays
```

Using a preset copies its settings into the module, so a project never
depends on a preset to open. Any module's settings can be saved as one (a
looper's without its recordings, a sampler's without its samples). A synth
glides to the new sound and keeps
its notes, a gain glides to its level, and a keyboard lets go of its notes
and plays from its new root; the other kinds take a preset when they are
added, with `trama add <kind> <name> --preset <preset>`.

### Trama's sampler

A `sampler` module plays samples: sound files in the project's `samples/`
folder. It has a grid of pads, 4 × 4 unless `--rows` and `--columns` say
otherwise. Pad 1 is the bottom-left one, and pads count along each row,
then up. Each pad is also a MIDI note, from `--root` (36, C2, by default),
so a grid, a step sequencer on the chromatic scale, a keyboard or a MIDI
pad box plays it:

```sh
trama import ~/sounds/drums /media/me/DRIVE   # copy files and folders into samples/
trama samples                                 # what the project has
trama add sampler drums
trama sample drums drums/kick.wav --pad 1     # a sample on a pad
trama sample drums DRIVE/break.flac --pad 2 --start 1.5 --end 2   # a part of one, in seconds
trama chop drums DRIVE/break.flac --first 5 --slices 8           # equal slices on pads 5 to 12
trama sample drums --pad 1 --clear            # an empty pad again
trama connect pads.pads:1-4,1-4 drums.pads    # played from a grid, which lights the pads that hold a sample
trama connect seq.notes drums.notes
trama connect drums.out_left audio-out.1
trama connect drums.out_right audio-out.2
trama set drums.level -6
```

- **Importing**: `trama import` copies WAV, AIFF and FLAC files, of 16, 24
  or 32-bit integers or floats, mono or stereo (of more channels, the first
  two), up to ten minutes each. A folder keeps its name and the folders
  inside it. A drive is a folder, so a device that mounts as a drive and
  shows its sounds as files imports the same way. Hidden files and files of
  other kinds are left out; a name another file has gets `-2`, `-3`..., and
  a file already there is not copied again. Files are copied at once,
  whatever autosave says. On macOS, the terminal asks for permission the
  first time it reads a removable drive; System Settings, Privacy &
  Security, Files and Folders changes the answer.
- **Playing**: a pad plays its whole sample, or with `--held` while it is
  held, and the sustain pedal holds it. A pad played again starts over. The
  sampler plays up to `--voices` samples at once (1 to 16, 8 by default).
- **Melodic**: `trama add sampler vox --melodic --root C4` plays one sample
  at the pitch of each note: `--root` plays it as it was recorded, an octave
  up plays it twice as fast, and the pitch bend wheel bends it two
  semitones either way. It takes its sample without a pad: `trama sample
  vox vox.aif`.
- **Resampling**: `trama resample loops.clips:1,2 drums --pad 9` copies the
  clip of scene 1, track 2 of the looper `loops` into `samples/` as
  `loops-scene-1-track-2.wav`, and puts it on pad 9.

`trama.yaml` names each pad's sample by its path inside `samples/`, and a
part of one by its frames. Saving the project in another folder copies its
samples; a pad whose file is missing when the project opens is left empty,
with a warning. A sampler's preset keeps its settings, not its samples.

### The metronome

A clock keeps time but makes no sound and shows nothing. A `metronome`
module follows a clock and lets you hear and see it: a click on every
beat, out of its `out`, and a light, `beat`, that flashes with it.

```sh
trama add metronome click
trama connect clock.clock click.clock    # the clock to follow
trama connect click.out audio-out.1      # or through a gain, for its volume
trama connect click.beat pads.row_button:8
trama press clock.play
```

- **Click**: a short high tone, on the exact sample of each beat, so it
  lines up with the notes and the loops of the same clock. Its volume is a
  `gain`'s: connect `click.out` to one to turn it down or mute it.
- **Accent**: the first beat of each bar is higher and louder, and its
  light is green where the others are white. `--no-accent` makes every beat
  alike.
- **Light**: dim between beats, so a control shows where the light is.
  Only one connection lights a control, as with any light.
- **Several**: any number of metronomes can follow the clock. One with no
  clock connected is silent, and `trama status` warns about it.

### The mixer

A `mixer` module mixes channels into a stereo main output, as a small desk
does. Each channel is mono or stereo and has a level, a pan and a mute; the
main output has a level and a mute of its own.

```sh
trama add mixer mix --channels mono,mono,stereo
trama connect audio-in.1 mix.in_1
trama connect bass.out mix.in_2
trama connect drums.out_left mix.in_3_left
trama connect drums.out_right mix.in_3_right
trama connect mix.out_left audio-out.1
trama connect mix.out_right audio-out.2
trama set mix.level_1 -6         # decibels
trama set mix.pan_2 -30          # -100 is all left, 100 all right
trama press mix.mute_3           # muted; pressed again, it plays
trama set mix.level -3           # the main output
```

- **Channels**: 1 to 16, each mono or stereo; four mono ones unless
  `--channels` says otherwise. A mono channel's input is `in_1`, a stereo
  one's `in_3_left` and `in_3_right`, and cables that reach one are summed.
  Each has `level_1`, `pan_1` and `mute_1`, and the main output `level` and
  `mute`.
- **Levels**: in decibels, as a gain's: 0 leaves a channel as it comes, and
  a knob or a fader covers -60 to +6 dB. The bottom of a fader is -60 dB,
  not silence: the mute is for silence. Every change glides over 10 ms, so
  nothing clicks.
- **Pan**: from -100 (all left) to 100 (all right), 0 in the middle, where a
  stick at rest leaves it. A mono channel pans with a -3 dB law: centred, it
  reaches each side 3 dB down, and it sounds as loud wherever it is panned.
  A stereo channel's pan is a balance: centred, both sides pass whole;
  turned right, its left side goes down, to silence at 100, and the other
  way round.
- **Order**: each channel goes through its level, its pan and its mute; the
  channels are summed, and the sum goes through the main level and mute.
- **Lights**: every mute is red while muted and dim otherwise.
- **Groups**: the main output of one mixer can reach a stereo channel of
  another, whose level and mute then turn the whole group up, down or off.
  A mixer has no sends and no solo.
- **Stopping**: when Trama stops, the main output mutes, as a gain does.

### Recording

A `recorder` module records what passes through it: what reaches its input
comes out of its output as it came, and it writes takes into the project's
`recordings/` folder. Between a synth and the sound card's output it
records the synth; between everything and the output, the set as it is
heard. An output can also go to a recorder besides where else it goes,
which then records it without being in the way.

```sh
trama add recorder mix                  # stereo; --channels 1 for mono
trama connect bass.out mix.in_left
trama connect bass.out mix.in_right
trama connect mix.out_left audio-out.1
trama connect mix.out_right audio-out.2
trama add recorder voice --channels 1
trama connect audio-in.1 voice.in       # on the side
trama press mix.record                  # a take starts; pressed again, it ends
trama press mix.pause                   # it pauses; pressed again, it resumes
trama press mix.keep                    # the last five minutes it heard, as a take
```

- **Takes**: each take is a folder, `recordings/mix/2026-12-02-21-30-05/`,
  named after the moment its sound starts. It holds `mix.wav`, of 32-bit
  floats; `controls.jsonl`, a line for each control that reached a module
  during the take, as `POST /api/control` takes it, with the frame of the
  take it took effect on; and the project as it was when the take started,
  `trama.yaml` and `gear.yaml`. A paused take leaves out what the recorder
  heard meanwhile, and every cut fades over 10 ms. The file is brought up
  to date every second, so a crash leaves one that plays.
- **Keeping**: a recorder holds the last `--capture` seconds it heard in
  memory (300 unless it says otherwise, 0 for none), taken when it is
  added: five minutes of stereo at 48 kHz take about 115 MB. `keep` writes
  them as a take, whether a take is under way or not.
- **Together**: a control connected to the `record` of two recorders starts
  them on the same sample, so their takes line up in an audio editor.
- **Lights**: `record` is red while it records and flashes while paused,
  `pause` is yellow while paused, and both are dim otherwise; `keep` is dim
  while the recorder captures.
- **In the project**: takes are written at once, whatever autosave says.
  Saving the scratch project as a project moves its takes there, and saving
  a project in another folder copies them. Leaving the scratch project with
  takes asks first, and discarding it removes them.

Recording a sound card's input on macOS needs the permission to use the
microphone that playing it needs (see "Playing the sound card's inputs").

### The example projects

`examples/` holds three projects to open on purpose; nothing opens them by
default. They do not save themselves, so playing them changes nothing in
the repository: `trama save ~/music/my-song` keeps a copy, and `trama
autosave on` lets the copy save itself.

```sh
cargo run -- load examples/sequencer
```

#### Playing the step sequencer

`examples/sequencer` plays a synth from a Launchpad X and a gamepad, in C2
minor, sixteenth notes, at 120 BPM. Its synth is a virtual
MIDI port Trama creates, "trama synth", for a synth or another program to
connect to; to play a synth with a MIDI input instead, name its port (part
of the name `trama doctor` shows):

```sh
trama replace synth "My Synth"
```

Its grid and gamepad are used when they are connected, and connect by
themselves when they are plugged in later. To play in another key, change
`root`, `scale` or `rate` in a copy's `trama.yaml` and open it again; a
synth that listens on another channel takes `trama channel synth 2`; the tempo changes as it plays, with the
grid's arrows, the gamepad or `trama set clock.tempo 100`.

Controls:

- **Grid, top four rows**: the looper's clips, a column per track and a
  row per scene. A press on an empty clip records, on the clip recording
  plays it, on the clip playing stops it; another clip of a track takes its
  place on the next bar. A clip waiting for the bar flashes the color it
  is about to have: red to record, green to play, yellow to stop. The
  buttons beside these rows play a whole scene, and stop the tracks that
  have nothing in it.
- **Grid, bottom four rows**: the sequencer, each column a step, each row a
  scale degree (root at the bottom). The buttons beside them, from the
  bottom: play/stop; delete (hold it and press a clip); clear the pattern.
  Up/down: octave. Left/right: tempo.
- **Gamepad**: A plays/stops, the left stick bends pitch, the right trigger
  is the modulation wheel, the D-pad does octave and tempo.

#### Looping

The looper's tracks are stereo: each records inputs 1 and 2 of the
system's default input and plays to outputs 1 and 2. Loops follow the main
clock, connected to the looper's `clock` input: a press on an empty clip
records from the next bar, another press
ends the recording at the end of a bar and plays it, and a press on a clip
that plays stops it on the next bar. A loop lasts whole bars and follows
the tempo like tape: faster is also higher. A looper added with `trama add
looper <name> --free` keeps free loops instead: they start and stop at
once, last as long as they were recorded, and ignore the tempo, so loops of
different lengths drift against each other.

The loops live in memory, five minutes of recording for each looper, about
115 MB in stereo. When it is full, a recording keeps what fits, in whole
bars on the clock.

What reaches the input arrives a little late: the time to be heard, then
to come back through the input. Trama measures that round trip and records
every loop that much later, so it lines up with what was heard, and the
server's log says how long it is. If loops still sound early or late, the
server's `--latency-trim` adds or takes away milliseconds.

#### Playing Trama's synth

`examples/synth` needs no gear but the sound card: a 16-step sequencer,
`bassline`, plays a bass line in C2 minor on the synth `bass`, made from
the `bass` preset, through both sides of the system's default output.

```sh
cargo run -- load examples/synth
trama press clock.play
trama set bass.cutoff 600
trama preset use lead bass
```

#### Playing the sound card's inputs

`examples/monitor` plays inputs 1 and 2 of the system's default input
through a mixer, `mix`, a mono channel each, centred, to outputs 1 and 2
(see "The mixer"). Monitoring starts muted, because a microphone next to
speakers howls; unmute an input and set its level, in decibels:

```sh
cargo run -- load examples/monitor
trama press mix.mute_1
trama set mix.level_1 -6
```

Trama opens every channel an input has, but on PipeWire the default input
always has two: to reach the others, name the device as `trama doctor`
lists it (`trama replace audio-in "My Interface"`), and connect them to a
mixer with a channel for each, such as `trama add mixer desk --channels
mono,mono,mono,mono`.

Any input plays through any output. Each device keeps time with a clock
of its own, and two clocks drift apart by a few samples a second, so an
input on another clock than the output is resampled to it:

- **Linux with PipeWire**: every input and output run on one clock, and
  nothing is resampled.
- **Linux without PipeWire, and macOS**: the input of the output device
  itself shares its clock. Any other input, such as the built-in
  microphone with headphones, is resampled, and `trama status` says so. It
  keeps the sample rate its device runs at, so an input at 44.1 kHz plays
  through an output at 48 kHz.

macOS also asks whether the terminal may use the microphone; until it may,
the input is silent, and the server's log says so.

Between input and output there is a delay of a few blocks, and about one
more when the input is resampled. At 48 kHz a block of 256 frames, the
default, lasts 5.3 ms and one of 1024 frames 21 ms. The block size is a
setting of the computer, from 64 to 1024 frames, which the page's Settings
change; smaller blocks shorten the delay and cost more CPU, and the
server's `--block-size` takes their place for as long as it runs. A sound
card that will not open with the blocks asked for opens with the system's
choice, and the status warns. Once the measure has settled, which takes
fifty blocks, the log says how long the round trip from output to input
is, and it reports underruns and overruns (input that came too late or too
early) as they happen.

### Without hardware

On Linux and macOS, a pretend Launchpad can stand in for the real one, and
listen to what the example sequencer's synth gets:

```sh
cargo run -p trama-io --example fake_gear
```

Then, in another terminal, start the server, and in a third open the
example:

```sh
cargo run --release
```

```sh
cargo run -- load examples/sequencer
```

It plays a short pattern and reports what the synth received and how steady
the MIDI clock was.

## Documentation

- [Architecture](docs/architecture.md): how Trama is put together.
- [Decisions](docs/decisions.md): why it is built this way.
- [Contributing](CONTRIBUTING.md): building, testing and the project's
  conventions.
- Plans and ideas live in [GitHub issues](https://github.com/Antiloope/trama/issues).

## License

Trama is free software, licensed under the GNU General Public License,
version 3 or (at your option) any later version. See [LICENSE](LICENSE).

The typefaces of its design system, DM Sans, DM Mono and Carlito, are
bundled under the SIL Open Font License 1.1; their licences are in
`crates/trama/src/page/design/fonts`.
