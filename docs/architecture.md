# Trama architecture

How Trama is put together: its layers, the messages between them, time,
threads and crates. The reasons behind the main choices are in
[decisions.md](decisions.md); how to build and test is in
[CONTRIBUTING.md](../CONTRIBUTING.md).

## The big picture

Trama connects instruments and controllers and plays them together, in time
with the sound card. Inside, it is a **patch**: devices, modules that each
do one job (a clock, a step sequencer, a metronome, a gain, a mixer, a
looper, a keyboard, a synth, a sampler, a recorder), and connections between them. The example sequencer project in `examples/` is one: an
8-step sequencer and a looper that share a grid controller, a gamepad that
adds pitch bend and modulation, and a synth with a MIDI input that plays
the notes and follows Trama's MIDI clock. Whatever reaches the sound card's
inputs, a synth's audio or a microphone, can play through Trama to its
outputs, and the looper records it into loops. Trama also has a synth of
its own, a module like the others, which plays the notes sequencers and
keyboards send it, a sampler, which plays sound files from its pads and
the same notes, and a recorder, which records to disk what passes through
it.

The `trama` server holds one project open and owns it; commands in other
terminals are its clients, and see, change, save and open it through its
API (see "The server"). A project is a folder: the patch, with what was
played into each module, the devices it uses, the loops its loopers
recorded, the samples its samplers play and the takes its recorders
recorded (see "Projects").

Trama does three jobs, and each job is a layer:

| Layer      | Job                                                     | In one word |
|------------|---------------------------------------------------------|-------------|
| **IO**     | Talk to the outside world: devices and the sound card   | translate   |
| **Core**   | Know the patch and the modules' state; decide what happens | decide   |
| **Engine** | Keep time and place every event on an exact sample      | play        |

```
 grid controllers · MIDI controllers · gamepads · MIDI synths
        │  MIDI bytes, gamepad events            ▲  LED colors, MIDI
        ▼                                        │
 ┌────────────────────────────────────────────────────────────┐
 │ IO       adapters, one per kind of device                  │
 └────────────────────────────────────────────────────────────┘
        │ Input              ▲ Notification       ▲ MidiOut
        ▼                    │                    │ (notes and clock
 ┌──────────────────────────────────────┐         │  on exact samples)
 │ CORE     modules, connections        │         │
 └──────────────────────────────────────┘         │
        │ EngineCommand,     ▲ EngineEvent        │
        │ EnginePatch        │                    │
        ▼                    │                    │
 ┌────────────────────────────────────────────────────────────┐
 │ ENGINE   clocks, step players, audio graph with loopers,   │
 │          synths, samplers and recorders                    │
 └────────────────────────────────────────────────────────────┘
        ▲ input block                │ output block
        │                            ▼
 PipeWire or ALSA (Linux), CoreAudio (macOS) ↔ sound card
```

The sound card is Trama's clock. The piece of IO that opens it hands each
block of input to the engine and takes a block of output back; audio never
passes through the core.

Three rules hold everything together:

1. **Everything is a message.** Layers never reach into each other; they
   send the messages described below.
2. **Each piece of state has one owner.** The core owns the patch and
   the state of every module, the engine owns what is sounding right now.
   Everyone else asks.
3. **The audio thread never waits.** Nothing on it allocates, locks or
   blocks.

## Messages

The message types live in `trama-protocol`.

| Message         | Meaning                                  | Example                                     |
|-----------------|------------------------------------------|---------------------------------------------|
| `Input`         | what happened on a device                | pad (3, 4) on `pads` pressed, velocity 0.79 |
| `Command`       | what reaches an input of a module        | cell (3, 4) of the input `grid` of `sequencer` pressed |
| `EngineCommand` | exactly what the engine must do          | step 4 of `sequencer` plays F2, velocity 100 |
| `EngineEvent`   | what the engine reports back             | step 4 of `sequencer` started at sample 1 512 000 |
| `Notification`  | what changed                             | light pad (3, 4) on `pads` blue             |
| `MidiOut`       | MIDI that must land on an exact sample   | note on F2 for `synth` at sample 1 512 000  |
| `EnginePatch`   | everything the engine runs               | the main clock, the step player of `sequencer` playing the synth `bass`, `bass` → outputs 1 and 2 |

`Input` is about devices ("this pad"). `Command` is about modules ("this
cell of the sequencer's grid"). **Connections** are the bridge between the
two, and they work in both directions: they carry `Input`s to the inputs of
modules, and they carry the light outputs of modules back to controls.
That is why some `Notification`s are about a module (transport, steps,
playhead) and others are addressed to one device ("light pad (3, 4) on
`pads` blue", "send this pitch bend to `synth` now"). Adapters stay plain
translators: the Launchpad adapter knows how to light a pad, not what a lit
pad means.

Devices and modules have **names**: up to 32 lowercase letters, digits,
`-` and `_`, starting with a letter, such as `pads`, `gamepad-2` or
`sequencer`. A name is a fixed-size value, so messages that carry one
still cross to and from the audio thread without allocating. A device and
a module of a patch never share a name, and `audio-in` and `audio-out` are
the sound card's, so the text of a point (see "Writing points") can only
mean one thing.

Every device has a kind: a grid, a gamepad, a MIDI synth, a MIDI
controller. The core knows the kind of each and what it has: pads, buttons
beside rows and lights on a grid; buttons and sticks by name, without
lights, on a gamepad; a MIDI input on a synth; keys, knobs and a pitch bend
wheel, without lights, on a MIDI controller. A connection only uses what
its device has.

Adapters name controls by kind, never by model: a pad on a grid
(`Control::Pad`), the button beside a grid's row (`Control::RowButton`),
and any other control by a name (`Control::Named`): a grid's arrows (`up`,
`down`, `left`, `right`), a gamepad's buttons and sticks by their place on
the Xbox layout (`south`, `left_stick_y`). Whether a control presses or
moves is in what it sends, so a trigger that clicks sends both under one
name. A connection made for one model works with every model of that kind.
A control's name is a fixed-size name like a device's.

A MIDI controller has no adapter of its own: one adapter reads any of
them, and names its controls by what their MIDI says, on the channel they
come on. A note is a key (`Control::Key`), pressed with its velocity and
released by a note off or a note on with velocity 0; a control change is a
knob (`Control::Knob`), which moves from 0.0 to 1.0, and is pressed when it
reaches 64 and released below, so a button or a pedal that sends 127 and 0
presses; pitch bend is a bend (`Control::Bend`), from -1.0 to 1.0. Another
controller in its place keeps a connection when it sends the same note or
control number.

`MidiOut` goes from the engine straight to the synth's output, without the
core, because notes and clock must land on the beat (see "Time").

### Walk-through: pressing a pad on the Launchpad

1. The Launchpad sends three bytes over USB: `90 2D 64` (note on, note 45,
   velocity 100).
2. The Launchpad adapter knows its layout: note 45 is the pad in row 3,
   column 4, counting from 0 at the bottom-left. It produces an `Input`:
   pad (3, 4) pressed with velocity 0.79.
3. A connection goes from the Launchpad's 8 × 8 pads to the `grid` input
   of the module `sequencer`, so the `Input` reaches that input as a press
   on cell (3, 4). The sequencer's grid has a column per step and a row per
   scale degree: it puts degree 3 on step 4.
4. In C2 minor, degree 3 is F2 (MIDI 41). The sequencer sends the engine
   *step 4 of `sequencer` plays F2* and announces the new step. Another
   connection goes from the sequencer's `grid` light output back to the
   pads, so the core asks for pad (3, 4) to be lit blue. The Launchpad
   adapter turns that into `90 2D 2D` (note 45, palette color 45).
5. When the main clock reaches step 4, the sequencer's step player in the
   engine, on the audio thread, writes a note on for F2 on that step's
   exact sample, for every device its `notes` output is connected to, and
   reports that the step started.
6. The sequencer moves its playhead: column 4 turns dim and pad (3, 4)
   green. The synth output sends the note on when its sample's moment
   comes.

### Why messages

- **Each layer is tested alone.** The core is fed messages and its answers
  are checked; the engine runs without a sound card; adapters are fed bytes.
- **A new model is only an adapter.** It names its controls by kind, so
  connections made for that kind already work with it. A new kind of device
  is an adapter; the modules and the engine stay as they are.
- **No locks between layers.** Threads share messages, not data.

## State: who owns what

| Owner         | What it owns                                                                             |
|---------------|------------------------------------------------------------------------------------------|
| Core          | The patch: the devices it knows, the modules and the connections. Each module's state: a clock's tempo, transport and the sixteenth note of its bar; a sequencer's pattern, octave, playhead, last pitch bend and modulation; a gain's level; a mixer's levels, pans and mutes; which of a looper's clips hold a recording, and what each of its tracks does and waits to do; the notes a keyboard holds; a synth's settings; a sampler's settings and the part of a sample each pad holds; a recorder's settings, and what its take does; a metronome's accent and whether its light is flashing. What each control shows |
| Engine        | The patch it runs: each clock's position, each step player's copy of its pattern and the note it is holding, the master clock, the audio graph and the level of each gain and of each mixer's channels and main output, each looper's memory with its loops, and what its tracks play, record and wait for, each synth's voices and the notes waiting for them, each sampler's samples, its voices and the notes waiting for them, each recorder's tape, each metronome's click and the beat it was on |
| IO adapters   | Their connections to the outside; the synth outputs also keep the MIDI waiting to be sent |

The core is the single source of truth for the patch and for every
module's state. Anything that wants to change a module sends a `Command`
to one of its inputs.

## Modules and connections

A **module** does one job. Its definition lists its inputs and outputs,
called ports, each with a name, a kind and whether it takes more than one
connection:

| Kind      | What travels                                             |
|-----------|----------------------------------------------------------|
| audio     | one channel of audio                                     |
| control   | presses, releases and moving values from controls        |
| notes     | notes and live controls such as pitch bend, as MIDI      |
| lights    | how controls are lit                                     |
| clock     | a tempo to follow; to a device, MIDI clock               |

A control input or a light output can be shaped like a grid, rows ×
columns, such as a sequencer's pattern. A control input can also be shaped
like a keyboard: a key for each MIDI note, 0 to 127.

A control input that takes values, such as a clock's `tempo` or a synth's
`cutoff`, takes them in a unit of its own, and declares a **span**: what a
control's whole travel covers when its connection has no map of its own,
along a straight line or an exponential curve. A knob turns `tempo` from
60 to 180 BPM, and `cutoff` from 20 Hz to 20 kHz, an octave for each equal
turn. A knob, a fader and a trigger travel from 0.0 to 1.0; a pitch bend
wheel and a stick's axis from -1.0 to 1.0, so a stick at rest is the
middle of the span. What a command or the API sets is in the input's own
unit and needs no span.

A module has two halves. Its **core half** keeps its state and decides:
it receives what reaches its inputs, says how its light outputs light a
control when asked, and sends what it produces to its outputs by name. It
never knows what it is connected to. When the module keeps time or makes
sound it also has an **engine half**, which runs on the audio thread: a
clock, a step player, or a node of the audio graph.

Trama's modules:

| Module         | Inputs                                                | Outputs                         | Engine half |
|----------------|-------------------------------------------------------|---------------------------------|-------------|
| clock          | `play`, `tempo_up`, `tempo_down`, `tempo` (BPM)       | `clock`; lights of `play`, `tempo_up`, `tempo_down` | a clock |
| step sequencer | `grid` (rows × steps), `clear`, `octave_up`, `octave_down`, `pitch_bend`, `modulation`, `clock` | `notes`; lights of `grid`, `clear`, `octave_up`, `octave_down` | a step player |
| metronome      | `clock`                                               | `out` (audio); light of `beat`  | a metronome node |
| gain           | `in` (audio), `level` (dB), `mute`                    | `out` (audio); light of `mute`  | a gain node |
| mixer          | per channel: audio `in_1`, or `in_1_left` and `in_1_right`; `level_1` (dB), `pan_1`, `mute_1`; and `level` (dB), `mute` | `out_left`, `out_right` (audio); lights of `mute_1`… and `mute` | a mixer node |
| looper         | `clips` (scenes × tracks), `scenes` (a column), `stop` (a row), `delete`, `clock`; audio `in_1`, `in_2`… per track and channel | audio `out_1`, `out_2`… per track and channel; lights of `clips`, `scenes`, `stop`, `delete` | a looper node |
| keyboard       | `keys` (a keyboard), `pads` (16 × 16), `pitch_bend`, `modulation`, `sustain` | `notes`; lights of `pads` | none        |
| synth          | `notes`; one control input per setting: `osc1`, `osc2`, `detune`, `mix`, `pulse_width`, `noise`, `filter`, `cutoff`, `resonance`, `filter_env`, `filter_attack`, `filter_decay`, `filter_sustain`, `filter_release`, `attack`, `decay`, `sustain`, `release`, `lfo_rate`, `lfo_filter`, `vibrato`, `level` | `out` (audio) | a synth node |
| sampler        | `pads` (rows × columns), `notes`, `level` (dB)        | `out_left`, `out_right` (audio); lights of `pads` | a sampler node |
| recorder       | `in`, or `in_left` and `in_right` (audio); `record`, `pause`, `keep` | `out`, or `out_left` and `out_right` (audio); lights of `record`, `pause`, `keep` | a recorder node |

A sequencer has settings: steps (1 to 64), rows, root, scale and rate.
Any number of sequencers can play at once, each to its own devices. A
sequencer and a keyboard make their notes on channel 1; a synth device
hears them on the channel it listens on (see "Devices").

A metronome follows a clock, like a sequencer, and makes the clock heard
and seen: it clicks on every beat of the clock connected to its `clock`
input, out of `out`, and its `beat` light flashes with the click. Its one
setting is whether it accents: the first beat of each bar is then higher and
louder, and its light is green where the others are white. It is dim
between beats. A metronome with no clock connected is silent, and any
number of them can follow the clock. Its volume is a gain's, downstream.

A mixer sums channels into a stereo main output, as a small desk does. Its
settings are its channels, 1 to 16, each mono or stereo. Each channel has a
level in decibels, which a control's travel covers from -60 to +6 dB, a pan
from -100 (all left) to 100 (all right), and a mute that a press turns on
and off; the main output has a level and a mute. A mono channel pans with a
-3 dB law, so it sounds as loud wherever it is panned; a stereo channel's
pan is a balance, which lowers the side it turns away from. Each channel
goes through its level, its pan and its mute, the channels are summed, and
the sum goes through the main level and mute. The core turns each channel
into two linear factors, one to each side of the main output, and the
engine only multiplies. Its mutes light red while muted and dim otherwise.
Stopping Trama mutes its main output.

A keyboard plays the keys that reach it the moment they are pressed and
released: nothing waits for the beat, so it has no
engine half. A zone of pads plays it too, through `pads`: its bottom-left
pad plays the keyboard's `root` (C3, 48, unless set), each pad to the
right a semitone higher and each row up a fourth higher, as the strings of
a bass are tuned. Its `pads` light shows the pads that play in white, those
of the root's pitch class in purple, and the rest dimly, so the zone shows
where it is. `sustain`, held, sends the sustain pedal's control change.
When it is removed or Trama stops, it releases every note it holds.

A synth plays every note that reaches its `notes`, whatever its MIDI
channel, with as many voices as its settings give it (1 to 16). Its other
settings are its control inputs, each in its unit: a waveform or a filter
mode is a choice, counted from 0, and a press moves it to the next; a
cutoff is in Hz, a time in seconds, a level in decibels. See "The synth".

A sampler has a grid of pads, and settings: its rows and columns (128
pads at most), its root, its mode, how it plays, its voices (1 to 16) and
its level. Pad `n`, counted from 0 at the bottom-left along each row and
then up, is MIDI note `root + n`: a press on the pad plays that note, and
so does the note from a sequencer or a keyboard. In pads mode each pad
holds a part of a sample of the project, from a frame to a frame, and
plays it as it was recorded; in melodic mode the sampler holds one sample,
which every note plays at its own pitch, `root` as it was recorded. It
plays the whole part (one-shot), or while the pad or the note is held, and
the sustain pedal holds it (held). Its pads are dim when they hold a
sample and white while pressed. See "The sampler".

A looper has settings too: tracks and scenes (1 to 16 each), the channels
of every track (1, or 2 for stereo: `in_1_left`, `in_1_right`…), whether
its loops follow a clock or are free, the seconds of recording its clips
share, and what a press on the clip a track plays does: stop it, or play
it again from its start. A free looper has no `clock` input. A press on a
clip records into it when it is empty, ends the recording when it records,
plays it when it holds a recording; one with `delete` held empties it. A
press on what a track waits to do cancels it.

A recorder sends what reaches its input out of its output, as it came, and
records it: placed between modules, or between them and the sound card's
output, it records what passes there, and an output connected to it
besides where else it goes is recorded without the recorder being in the
way. Its settings are its channels, 1 or 2, and the seconds it holds for
`keep`. A press on `record` starts a take and the next ends it, a press on
`pause` pauses and resumes it, and a press on `keep` keeps the last
seconds it heard as a take of their own. See "Recording".

Every project has one **main clock**, the module `clock`, and it cannot be
removed. A module that follows a tempo, a step sequencer or a looper on a
clock, follows the clock connected to its `clock` input, and plays only
while one is: nothing is connected by default, and the status warns about
a module without one. MIDI clock to a synth is a connection from a clock's
`clock` output to that synth.

A **connection** goes from what produces to what receives:

| From                                       | To                                              |
|--------------------------------------------|-------------------------------------------------|
| a control of a device, a zone of a grid's pads, the buttons beside some of its rows, or a range of a MIDI controller's keys | a control input of a module |
| a light output of a module                 | a control, a zone of pads, or buttons beside rows |
| a notes or clock output                    | a device's MIDI input                           |
| a notes output                             | a module's notes input, such as a synth's or a sampler's |
| a channel of the sound card's input, or an audio output | an audio input, or a channel of the sound card's output |
| a clock output                             | a clock input                                   |

- A **zone** is a rectangle of a grid's pads. It meets a grid-shaped input
  or output with its bottom-left pad on cell (0, 0), so one grid can be
  split between several modules: the bottom four rows for one sequencer,
  the top four for another. The buttons beside consecutive rows meet an
  input or output shaped like a column the same way, the lowest on cell
  (0, 0), as a looper's scene buttons do.
- A **range of keys** of a MIDI controller, on one channel, meets an input
  shaped like a keyboard key by key, each on the cell of its own note, so
  two keyboard modules on two ranges split a keyboard in two. It meets an
  input of one row or one column like buttons beside rows, its lowest key
  on cell (0, 0), and no other grid, since keys are in a line.
- A connection to a control input can **transform** moving values: from
  one range to another, along a straight line or an exponential curve. A
  knob's 0.0 to 1.0 becomes 40 to 80 BPM; a stick's -1.0 to 1.0, turned
  upside down, becomes 1.0 to -1.0. Without a transform, the control's
  travel covers the input's span.
- A control may feed any number of inputs, but **only one connection
  lights it**, so a button shows exactly one thing. A device without
  lights, such as a gamepad or a MIDI controller, is never lit.
- Connecting again what is connected already changes its transform, in one
  step, so what it carries never stops on the way.
- An input that takes one connection refuses a second, and audio that
  would go round in a circle is refused.
- Disconnecting what plays a synth lets go of every note it plays, since
  no note off would reach it any more.

The core checks every connection when it is made and refuses those that
cannot work, saying why.

A press and the light of the same control are two connections, one each
way. `trama connect` from controls to a control input also connects the
module's light output of the same name back to them, when it has one and
the controls have lights, so a grid lights up with what it plays. When
another connection lights those controls already, it keeps them, and only
the presses connect: a pad taken out of its zone to another input stays lit
by its zone. `--no-lights` connects only the presses.

`trama connect --learn <input>` waits for a control of a device of the
project to move, and connects it as `trama connect` would. A press counts,
a stick, trigger or pitch bend wheel moved halfway from rest, and a knob as
soon as it turns: it has no rest, and sends nothing unless it is turned.
An input shaped like a grid takes a zone, so it waits for two pads at
opposite corners, two buttons beside rows, or the first and last keys of a
range. An input shaped like a keyboard takes a key, and connects every key
of its channel. What is pressed while learning never reaches the patch,
its release included; after 30 seconds without a move, nothing is
connected, and a client that cuts its request stops the waiting.

### Writing points

Commands, project files and what Trama prints write the ends of
connections the same way (`trama_core::text`):

| Text                         | What it is                                        |
|------------------------------|---------------------------------------------------|
| `controller.south`           | a control of a device, by name                    |
| `controller.pad:4,5`         | the pad in row 4, column 5                        |
| `controller.pads:1-4,1-8`    | a zone: the pads of rows 1 to 4, columns 1 to 8   |
| `controller.row_button:5`    | the button beside row 5                           |
| `controller.row_buttons:5-8` | the buttons beside rows 5 to 8                    |
| `keys.key:1,60`              | key 60 on MIDI channel 1                          |
| `keys.keys:1,36-59`          | keys 36 to 59 on channel 1; `keys.keys:1` is every key |
| `keys.knob:1,74`             | control change 74 on channel 1                    |
| `keys.bend:1`                | the pitch bend wheel on channel 1                 |
| `synth.midi`                 | a device's MIDI input                             |
| `audio-in.1`, `audio-out.2`  | channels of the sound card                        |
| `seq.grid`                   | an input or an output of a module                 |

Everything a person types or reads counts from 1, from the bottom-left:
rows, columns, channels, and in project files and the API also steps,
scale degrees, scenes and tracks. Inside, `Point`s and cells count from 0.
MIDI notes and control numbers are the one exception: they are MIDI's own,
0 to 127, as every manual and every controller prints them, and as a
sequencer's `root` is written; a MIDI channel still counts from 1.
A connection is `from -> to`, and a transform's map `0..1:60..180`, the
range the control sends and the range the input takes. Nothing in it is
special to a shell, so it is typed without quotes.

### The engine patch

When modules or connections change, the core describes everything the
engine must run as an `EnginePatch`: the audio graph, the clocks with the
devices that get their MIDI clock, and the step players with their
pattern, channel, devices and the synth nodes they play; a sequencer with
no clock connected has none. Each clock and step player is named after
its module. The patch carries the modules' state, such as the patterns,
so it is complete on its own.

The engine prepares the patch off the audio thread and swaps it in, the
way "The audio graph" describes, so modules and connections change while
Trama plays:

- a clock in both patches keeps its place in the bar;
- a step player in both keeps holding its note, if it still sends to the
  same devices and synths on the same channel; otherwise the note is
  released where it was sent;
- a device that stops getting a playing clock gets a stop;
- a looper in both keeps its memory and its loops (see "Loops");
- a synth in both, by node id, keeps its voices, and every setting glides
  from where it was to where it goes;
- a sampler in both, by node id, keeps its samples and its voices;
- a recorder in both, by node id, keeps its tape, so a take goes on;
- a metronome in both, by node id, keeps its click and the beat it was on,
  so a swap neither repeats nor loses a beat.

## The audio graph

The engine runs an audio graph, part of the engine patch: nodes with
jacks, and cables between them, like a patchbay. A `GraphDescription` lists
them:

- **nodes**: one channel of the sound card's input (`AudioInput`), one
  channel of its output (`AudioOutput`), a gain (`Gain`), a mixer
  (`Mixer`), with an input jack per mono channel, two per stereo one, and
  two output jacks, left and right, a looper
  (`Looper`), whose jacks are its tracks' channels, a synth (`Synth`), with
  one output jack, a sampler (`Sampler`), with two, left and right, a
  recorder (`Recorder`), with an input and an output jack per channel, a
  metronome (`Metronome`), with one output jack and the clock it follows;
- **cables**: from an output jack of a node to an input jack of another.
  Every cable carries one channel, so stereo is two cables. An output jack
  can feed any number of cables, cables that reach the same input jack are
  summed, and cables never form a loop.

The core writes it from the audio connections: each gain module is a gain
node, each mixer a mixer node, each looper a looper node, each synth a synth node, each sampler a
sampler node, each recorder a recorder node, each metronome a metronome
node, and each channel of the sound
card in use an input or output node.
The description is plain data and knows nothing about who wrote it. The
engine's controller checks it and **prepares** it off the audio thread:
it works out the order to run the nodes in (every node after the ones it
listens to) and allocates a buffer for every output jack. Running a
prepared graph never allocates. Blocks longer than 1024 frames run in
pieces, so the buffers have a fixed size.

A channel the sound card does not have is silent, and a sample that is
not a number never reaches the card.

**Swap, don't build.** The controller sends a prepared patch, graph
included, through the same queue as the commands, so the processor takes
it in order: a command sent after a patch reaches that patch. The
processor swaps patches at the start of a block and hands the old one back
through another queue, to be freed on the controller's thread. It only
swaps when that queue has room, and the controller never has more patches
on their way than the queue holds.

**Gains glide.** `SetGain` and `SetMuted` address a gain node by its id,
and the level glides to its new value over 10 ms, whatever the block
size, so changes do not click. A gain that is in both the old graph and
the new one keeps the level it was at and glides to its new one. A mixer
glides the same way: `SetMixerChannel` sets the factors that take one of
its channels to each side of its main output, and `SetMixerMain` the main
output's.

## Loops

A looper is a node of the audio graph with a track per column of its clip
grid. Each track records what reaches its input jacks into one of its
clips, and plays one clip at a time to its output jacks. The core says
what a track does next (`QueueTrack`: record a clip, play one, stop), and
the engine picks the sample it happens on and reports it
(`EngineEvent::Track`), with the clips that gain or lose a recording
(`EngineEvent::Clip`).

- **On a clock**, a looper acts on the clock's bars: what a track is asked
  to do waits for the first sample of the next bar, and a recording lasts
  whole bars. A clip plays at the speed that fits its bars into the
  clock's tempo, like tape, so a faster tempo is also higher. The engine
  works out the place in the clip from the clock's place in the bar, so a
  loop never drifts from the clock. At another speed than it was recorded
  at, a clip is interpolated between its samples, along a cubic (Hermite)
  curve. When the clock stops, the looper's tracks stop; a recording keeps
  its whole bars. Without a clock connected to its `clock` input, its
  tracks stay stopped, as with a clock that is stopped, and what they are
  asked to do waits for one; its loops stay in its memory.
- **Free**, a looper acts at the start of the next block and plays its
  clips at the speed they were recorded at, so loops of different lengths
  drift against each other.
- A clip fades in and out over 3 ms when it starts and stops, and its last
  10 ms are crossfaded with the 10 ms that came before its first sample, so
  its end leads into its start without a click.

### Walk-through: recording a loop

1. A press on pad (5, 2) reaches the looper as a press on cell (1, 2) of
   `clips`: scene 1 of track 2. The clip is empty, so the looper asks the
   engine to record it, and lights the pad flashing red.
2. On the first sample of the next bar, the engine starts the recording and
   reports it. The pad turns solid red.
3. Another press asks the engine to play the clip. On the first sample of
   the bar after that, the engine ends the recording, which lasts whole
   bars, and plays it from its start. The pad turns green.

### Memory

Recording must never allocate, so a looper's memory is allocated when it
joins the patch, off the audio thread: chunks of 4096 frames for the
seconds its settings give, written to once so the system has provided
every page before the audio thread needs it. A clip takes chunks as it
records and gives them back when it is emptied. A recording that finds no
chunk left keeps what fits, in whole bars on a clock, and plays it.

The engine's controller remembers the loopers of the last patch it sent.
In the next patch, a looper with the same node id and the same shape gets
no memory of its own, and the swap moves the running looper's memory,
loops and all, into it. The loops are the one piece of a module's state
that only the engine has: they are audio, and they never cross to the
core.

### Loops in and out of the engine

A project saves its loops (see "Projects"), so they leave the engine and
come back to it without crossing the core:

- **Out**: the controller asks for a copy of a clip, as long as the
  engine last told (`EngineEvent::Clip` carries a clip's frames and bars),
  and allocates it. The processor fills it at most 65 536 frames a block,
  once nothing writes into that clip, and hands it back through another
  queue. A clip emptied or recorded again first comes back as changed.
- **In**: `set_patch_with_clips` prepares a patch whose loopers all get
  memory of their own, nothing carried over, and puts the clips in it
  before the swap. A clip at another sample rate is converted, along the
  curve the looper plays clips at another speed with; one that does not
  fit is given back.

### Latency

A sound played along with what the speakers play reaches the engine
later: the time the output takes to be heard, the time the input takes to
arrive, and the cushion between them. The sound card adapter adds up what
the system reports for each and what waits in the cushion. It measures once
the cushion has filled, takes the mean of the first fifty blocks, which are
taken before the system has settled, and reports it from then on, smoothed
over as many blocks. The server hands that round trip to the engine
(`SetLatency`), plus its `--latency-trim`, and logs it once. A looper starts
and ends every recording that much later than the bar, so the loop holds
what was played on the beat.

## The synth

A synth module's engine half is a node of the audio graph, made of the
building blocks in `trama-dsp`. Each voice mixes two oscillators (a sine,
a triangle, a saw or a pulse) and white noise, sends them through a
state-variable filter (low-pass, high-pass or band-pass, with resonance)
whose cutoff an envelope of its own opens, and shapes them with a loudness
envelope. One LFO for the whole synth moves every voice's cutoff, and its
pitch as far as the modulation wheel says (vibrato). The pitch bend wheel
bends ±2 semitones, and the sustain pedal holds the notes let go while it
is down.

- **Notes on their sample.** A step player plays its notes on the synths
  its sequencer is connected to on the same sample as on devices: the
  engine queues each note in the synth, which renders up to it, plays it,
  and goes on. Notes played live, from a keyboard, and the wheels and
  pedal, reach a synth as `EngineCommand::PlayMidi`, at the start of the
  next block.
- **Voices.** A synth has the voices its settings give it, made when it is
  prepared. A note takes the voice that already plays it, else a silent
  one, else the one let go longest ago, else the one pressed longest ago;
  a voice taken from a note goes on from where it was, so it does not
  click. `trama_dsp::Voices` decides, and knows nothing about sound.
- **Settings glide.** `EngineCommand::SetSynth` changes a setting, and
  every number glides to its new value over 10 ms, like a gain; a choice,
  such as a waveform, changes at once.
- **The same everywhere.** The building blocks compute with arithmetic
  alone, and their own polynomials for sines and powers of two, so a synth
  sounds the same, sample for sample, on every computer and at every block
  size. Oscillators smooth their jumps and corners (PolyBLEP), so high
  notes do not fold back out of tune.

The engine's tests render the synth to WAV files in `target/renders/`, and
compare two renders with recordings in `crates/trama-engine/tests/snapshots`
(see CONTRIBUTING.md).

### Presets

A preset keeps a module's settings, and what was played into it, to use in
another module or another project: a YAML file that starts with `version:
1` and goes on as the module's entry in `trama.yaml`, without the
recordings a looper holds. Trama has its own (`bass`, `lead` and `pad`,
synths); the user's are in `presets/` in the user data folder, named like
modules, and one of the user's comes before Trama's of the same name. The
API reads and writes them on its own thread, so the project's never waits
for them.

A preset is copied into the module: the project keeps the settings, never
the preset's name. A module is added from a preset with the preset's
entry, which `POST /api/add` takes as any other; a synth, a gain and a
keyboard also take one while they play (`POST /api/use-preset`): a synth
glides to the new sound and keeps its notes, a gain glides to its level,
and a keyboard lets go of its notes first. The other kinds change what they
are, their grid or their memory, with their settings, so they take a
preset only when they are added.

## The sampler

A sampler module's engine half is a node of the audio graph. Notes reach
it as they reach a synth: a step player's on their sample, live ones at the
start of the next block. In pads mode a note plays its pad's part of a
sample frame by frame, as it was recorded; in melodic mode it plays the one
sample at its pitch, reading between frames along a cubic (Hermite) curve,
and the pitch bend wheel bends it ±2 semitones. A mono sample plays on both
jacks.

- **Voices.** A sampler has twice the voices its settings give it, made
  when it is prepared, so voices fading out leave room for those that play.
  A pad played again starts over, and what it played fades out; when every
  voice plays, the one started longest ago fades out for the new one.
- **No clicks.** A voice fades in over 1 ms, so a part that starts in the
  middle of a sound does not click, out over the last 3 ms of its part, and
  over 10 ms when a held note is let go. Its level glides like a gain's.
- **Samples apart from the patch.** The patch is plain data, and samples
  are megabytes of audio, so they reach the engine apart: the controller
  hands the processor a table of pads (`EngineController::set_pads`), each
  a part of a `Sample` at the engine's sample rate, through the queue the
  patches go through, so it reaches the patch sent before it. The processor
  swaps it for the table the sampler had and hands that back, as it hands
  back patches; a swapped patch moves the table to the sampler with the
  same node id.
- **Never freed on the audio thread.** Samples are shared (`Arc`): the
  pads that use one file share it, and every voice keeps the sample it
  plays, so a pad given another sample lets what it played ring on. The
  controller keeps a reference to every sample it handed over, and lets it
  go only once nothing else holds it, so the last reference never goes on
  the audio thread.

The server reads the files (see "Projects"): the reader's threads decode a
sample the first time a pad holds it and convert it to the engine's sample
rate with rubato's sinc resampler, and the project thread gives each
sampler its pads whenever what they hold, or the patch, changes.

## The metronome

A metronome module's engine half is a node of the audio graph that follows
a clock, as a looper does. It never waits for the clock to tell it a pulse
has come: every block it takes where its clock is (the pulses since it
started, with the fraction under way, and how many pulses a sample is) and
finds the samples where a beat of 24 pulses begins. The click starts on
that sample.

- **The click** is a sine of 1000 Hz that dies away in about a tenth of a
  second, starting at zero so it never pops. An accented first beat is
  1500 Hz and louder. It is made of `trama-dsp`'s oscillator and
  arithmetic, so it sounds the same everywhere, at any block size.
- **No beat is repeated or lost.** The node remembers the last beat it
  clicked on. A clock that went back to its start, stopped and played
  again, begins a new count; a stopped clock makes the node silent.
- **The light.** At each beat the node reports `EngineEvent::Beat`, with
  whether it is the first of a bar, and 80 ms later `EngineEvent::BeatEnded`;
  the core's half of the module turns the first into a lit `beat` light
  and the second, or a stopped clock, into a dim one. Reports reach the
  core when the project thread reads them, so the light follows the click
  by a few milliseconds and, on a device, by what the device adds; it
  shows the beat, and the click keeps the time.

## Recording

A recorder module's engine half is a node of the audio graph that sends
each of its input jacks out of the output jack of the same number, and
copies every sample it hears to its **tape**: a lock-free queue of pieces
of a few milliseconds, each stamped with the sample of the master clock it
starts on. The tape is made, and its memory written to once, when the
recorder joins the patch, off the audio thread; the controller hands out
its reading end (`EngineController::take_tapes`), and a recorder in the
next patch keeps it, so a take goes on while the patch changes.

The recorder copies every sample, whatever its takes do: takes are the
reader's. The engine marks the tape where `EngineCommand::Take` starts,
pauses, resumes or stops a take, or keeps what was heard, and reports it
(`EngineEvent::Take`) so the core shows it. A mark comes before the piece
that holds its sample, so the reader cuts on the exact sample.

```
 recorder node ──▶ tape: pieces and marks ──▶ recordings' thread ──▶ recordings/
 (audio thread)                                      ▲
                     project thread: what each control mark stands for
```

- **Controls in the log.** While the patch has a recorder, every control
  that reaches a module, from a device or `POST /api/control`, goes to the
  recordings' thread as `POST /api/control` takes it, with an id. Then the
  engine commands it brought about go to the engine with
  `EngineCommand::MarkTapes`, which marks every tape with that id where
  they took effect. The project sends what a mark stands for before the
  mark exists, and the recordings' thread handles each piece a round after
  reading it, so it always has it. A control that starts or keeps a take
  also brings the project's files, as they would be written then.
- **Together.** Everything one press brings about goes to the engine in
  one batch (`EngineController::send_all`), which the processor reads in
  one block: a control connected to the `record` of two recorders starts
  both on the same sample.
- **The recordings' thread** reads every tape every 10 ms and holds what
  each recorder heard, for its capture seconds and two more. It writes a
  take 10 ms behind what was heard, so a cut fades out over the 10 ms
  before it, and in over the 10 ms after; pieces lost because a tape was
  full are silence. `keep` writes the seconds before its mark as a take of
  its own. A take ends on its stop mark, or where its tape ends when its
  recorder leaves, and clients are told it is written once the marks on its
  last sample are in its log.
- **Takes on disk.** A take is a folder `recordings/<recorder>/<date and
  time>/`, named after the moment its sound starts: the recorder's WAV
  file, of 32-bit floats, written as the take goes and brought up to date
  every second, so a crash leaves one that plays; `controls.jsonl`, each
  control of the take as `POST /api/control` takes it, with its `frame`
  and `seconds` in the take, a control while paused on the frame where it
  paused; and `trama.yaml` and `gear.yaml`, the project as it was when the
  take started. When a file reaches the most a WAV header counts, after
  hours, the take goes on, without a cut, in a take of its own.

The recordings' thread also moves, copies and removes takes when the
project goes elsewhere (see "Projects"), on a thread of their own, so
reading the tapes never waits for a copy.

## Audio input

cpal opens a sound card's input and output as two streams, each with a
callback on an audio thread of its own. The input callback writes into a
lock-free ring buffer, and the output callback reads from it and hands the
engine both blocks:

```
 input stream ──▶ ring buffer (the cushion) ──▶ output stream ──▶ engine
```

Either callback may run first in a cycle, so the output waits for a
**cushion** of one block of input before it plays any, and plays silence
until then. When the input runs out (an **underrun**) the missing frames
are silent, the cushion grows by a block, up to four, and the output
waits for it to fill again. Input that finds the ring full, or that piles
up beyond the cushion while the output was not reading, is dropped (an
**overrun**). The server's log reports both, at most once a second, and an
input that has only ever been silent for three seconds, which on macOS
usually means the terminal may not use the microphone.

With PipeWire, input and output always share a clock: cpal puts both
streams in one group, and PipeWire runs them in the same cycle whatever
the devices. Elsewhere only the input of the output device itself does.
PipeWire also offers each output as an input that records what plays on
it; Trama leaves those out, so it never records itself.

The input opens with every channel the device offers and the block size
of the output it starts with. The block size is a setting of the computer
(256 frames unless it says otherwise), and smaller blocks shorten the delay
between input and output. The server asks the system for them, and if the
sound card will not open with that size it opens with the system's choice
and warns in its status. On the output's clock the input opens at the
output's sample rate, and the cushion is all there is.

### An input on a clock of its own

Two clocks drift apart, typically by around 50 parts per million: the
input arrives a few samples a second faster or slower than the output
plays it, and the cushion would fill up or run dry every few minutes. So
an input on a clock of its own goes through a resampler on its way to the
cushion (see decisions.md):

```
 input stream ──▶ resampler ──▶ cushion ──▶ output stream ──▶ engine
                      ▲                          │
                      └──────── correction ──────┘
```

- The input opens at the sample rate its device runs at, and the
  resampler (rubato's sinc resampler) converts it to the output's: 44.1
  kHz into 48 kHz, or 48 kHz into 48 kHz on another clock. The engine
  receives blocks of input at the output's rate either way.
- The output callback measures the cushion's fill and steers the ratio,
  stretching or squeezing the input by the drift, up to 0.5 %. Input
  blocks arrive at moments that slide slowly past the reads, so the fill
  it measures counts what the input has captured since its last block, as
  if input arrived sample by sample. The correction travels to the input
  callback through an atomic, like the counters.
- A slow control loop keeps that fill an input block and a quarter above
  the cushion, so the ring does not run dry just before a block arrives,
  when it holds least. It settles in about fifteen seconds and smooths out
  the jitter of callbacks, so the pitch never wobbles audibly.

The resampler and its buffers are made when the stream starts; on the
audio thread it never allocates, and its work grows only with the block.
`crates/trama-io/src/audio/clocks_apart.rs` runs both streams offline on
clocks 100 ppm apart, and from 44.1 kHz to 48 kHz, for minutes: no
underruns or overruns once settled, a sine stays a clean sine, and the
resampler never allocates.

## Time

**The sound card is the clock.** At 48 kHz with blocks of 1024 samples, it
asks for audio every 21 ms. The engine counts samples, and that count is
Trama's master clock. Each clock of the patch turns the count and its
tempo into MIDI clock pulses (24 per quarter note) while it plays, and each
step player turns the pulses of the clock it follows into steps: 6 pulses
a step for sixteenth notes, 12 for eighth notes. A clock's bars have four
beats, 96 pulses, counted from the pulse it starts on; loopers act on
them. Every 6 pulses a clock tells the core which sixteenth note of its
bar it is on, from 0, which the core passes on as the clock's playhead.
A new tempo takes effect at the start of the next block, the pulse
under way included, so a clock keeps its place in the bar.

- **Everything on the beat is decided inside the engine**, in samples: the
  MIDI clock, step starts, note ons and note offs, on devices and on
  synths, the clicks of metronomes, and when loops start, stop and record.
- **Engine commands take effect at the start of the next block.**
- **MIDI to hardware**: the engine writes time-stamped MIDI into its own
  queue, each message naming the device it is for, and the synth outputs
  in IO send it. This is the one path from the engine to IO that skips the
  core, because timing matters more than anything else there.
- **Live controls** (pitch bend, the modulation wheel) and a keyboard's
  notes do not wait for the beat: the core addresses them to the devices
  the module's `notes` output is connected to, and the synth outputs send
  them the moment they arrive; to a synth module, as an engine command
  that plays at the start of the next block.

### From samples to MIDI

A MIDI port only knows "send now", so the synth outputs turn "sample
96 000" into a moment on the computer's clock:

1. every block, the engine leaves an **anchor** in the MIDI queue: "the
   block starting at sample S was computed at instant T";
2. the synth outputs keep the last 64 anchors and, for each, the offset
   between T and S. Audio callbacks can wake up late but never early, and a
   stream starts with a burst of blocks to fill the sound card's buffer, so
   it uses the **smallest** recent offset: the callback that was most on
   time;
3. each message is sent at its sample's time plus a fixed 10 ms, so it is
   never late because the MIDI thread itself woke up a little late.

Measured against a virtual synth on Linux with PipeWire, MIDI clock pulses
come out within a fraction of a millisecond of where they belong.

## Threads

```
  ┌──────────────────────────────────────────┐
  │ audio threads (real-time)                │  engine processor on the
  │                                          │  output stream, input stream
  └──────────▲──────────────────┬────────────┘
             │  lock-free queues: fixed size, never block
  ┌──────────┴──────────────────▼────────────┐
  │ project thread                           │  core: patch, modules
  └──────────▲──────────────────┬────────────┘
             │  channels
  ┌──────────┴──────────────────▼────────────┐
  │ IO threads                               │  Launchpad input and
  │                                          │  lights, MIDI controllers,
  │                                          │  gamepads, synth MIDI outputs
  └──────────────────────────────────────────┘
```

The server also runs its API's thread, the disk's, the reader's and the
recordings' (see "The server").

The engine has two halves: the **controller**, on the core's thread, sends
`EngineCommand`s and prepared patches and reads `EngineEvent`s; the
**processor**, on the audio thread, applies the commands, swaps the
patches and computes each block. The patches it stops running go back to
the controller through their own queue. Another queue carries `MidiOut`
from the processor to the synth outputs.

### The audio thread never waits

The audio thread is like a drummer who can never miss a beat. If it is late
even once, the sound clicks and the clock stumbles. So the processor
**never**:

- allocates or frees memory;
- takes a lock (waits for another thread);
- touches files or the network;
- prints, logs, or calls anything that might do one of the above.

Everything that crosses to and from the audio thread (commands, events,
MIDI, anchors) is small, fixed-size and copied, so the queues never need
memory; that is why names are fixed-size. A patch crosses as a pointer to
memory the controller allocated, and comes back the same way, and so does
a clip being copied out. A synth's voices and the queue of notes it plays
are made with its patch, and so is a recorder's tape, where a piece that
finds it full is lost rather than waited for. `crates/trama-engine/tests/realtime.rs` runs the
processor under `assert_no_alloc`, which aborts the test if the audio path
allocates.

## Crates

Trama is a Cargo **workspace**: one repository with several packages
(*crates*) built and tested together.

```
trama/
├── Cargo.toml            the workspace: list of crates and shared settings
├── crates/
│   ├── trama-protocol/   the messages every layer speaks
│   ├── trama-dsp/        the building blocks of sound: oscillators, filters, envelopes, voices
│   ├── trama-engine/     the real-time engine (no devices, no sound card)
│   ├── trama-core/       the brain: the patch, modules, connections, scales
│   ├── trama-io/         adapters: sound card in and out, Launchpad X, MIDI controllers, synths, gamepads
│   └── trama/            the program and its server: wires everything together, reads samples, serves the web page
├── docs/                 this document, the decision log, and how to use the design system
├── examples/             example projects
└── scripts/              repository checks
```

Who may depend on whom:

```
                trama  (the program)
         ┌────────┼────────────┐
         ▼        ▼            ▼
     trama-io  trama-core  trama-engine ──▶ trama-dsp
         │        │            │
         ▼        ▼            ▼
              trama-protocol
```

- **Arrows only point down.** Nothing depends on the program, and
  `trama-protocol` depends on no other Trama crate.
- **`trama-dsp` depends on nothing at all**: its blocks are plain
  arithmetic, and know nothing about Trama's messages, modules or devices.
- **`trama-core` knows nothing about devices or audio.** It knows devices
  only by name, and is plain logic: every method takes a message or a
  change and returns the messages to send.
- **`trama-engine` knows nothing about devices or the sound card.** It is
  "audio in, audio out", so tests run it offline.
- **`trama-io` knows nothing about the core or the engine.** It translates;
  the sound card adapter takes a render function, not the engine.
- **Only `trama` knows everyone**, and its job is to connect them.
- **No crate uses `unsafe`**, enforced by the workspace lints.

Splitting into crates makes the compiler enforce these boundaries: the
engine cannot call the MIDI library by accident because it does not depend
on it.

The main outside libraries:

| Library             | Used by        | For                                           |
|---------------------|----------------|-----------------------------------------------|
| `rtrb`              | engine, io     | lock-free queues to and from the audio threads |
| `cpal`              | io             | the sound card (PipeWire, ALSA, CoreAudio)    |
| `rubato`            | io, program    | resampling an input on a clock of its own; converting samples to the engine's sample rate |
| `midir`             | io             | MIDI ports (ALSA, CoreMIDI)                   |
| `gilrs`             | io             | gamepads (evdev, IOKit)                       |
| `crossbeam-channel` | io, program    | channels between normal threads               |
| `clap`              | program        | the command line                              |
| `axum`, `tokio`     | program        | the server's API: HTTP and a WebSocket        |
| `serde`, `serde_json` | program      | the API's JSON                                |
| `serde_yaml_ng`     | program        | project files                                 |
| `hound`             | program; tests of dsp and engine | loops, takes and presets' renders as WAV files; the engine's renders and snapshots |
| `jiff`              | program        | the local date and time a take is named after |
| `symphonia`         | program        | reading samples: WAV, AIFF and FLAC files      |
| `ureq`              | program        | commands talking to the server                |

## The program

`trama` without a command runs the server (below), and the commands that
see, build, save, open and play its project, choose its devices and keep
presets and samples (`status`, `add`, `remove`, `ports`, `connect`,
`disconnect`, `connections`, `press`, `set`, `save`, `load`, `unload`,
`autosave`, `devices`, `use`, `replace`, `presets`, `preset`, `import`,
`samples`, `sample`, `chop`, `resample`) are clients of it. `trama doctor` lists the
audio outputs and inputs, with their channels, and the MIDI ports and
gamepads it finds; it needs no server.

### The server

The server holds one project open and owns it: every client sees and
changes it through the API, never directly. It starts on the scratch
project, as it was left, whose folder is `scratch/` in the user data folder
(`$XDG_DATA_HOME/trama`, by default `~/.local/share/trama`, on Linux;
`~/Library/Application Support/trama` on macOS), laid out like a project's.
The server opens the sound card and the devices the open project uses
(see "Projects"). Without a sound card it runs all the same, and its
status warns that nothing plays. How this computer runs the sound card,
whatever project is open, is not in the project. The block size is a
setting of the computer, kept in `settings.yaml` in the user data folder
(`version: 1`, then `block_size`, from 16 to 8192 frames, 256 without the
file or the setting), which the server reads when it starts and the page
changes while it runs. The same file keeps `recent`, the folders of the
last eight projects opened or saved on this computer, newest first, each
once: a project belongs to the computer that opened it, not to another
project. The API thread changes the file one request at a time, on a
blocking thread, so the project thread never waits for it. `--block-size` takes its place for as long as that
server runs, and `--latency-trim` adds milliseconds to the round trip (see
"Latency"). A file that cannot be read is reported and the defaults apply.
Another block size is another engine: the server opens what is open again
with the sound card, as it does for another sound card, and refuses with
409 when that would lose unsaved changes, unless the request says to
discard them. It keeps the setting once that has worked.

```
  ┌──────────────────────────────────────────┐
  │ audio threads (real-time)                │  engine processor
  └──────────▲──────────────────┬────────────┘
             │  lock-free queues
  ┌──────────┴──────────────────▼────────────┐   presses ┌──────────────┐
  │ project thread                           │◀──────────│ device       │
  │                                          │  lights,  │ threads      │
  │ core, engine controller, sound card      │──────────▶│ (adapters)   │
  └──────────▲──────────────────┬────────────┘  MIDI     └──────────────┘
             │                  │ files to write   ┌──────────────┐
             │                  └─────────────────▶│ disk thread  │
             │                                     └──────────────┘
             │ requests          │ changes, one queue per client
  ┌──────────┴──────────────────▼────────────┐
  │ API thread (axum on one tokio thread)    │  HTTP and WebSockets
  └──────────▲──────────────────┬────────────┘
             │  localhost        ▼
         commands, browsers, any program on this computer
```

The project thread runs the core: it waits for a press or a request, up to
1 ms while a sound card plays, handles it, then reads whatever the engine reported and how the
audio input is doing. Requests come as messages between the devices'
inputs: a status, a control for a module, a change to the patch, a device,
a save, a project to open, a new client to tell about changes. The
devices' adapters run on threads of their own and send their presses to
it. It hands the files to write to the disk
thread, the samples to import and decode to the reader's two threads, and
the recorders' tapes to the recordings' thread, so it never waits for the
disk. The API thread
turns each request into one of those messages and waits for the answer,
so requests never touch the core and are handled one at a time, in order.

The API, on 127.0.0.1 and ::1, port 8726 unless `--port` says otherwise:

| Request              | What it does                                                    |
|----------------------|-----------------------------------------------------------------|
| `GET /api/status`    | the status, as JSON: what is open, the sound card, the modules, what they show, warnings |
| `POST /api/control`  | a press, release or value for a control input of a module, as JSON, the way a connected button sends it (`{"module": "clock", "input": "play", "action": {"press": {"velocity": 1.0}}}`), with a `cell` for an input shaped like a grid and a `note` for one shaped like a keyboard; 204, or 400 with the reason. `trama press` sends a press and its release, `trama set` a value |
| `POST /api/add`      | add a module, as a project file describes one (`{"name": "seq", "module": {"kind": "step-sequencer", "steps": 16}}`) |
| `POST /api/remove`   | remove a module, or a device of the project; answers the connections that went with it |
| `POST /api/connect`  | connect two points, with `map`, `curve` and `lights`; answers the connections made. Two points connected already take the new `map` and `curve` |
| `POST /api/learn`    | wait up to 30 seconds for a control to move, and connect it `to` an input; answers the connections made. Cutting the request stops the waiting |
| `POST /api/disconnect` | disconnect, with the light back unless `lights` is false; answers the connections removed |
| `GET /api/connections` | every connection                                              |
| `GET /api/ports/<module>` | a module's inputs and outputs, with the span of each control input that takes values |
| `GET /api/modules/<module>` | a module's settings, as `POST /api/add` takes them: what a preset keeps, the main clock's tempo included |
| `GET /api/kinds`     | every kind of module `POST /api/add` takes, with its settings: their defaults, ranges or choices, and units; what it does, in a line; and the inputs and outputs the core gives a module of it with those defaults |
| `GET /api/presets`   | every preset: the user's, and Trama's that none of the user's hides |
| `GET /api/presets/<name>` | a preset, with the module it describes, as `POST /api/add` takes it |
| `POST /api/save-preset` | keep a `module`'s settings as the user's `preset`         |
| `POST /api/use-preset` | give a `preset` to a `module` of its kind while it plays  |
| `POST /api/import`   | copy files and folders, absolute `paths`, into the samples of what is open; answers what was imported and what was left out, and why |
| `GET /api/samples`   | the project's samples, with their frames, sample rate and channels |
| `POST /api/sample`   | put a `file`, from frame `start` to frame `end`, on `pad` of the sampler `module`, or empty the pad without a `file` |
| `POST /api/chop`     | spread a `file` over the pads of the sampler `module` in equal `slices`, from pad `first` |
| `POST /api/resample` | copy clip `scene`, `track` of a `looper` into the samples, and put it on `pad` of a `sampler`; answers its `file` |
| `POST /api/save`     | save, or with a `folder` save there and open that folder        |
| `POST /api/load`     | open the project in a `folder`; 409 if what is open would lose changes, unless `discard` |
| `POST /api/unload`   | go back to an empty scratch project; 409 like `load`            |
| `POST /api/autosave` | turn autosave `on` or off                                       |
| `GET /api/recent`    | the folders of the projects opened or saved lately on this computer, newest first, the open one first; those that hold no project any more are left out |
| `GET /api/takes`     | the takes in the open project's `recordings/`, each recorder's newest first, with its `folder`, `recorder`, `time`, `seconds` and `channels`; a folder without a readable WAV file is left out |
| `GET /api/devices`   | the project's devices, connected or missing, and the others there are, each with its `group` (the gear it belongs to), its `part` of it, and whether it is `system` plumbing; those of one group come together, system ones last |
| `POST /api/use`      | add a `device` to the project, as `gear.yaml` describes one, called `name` |
| `POST /api/replace`  | use, as device `name`, the one the system calls `with`, of the same kind |
| `POST /api/channel`  | make synth `device` listen on MIDI `channel`, 1 to 16 |
| `POST /api/probe`    | play middle C on synth `device` for a second on MIDI `channel`, whatever channel it listens on |
| `POST /api/rename`   | call module or device `name` `to`, in its connections, its place on the canvas and `gear.yaml` too; the main clock and the sound card's sides keep their names. A module keeps its state and its engine half; a device is let go and connected again by its new name. Every client gets a new snapshot |
| `POST /api/configure` | give `module` the `settings` named, over the ones it has and what was played into it; a synth, a gain and a keyboard take them while they play, any other kind is added again with them and keeps each connection its new inputs and outputs still take, and a module that the settings could not make stays as it was. Every client gets a new snapshot |
| `GET /api/settings`  | the settings of this computer: the `block_size` now, and the `block_sizes` offered (64, 128, 256, 512, 1024 frames) |
| `POST /api/settings` | set the `block_size`, one of those offered, and keep it; 400 for any other, 409 like `load` when it would lose changes, unless `discard` |
| `POST /api/layout`   | where the box of the device or module `name` sits on the web page's canvas, `x` and `y` |
| `GET /api/folders`   | the folders in `?path=`, an absolute path, hidden ones left out, marking those that hold a project; without `path`, in the folder that holds the open project, or the home folder |
| `GET /api/sketch`    | the project in `?path=`, an absolute path, read without opening it: its boxes, with their kind and place, and each pair of boxes a connection joins |
| `GET /api/changes`   | a WebSocket of changes                                          |
| `GET /`              | the web page, with `/trama.css` and its modules below `/app/` (see "The web page") |
| `GET /design`        | the design system: every part in each of its states; its files are below it (see "The design system") |

Folders are absolute paths: the commands make them so, since the server
runs elsewhere. Requests that change something answer 204, or the JSON they
announce, and 400 with the reason when they are refused. Every connection
the API sends comes as its `text`, and in parts: its `from` and its `to`,
each with its own `text`, the device or module it is `of`, and what it is
of it (`"is": "pads"`, `"rows": [1, 4]`, `"columns": [1, 8]`), counting
from 1 like the text; then its `map` and `curve`. A device's status says
what it `offers`, as its adapter knows it: a grid's pads and named
controls, with lights; a gamepad's named controls; a MIDI controller's
keys, knobs and wheels, which are not known before they are used.

The changes WebSocket sends the whole status first, then every change: a
clock's transport, tempo and the sixteenth note of its bar, a sequencer's
steps and playhead, modules
added and removed, connections made and removed, devices added, connected,
missing, replaced and removed, what each pad of a sampler holds, samples
joining the project, what each recorder's take does and the takes written,
where a box of the web page sits, and the project: what is open, whether it has unsaved
changes, its autosave. Opening another
project sends every client a new snapshot. Lights and
MIDI are for devices and stay out. The project thread puts both the
snapshot and the changes in the client's queue, so none is lost or
repeated between them. A queue holds 4096 changes; a client that lets it
fill is dropped, not waited for, and gets a new snapshot when it
reconnects.

Any web page open in a browser on this computer can send requests to
localhost, so the server refuses (403) a request whose `Host` is not
`localhost`, `127.0.0.1` or `[::1]` with its port, which stops a site that
points its own name at this computer, and one whose `Origin` is another
site's. A control must be JSON, which a form on another site cannot post
without the browser asking the server first.

### The web page

The server serves a web page at its address, embedded in the program:
plain HTML, CSS and JavaScript in `crates/trama/src/page`, with no build
step. The page is one more client: it watches the changes WebSocket, keeps
what it says, draws it, and changes the project only through the API, so
whatever it does a command can do, and whatever the server refuses comes
back with its reason. It decides nothing the server decides. Its headers
let it load and talk to nothing but this server, and keep other sites
from framing it. `crates/trama/src/server/page.rs` lists every file it
serves, and a test checks that none of the folder is left out.

It is drawn with the parts of the design system (see "The design
system"): `index.html` places them, `trama.css` lays them out with the
tokens and styles the few things of its own inside them, and its
JavaScript is ES modules in `app/`, in layers that each use only those
below:

| Layer       | What it holds |
|-------------|---------------|
| `lib/`      | helpers that know nothing of Trama: markup that escapes what it is given and is put in only when it changed, and following a pointer from press to release |
| `core/`     | what the page knows and works out, with no DOM: the store of what the changes say and of what only this page knows (what is selected, the folded groups, the picks), the rules of the patch (which jacks can meet, the cables, the columns), the zones of a grid, how well what is typed in the finder matches a result, the API |
| `actions/`  | what the page asks the server, keeping the store in step: the changes as they come, the patch, the project, and what Undo puts back |
| `ui/`       | drawing the store with the parts, and what the person does: the panel and its list, a box at a glance, the canvas with its boxes and cables, the detail of what is selected and where its sheet goes, the menus, the finder, what is done to the patch from them, the dialogs, the shortcuts, the connection |
| `main.js`   | starts it all, and draws again whenever the store says what changed |

The store tells the views what changed once per turn of the browser,
whatever came in: what modules show as they play redraws only the boxes
and the clock, and anything else the whole page.

- The side panel's Modules view lists the kinds of module (`GET
  /api/kinds`) and its Gear view the gear (`GET /api/devices`); a row
  dropped on the canvas, or clicked, adds what it stands for where it
  lands. Gear lists the project's devices, then the gear plugged in that
  the project does not use, a row for each piece of gear whatever ports
  and sound card devices it has. Placing one with several asks which to
  add, each a device of the project with a box of its own: at first the
  port its model's adapter talks to, when it has one, and otherwise its
  MIDI ports and the first output and input of a sound card whose names
  the project does not use yet. The system's plumbing is left out until
  "Show all" asks for it: Trama's own MIDI ports, the MIDI loopback, the
  sound card's default and unnamed devices, and on PipeWire what is on no
  bus of the computer (a program's stream, a speaker on the network, a
  device in software) and, of a card PipeWire also offers in parts, the
  whole of its output and the parts of its input: the whole has exactly
  the channels of two or more others at its address, and only the whole
  of an input brings every channel into the project's one input. `trama-io` decides what belongs together and what is
  plumbing: the client of an ALSA port, the words that a card's outputs
  and inputs share, and what the audio system says of each device. Resting the pointer on
  a row shows it at a glance: a kind's face is drawn from the jacks
  `GET /api/kinds` gives it, so a module looks the same before and after
  it is placed.
- The panel's other views list the takes (`GET /api/takes`, asked again
  when a take ends, and every two seconds while one is under way, as its
  length grows), the samples (`GET /api/samples`), and the projects:
  the recent ones (`GET /api/recent`), then those in the folder that holds
  the open one (`GET /api/folders`), asked again when another project
  opens. The project menu's Recent lists the same. The main clock at the
  panel's foot draws the sixteenth note its playhead is on; its Record
  presses `record` on every recorder of the patch, or on those that
  record, with one request each.
- The finder (⌘K) gathers what the page knows into one list: kinds and the
  patch's modules, the gear, the presets (`GET /api/presets`), the
  recent projects and those in the folder that holds the open one,
  the settings whose values it knows, and the actions on the project, the
  canvas and what is selected. The page ranks them as the person types,
  with no request: every word typed must match the name or the other words
  of a result, whole, at its start, at the start of a part, inside it, or,
  in the name alone, as letters in order. The results chosen lately are
  kept by the browser. A project's preview is a sketch from
  `GET /api/sketch`, which reads its `trama.yaml` and `gear.yaml` and opens
  nothing. ⌘↵ connects what it places or shows to what is selected, with
  the same rules as a drag: from box to box, the first of notes, audio and
  clock that one sends and the other takes, to an input with nothing
  connected first, audio as a bundle dropped on it would go; from a jack,
  to the first jack of the box that meets it. A device's controls are left
  out of a connection from box to box, as which control to use is the
  person's to say.
- Devices and modules are boxes, connections are cables, one colour per
  kind of port; a press and its light back are drawn as one cable. A
  grid's box draws its pads and the buttons beside its rows, as its
  device `offers` them, coloured by the zone each goes to. Many jacks of a
  module fold into a group, and the cables that reach a folded group are
  drawn together, with how many they are. A missing device and its cables
  stand out, and so does a `clock` input with no clock connected.
- A row of the panel or a result of the finder placed on the canvas adds
  what it stands for at once, with no question: a module with its kind's
  defaults, or a preset's settings, and a name free in the project; a
  piece of gear, the parts the panel's Gear view says, one box below the
  other. A part of a piece of gear is named after the gear and what it
  is to Trama, such as `my-synth-midi-in` for a port Trama reads MIDI
  from and `my-synth-midi-out` for one it plays, `my-grid-pads` for a
  grid, the sound card's sides `audio-out` and `audio-in`. Its settings
  and name change afterwards: a double click on a box's name, or Rename
  in its menu, puts a field over the name (`POST /api/rename`), and a
  module's detail changes each setting (`POST /api/configure`). The
  snapshot that follows either keeps a box that is still there selected.
- A box moves when it is dragged from anywhere but its jacks, its pads
  and the fields and buttons it holds.
- Each box's place is saved in `trama.yaml` (`POST /api/layout`), so every
  page shows the same canvas, and moving a box changes the project. A box
  without a place goes in a column: devices that send, then modules by
  how far they are from them, then devices that receive.
- The zoom is the page's own, not the project's: a CSS scale on the
  boxes and cables together, from 25% to 200%, while places stay in the
  canvas's units, so every page keeps the same layout at its own zoom.
  What the pointer reaches is divided by the zoom on its way to the
  canvas. ⌘ and the wheel, a trackpad's pinch, and two fingers zoom about
  the point between them; a second finger lets go of the drag the first
  one started. The canvas takes every touch itself (`touch-action:
  none`), so one finger drags as a mouse does, and the list lets the
  browser scroll it up and down. On a coarse pointer, jacks, chips and
  the cables' hit area grow to 44 px.
- What is selected, a box, a jack or a cable, shows its detail on a sheet
  at the top of the view, centred over it, with a line from its top up to
  the sheet. When it sits too high, the canvas scrolls it down if it can,
  and otherwise the sheet goes beside it, with the line going across. A
  module's detail shows its settings from `GET /api/modules/<module>`,
  each with what changes it, asked again every two seconds while it is
  shown, as controls move them and no change says so, but not while one
  is being changed there. A synth's detail sets the channel it listens on
  (`POST /api/channel`), and finds it: one channel at a time, it plays the
  synth a note (`POST /api/probe`) until the person says they hear it, and
  that channel is set. A problem with what is selected turns the sheet
  red and offers its fix as the primary action.
- A box's menu and a cable's open on right click; with the keyboard, the
  menu key opens a box's, and Enter on a jack lists the jacks a cable from
  it can go to, by the same rules as a drag. Space on a jack does what a
  click does, and the arrows move a box, saving its place once they rest.
  A jack's label says what it is connected to.
- Removing a module or disconnecting cables offers an Undo. Before it
  asks the server, the page keeps what goes as the requests that make it
  again: the module's settings (`GET /api/modules/<module>`) and place,
  and each connection with its map, curve and light back. Undo sends them
  again; what the server refuses then, it says. A device asks before it
  goes instead, as what describes it in `gear.yaml` is not the page's to
  keep.
- Dragging from what produces to what receives connects them; dragging
  across a grid's pads marks a zone, and dragging the bare background
  scrolls the canvas. A folded group of audio ports, or the jacks picked
  with Shift+click, is one end that brings many points, and the page makes
  one `POST /api/connect` for each cable: many outputs to many inputs go
  in order, one output feeds every input, and many outputs dropped on one
  input go on from it, round the channels of the sound card or to the
  next inputs of its kind in a module. What a module's settings take
  comes from `GET /api/kinds`, and folders to open and save projects from
  `GET /api/folders`. The finder's Arrange lays every box out in columns
  again.
- Warnings are in the status, not in the changes, so the page asks for the
  status again when the patch or the devices change. A warning that starts
  with a box's name, or says what of a box it is about, goes on that box
  and its detail; the others are listed at the foot of the panel.
- The settings button, at the foot of the panel, opens a dialog with the
  settings of this computer from `GET /api/settings`. Its block size is a
  choice among those the server offers, and applying it is a
  `POST /api/settings`; the page explains that the project opens again
  with the sound card, and asks what to do with unsaved changes the way it
  does when a project is opened over them. The foot of the panel shows the
  sound card and the block size it runs with. The theme is chosen there
  too, and kept by the browser, since it belongs to the screen.

### The design system

The design system's tokens and parts live in
`crates/trama/src/page/design` and are served under `/design`, with a page
at `/design` that shows every part in each of its states, in both themes.
`tokens.css` holds every colour, size, radius, shadow and duration as CSS
variables, each colour as `light-dark()` so a page follows the system's
theme or a `data-theme` it sets. Each part is a Custom Element in its own
ES module, with a shadow root of its own, and `parts.js` imports them all.
`docs/design-system.md` says how to use them.

**One server at a time.** The server holds `server.lock` in the user data
folder locked, with its port written in it. A second server finds it
locked and says where the running server is; commands read
the port from it, so they find a server on any port. The system releases
the lock when the server ends, even if it crashes, and a lock nobody holds
means no server.

Starting: take the lock, create the scratch project's folder, listen, write
the port, then start the disk thread, the project thread (which opens the
scratch project as it was left, with its sound card and devices) and the
API thread.

Stopping (Ctrl+C): with autosave off and unsaved changes, the first Ctrl+C
says so and the server keeps running; the next one goes on. What saves
itself is saved, loops included. Then the project stops the transport,
silences and darkens everything, gives the engine 100 ms, closes the sound
card, lets the devices go (a grid back as it was found) and drops every
client's queue, so each WebSocket closes; the disk
writes what it was given; the API gets a second to close its connections,
and the lock is released.

### Projects

A project is a folder:

```
my-song/
├── trama.yaml   the modules, with their settings and what was played into them; the connections; autosave; where the web page draws them
├── gear.yaml    the devices it uses, the sound card's included, and how to recognise them
├── loops/       one folder per looper, one WAV file per clip: scene-1-track-2.wav
├── samples/     the sound files its samplers play, in folders of any depth
└── recordings/  one folder per recorder, one folder per take: mix/2026-12-02-21-30-05/
```

`trama.yaml` starts with `version: 1`; Trama reads every version up to its
own and refuses a newer one, saying so. It lists the modules in the order
they were added, each with its kind and settings and what the core keeps
of it (`ModuleState`): the main clock's tempo, a sequencer's pattern and
octave, a gain's level and mute, a mixer's channels with the level, pan
and mute of each (`strips`) and its main output, which clips of a looper hold a recording
and the bars each lasts, a synth's settings, a sampler's settings and the
part of a sample each pad holds. What plays right now and where playheads are is
not saved. Then the connections, written as "Writing points" says, a
transform as a `cable` with its `map` and `curve`, and the `layout` of the
web page's canvas, `[x, y]` for each box placed. A module's entry is also
what `POST /api/add` takes.

```yaml
version: 1
autosave: true
modules:
  clock:
    kind: clock
    bpm: 120.0
  seq:
    kind: step-sequencer
    steps: 4
    rows: 8
    root: 36
    scale: minor
    rate: 16
    octave: 0
    pattern:
    - degree: 1
      velocity: 100
    - null
    - degree: 3
      velocity: 90
    - null
connections:
- clock.clock -> seq.clock
```

Each clip that holds a recording is a WAV file of 32-bit floats, which any
audio editor opens. Opening a project reads and checks everything first:
a file that cannot be read changes nothing and says what is wrong; a clip
whose file is missing is left out, with a warning. Then the music stops,
as on quit, the engine gets the new patch with the clips in its loopers'
memory, the project starts stopped, and every client gets a new snapshot.
A clip that does not fit in its looper's memory does not play, and its
file stays.

**Samples.** `samples/` holds the files samplers play: WAV, AIFF and FLAC,
of integers or floats, of which the first two channels play, up to ten
minutes each, named by their path inside `samples/`. `trama import` copies
files there, and every audio file in folders, which keep their names and
the folders inside them; a mounted drive is one more folder. Hidden files
and files of other kinds are left out, a name another file has gets a
number, and a file already there is not copied again. A file is copied
whole beside its place and then linked into it, so a crash never leaves
half a file under its name. Imports run on a thread of their own and
write at once, whatever autosave says: samples are material for the
project, not changes to its patch. A pad names its sample by that path,
and a part of it by frames at the file's own sample rate, so a part holds
with any sound card:

```yaml
  drums:
    kind: sampler
    rows: 4
    columns: 4
    root: 36
    mode: pads
    play: one-shot
    voices: 8
    level: 0.0
    pads:
    - pad: 1
      file: kicks/808.wav
    - pad: 2
      file: break.flac
      start: 0
      end: 22050
```

A melodic sampler names its one sample under `sample:` instead of `pads:`.
Opening a project reads what each sample is from its header; a pad whose
file is missing, or ends before its part, is left empty, with a warning.
`trama resample` copies a looper's clip into `samples/`, from its file when
the project has saved it and from the engine otherwise, and puts it on a
pad.

**Devices.** `gear.yaml` starts with `version: 2`, and lists the
devices in the order they were added, by the names the connections call
them: each with its kind and part of the name the system gives it, its
MIDI port's or its own, ignoring case. A grid also names its model, which
picks the adapter in `trama-io` that talks to it. A MIDI controller names
no model, but always its port: any port would take in other programs',
and Trama's own. A synth names the MIDI `channel` it listens on, 1 to 16,
and 1 when it names none, as every synth of a file of version 1 does. A
project without devices has no `gear.yaml`.

A keyboard or a sequencer of a `trama.yaml` written before synths kept
their channel names a `channel` of its own. Opening the project gives it
to the synths the module's `notes` play, unless one already listens on
another; two modules that played one synth on two channels leave it on
the first, with a warning. A module's `channel` is never written again.

```yaml
version: 2
devices:
  audio-out:
    kind: audio-output
    device: USB Audio
  pads:
    kind: grid
    model: launchpad-x
    port: LPX MIDI
  mono:
    kind: midi-synth
    port: My Synth
    channel: 2
  soft:
    kind: midi-synth
    virtual: trama synth
  keys:
    kind: midi-controller
    port: My Keyboard
  joy:
    kind: gamepad
```

The sound card is there as `audio-out` and `audio-in`, the names its
channels already go by, so connections still read `audio-out.1`. The
patch knows the other devices, by name and kind. A connection in
`trama.yaml` to a device `gear.yaml` does not list is a broken file, and
the project does not open.

When a project opens, the devices that are there are connected, in the
order `gear.yaml` lists them, each to a port or gamepad no other device of
the project uses; a virtual port is always there, since Trama creates it.
A MIDI port has two sides: a synth listens to its output, a MIDI controller
sends on its input, and a grid uses both. So a synth with keys is two
devices of the project on one port, a `midi-controller` and a `midi-synth`.
A controller never listens to a virtual port Trama creates, which would
play it back its own notes.
The others are missing: each is a warning, in the log and the status, and
their connections do nothing. Once a second the project looks at the MIDI
ports again, and gamepads say when they come and go: a missing device that
appears is connected and gets every light it shows, and a connected one
that goes is missing. A device plugged out and in again between two looks
comes back on a port of the same name, and the connections to its old
ports are gone: on Linux a thread of `trama-io` listens to the ALSA
sequencer's announcements, which say when a client or a port ends, and a
device whose port ended is connected again on the next look, without
being missing in between. Elsewhere a device is seen to go only when its
port leaves the list.

The synth outputs send every channel message to a synth on the channel it
listens on, whatever channel it was made on, and tell a synth that goes,
or opens again on another channel, to let go of every note on its old
one. `POST /api/probe` plays middle C on a synth for a second on any
channel, which is how `trama probe` and the web page find the one it
listens on. A device the project does not use is never connected,
and `trama devices` lists it. Trama never puts a device in a missing one's
place by itself: `trama replace` does, with one of the same kind, which
keeps every connection, since connections name controls by kind.

The sound card's output is the engine's clock, and the engine's sample
rate is the card's, so another sound card is another engine. The project
saves what saves itself, refuses to lose unsaved changes unless told, and
opens again from its folder with the new card, the way `load` opens it:
the music stops, and the loops go into the new engine's memory. A named
output that is not there gives way to the system's default, since without
an output nothing plays; a named input that is not there is missing, and
no input opens. The sound card is looked for when the project opens and
when it is chosen, not once a second.

**Saving.** The project writes `trama.yaml` when what it would write
differs from what it last wrote or read, and asks the engine for a copy of
each clip recorded since, which it writes, before the file, once the copy
is back; the file of a clip that was emptied goes. Everything is written
by the disk thread, in the order it was given, whole to a temporary file
that is then renamed, so a crash leaves the old file or the new one. With
autosave, on unless a project turns it off, this happens at most a second
after a change; without it, on `trama save`, which answers once it is all
on disk. A project has unsaved changes when what it would write differs
from what is on disk. `gear.yaml` is written the same way, and removed
when the last device goes. Saving in another folder copies the loops, the
samples and the takes there.

**Recordings.** `recordings/` holds the takes of the project's recorders
(see "Recording"). They are written at once, whatever autosave says: a
take is material for the project, like a sample. Saving the scratch
project in a folder moves its takes there, on the recordings' thread, and
saving a project in another folder copies them; discarding the scratch
project removes them. A take under way when the project goes elsewhere
moves, is copied or is removed once it is written.

**The scratch project** always saves itself, loops included, so it
survives a crash or a restart. It has changes when it is not empty, and
samples and takes count.
Saving it in a folder opens that project and empties the scratch project;
leaving it any other way, with `load` or with a discard, empties it too.

**Leaving.** `load` and `unload` refuse (409) to leave a project with
autosave off and unsaved changes, or a scratch project with anything in
it, until the request says to discard them; the command then asks whether
to save, discard or cancel, and `--save` and `--discard` answer for
scripts. A project that saves itself is saved on the way out. `trama save
<folder>` saves what is open in another folder, which becomes the open
project, and leaves the old folder as it was last saved; it creates a
missing folder and refuses one with another project's `trama.yaml`.

### The examples

Three projects in `examples/` show what a patch can be, and the tests open
them. Both have `autosave: false`, so playing them never writes into the
repository; `trama save <folder>` keeps a copy, which `trama autosave on`
lets save itself.

`examples/sequencer`:

- the module `sequencer`, 8 steps of C2 minor in sixteenth notes, with a
  row for each of the grid's bottom four rows, its
  `clock` input connected to the main clock;
- the module `looper`, on the main clock, connected the same way: 8 stereo
  tracks of 4 scenes,
  each recording `audio-in.1` and `audio-in.2` and playing to `audio-out.1`
  and `audio-out.2`;
- the device `synth`, on the virtual port `trama synth`, gets the
  sequencer's notes and the main clock;
- the device `pads`, a grid: its top four rows to the looper's clips and
  back, and the buttons beside them to its scenes; the bottom four rows to
  the sequencer's grid and back. The buttons beside the sequencer's rows
  go, from the bottom, to the clock's `play`, the looper's `delete` and the
  sequencer's `clear`. Up and down go to the octave, left and right to the
  tempo, each lit by what it does;
- the device `gamepad`, any gamepad: `south` to `play`, the D-pad like the
  grid's arrows, the left stick to `pitch_bend`, the right trigger to
  `modulation`;
- `audio-in`, the system's default input.

`examples/synth` needs no gear: the sequencer `bassline`, 16 steps of a
bass line in C2 minor in sixteenth notes on the main clock, plays the synth
`bass`, made
from the `bass` preset, which plays to `audio-out.1` and `audio-out.2`. It
has no `gear.yaml`, so it plays through the system's default output.

`examples/monitor`: the mixer `mix` has two mono channels, centred, which
take `audio-in.1` and `audio-in.2`, and its main output plays to
`audio-out.1` and `audio-out.2`. Its channels start muted, because a
microphone next to speakers howls: `trama press mix.mute_1` turns one up,
and `trama set mix.level_1 -6` sets its level.
