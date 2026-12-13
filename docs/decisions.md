# Decisions

The decisions that shape Trama as it is, and the reasons behind them. Each
entry describes something the code reflects. When a decision changes, its
entry is rewritten to say what holds now.

## Rust

Fast enough for real-time audio, memory safe without a garbage collector,
and its libraries for audio, MIDI and gamepads work the same on Linux and
macOS. It is also the language the project is meant to teach its authors.

## GPL-3.0-or-later

Trama is free software that stays free. Every dependency must be GPL-3.0
compatible, which `cargo deny check` verifies against `deny.toml`.

## An engine of its own

Trama has its own engine instead of building on SuperCollider or a DAW:
writing it is the point of the project, and Rust has the building blocks
(cpal for the sound card, rtrb for lock-free queues).

## Sound of our own, in a crate of its own

Trama's synth is built from blocks Trama writes itself, in `trama-dsp`:
oscillators, noise, an LFO, a state-variable filter, envelopes, glides and
the voices of an instrument. Writing them is the point, as with the
engine, and a crate that depends on nothing keeps them plain, testable on
their own, and usable by any instrument. Each
block is made off the audio thread, where it may allocate, and everything
else it does runs on it without allocating.

The blocks compute with arithmetic alone. The system's `sin` or `exp2` may
round their last bit differently on another computer, and an oscillator
adds such a bit up every sample, so a note would drift apart, a little,
between Linux and macOS. Polynomials of our own give the same samples
everywhere, which is what lets the sound be compared with recordings.

Oscillators smooth their jumps and corners with PolyBLEP and PolyBLAMP: a
saw or a pulse without them folds harmonics back as tones out of tune with
the note, and the smoothing costs a few operations a sample.

## A synth is a module, played through connections

The synth is a module like the others: sequencers and keyboards play it
through a connection from their `notes` to its `notes`, as they play a
device through its MIDI input, and its sound goes wherever its `out` is
connected. A connection between modules is what carries notes into it, so
it plays every note it gets, on any MIDI channel: the channel is for
telling devices on one cable apart, and here the cable already says who
plays.

A step player plays a synth's notes on the same sample as a device's, in
the engine, so a synth sounds on the beat; the engine queues them in the
synth, which renders up to each one. A keyboard's notes and the wheels
reach it at the start of the next block, which is as soon as the engine
hears anything. Disconnecting what plays a synth lets go of all its notes,
since no note off would reach it any more.

## A synth has a fixed number of voices

A synth plays as many notes at once as it has voices, which its settings
give (8 unless they say otherwise) and which are made with its patch, so
the audio thread never makes one. A note takes the voice already playing
it, then a silent one, then the one let go longest ago, then the one
pressed longest ago, the way most hardware synths share their voices; a
voice taken from a note goes on from where its sound was, so it does not
click. One voice makes it play one note at a time, as a bass or a lead
does. What decides between voices is a block of its own, which knows
nothing about sound.

## A sampler's pads are notes

Pad `n` of a sampler, counted from the bottom-left along each row and then
up, is MIDI note `root + n`. One rule lets a grid, a step sequencer on the
chromatic scale, a keyboard and a MIDI pad box play the same pads, the way
drum machines map their pads to notes from 36. A melodic sampler keeps the
rule and plays its one sample at the pitch of each note instead, so pads
and keys play it in tune.

In pads mode a pad plays its sample as it was recorded, frame by frame,
because a kit and a chopped break are meant to sound as they were made;
only a melodic sampler reads between frames, to change the pitch. A pad
played again starts over, as a drum hit does, and what it played fades out
rather than piling up.

## Samples belong to the project

A sampler plays files in its project's `samples/` folder, and nowhere
else: everything a song needs lives in the project, so a project moved or
shared is complete. Importing copies the files, since a drive or a device
that mounts as one is unplugged after, and keeps them as they were, so a
FLAC stays small and nothing is converted twice. A file is copied beside
its place and linked into it, so neither a crash nor another import ever
leaves half a file, or the wrong one, under a sample's name. Imports write
at once, whatever autosave says: a sample is material the project may use,
not a change to what it is, and leaving the folder as it was until a save
would mean holding gigabytes in memory.

A pad names its sample by its path inside `samples/` and a part of it by
frames at the file's own sample rate, so the part is the same with any
sound card. A sampler's preset keeps its settings and not its samples, as
a looper's keeps no recordings: they belong to the project.

## Samples reach the engine apart from the patch

The engine patch is plain data the core writes, and a sample is megabytes
of audio that never crosses the core. So the program reads each file once,
and the engine's controller hands a sampler its pads apart from the patch,
in the same queue, so they reach the patch sent before them. Pads that use
one file share it, and a voice keeps the sample it plays, so a pad given
another sample lets what it played ring on instead of cutting it. The
controller keeps every sample it handed over until nothing else holds it,
so the audio thread never frees one.

## Samples are read whole, and converted once

A sample is read whole into memory and converted to the engine's sample
rate before the engine gets it, off the project's thread: playing from
disk would make the audio thread wait for the disk, and converting while
playing would cost on every note. Ten minutes is the longest a sample can
be, about 230 MB of stereo at 48 kHz. The conversion is rubato's sinc
resampler, which Trama already uses for inputs on another clock, because a
sample is heard on its own, unlike a loop recorded at the engine's rate.

symphonia reads WAV, AIFF and FLAC with one interface, in Rust, under the
MPL-2.0, which is GPL-3.0 compatible; hound only reads WAV, and still
writes the loops.

## The sound card is the master clock

The sound card is the only clock that never drifts relative to the audio.
Everything on the beat is decided inside the engine, counted in samples.

## Modules decide the lights, connections say which

A module says how each of its light outputs lights a control, and a
connection from that output to a control, or a zone of pads, says which
control shows it; the core sends that as `Notification`s addressed to one
device. Adapters stay simple translators, and the meaning of the grid lives
in the module: the Launchpad adapter knows how to light pad (3, 4) blue, not
why.

A control may feed several modules, but only one connection lights it. Two
modules lighting one button would make it flicker between them, and the
musician could not tell which one it shows.

A press and its light are still two connections, but `trama connect` from
controls to a module's input makes both when the module has a light of the
same name: a grid that edits a pattern and stays dark is almost never what
anyone wants. When another connection lights those controls already, it
keeps them and the press is made alone: a pad of a zone also sent to
another input stays lit by its zone, which is what it is part of.
`--no-lights` makes the press alone on purpose.

Connecting again what is connected already changes its transform, in one
step. Disconnecting and connecting again would leave the control doing
nothing in between, and a command or the page that only wants another map
should not have to know the connection was there.

## MIDI timing through anchors

The engine places MIDI on exact samples, but MIDI ports only send "now". The
engine leaves an anchor (sample, instant) every block, and the synth outputs
map samples to instants using the smallest recent offset, because audio
callbacks are only ever late. Messages go out 10 ms after their sample's
time, so the MIDI thread is never the one making them late. Live controls
such as pitch bend skip the queue and go out at once.

## Devices are described by kind, not by model

Trama works with whatever gear its user has. Only an adapter in `trama-io`
knows a particular model: it names that model's controls by kind (a pad on
a grid, the button beside a row, a gamepad's `south` button) and sends
`Input`s in those terms. The protocol, the core and the engine never name a
model, so a connection works with every device of its kind, and supporting
a new model means writing its adapter and nothing else. Defaults never assume
a particular device: a project uses only the devices its `gear.yaml` names,
and the example sequencer plays its synth on a virtual MIDI port Trama
creates, so it needs no synth in particular.

The core knows each device's kind (a grid, a gamepad, a MIDI synth) and
what that kind has, so it refuses a connection to something a device
lacks, such as lights on a gamepad, and `trama connect` lights back only
what has lights. A kind says what a device offers, never who made it. A
project names a grid's model only so the program picks the adapter that
talks to it.

Apart from pads, the buttons beside rows and a MIDI controller's keys,
knobs and wheel, a control is a name, the same fixed-size name devices and
modules have, rather than a button or an axis: whether it presses or moves
is in what it sends. A project file or a command names controls as text,
and the core cannot know, without the device, whether `right_trigger` is
pressed or moved; a gamepad's trigger does both.

## Any MIDI controller, through one adapter

Keyboards, pad boxes and boxes of knobs and faders are too many to write an
adapter for each, and their MIDI already says what each control is: a note,
a control change, the pitch bend wheel. So one adapter reads them all and
knows no model, and the kind `midi-controller` names each control by its
MIDI channel and number: a key, a knob, a bend. Unlike a grid's pads, those
numbers are the controller's own, so another controller in its place keeps
a connection only if it sends the same note or control number; `trama
replace` still keeps every connection as it is.

A MIDI controller has no lights. Some light a button when they get its
control change back, but each model does it its own way, which only an
adapter for that model could know.

A knob is pressed when it goes past the middle and released when it comes
back, besides moving. Many buttons and every sustain pedal send a control
change, 127 and 0, and modules take presses for `play`, `mute` or `delete`;
a gamepad's trigger that clicks already does both. The press comes before
the move, so learning `play` with a button takes the press and plays
nothing.

## A keyboard plays at once

Notes from a keyboard are played, not placed on a beat: they go to the
synth the moment the key is pressed, like the pitch bend wheel, and the
`keyboard` module has no engine half. Its notes reach a synth device on the
channel the synth listens on (see "A synth keeps the channel it listens
on").

A range of keys meets an input shaped like a keyboard key by key, each on
its own note, wherever the range starts: two keyboard modules on two
ranges split one keyboard, and each key still plays the note it is. Every
other input meets a range from its lowest key, as zones of pads do, and
only an input of one row or one column takes keys, since keys are in a
line.

Pads play a keyboard through an input of their own, a grid, not through
`keys`: a zone of pads is not in a line. Rows a fourth apart give a pad
an octave within two rows and three columns, the same shape for every
key, as on a bass; the pads light the root's pitch class, so the hand
finds its place without counting.

## Modules and connections, not layouts

Trama does not have a layout for each kind of device. A module does one
job and declares its inputs and outputs; connections say which control of
which device goes to which input, and which output goes to which device.
The step sequencer is a module like any other: there can be several, each
with its own steps, rows, scale, rate and channel, sending notes to its own
synth, and one grid can be split between them in zones. Connections can
transform a moving value on its way, with a range and a curve, so a knob's
0 to 1 can be a tempo or a frequency without the module knowing about
knobs.

The core keeps the patch and checks every change against the modules'
definitions: kinds must match, an input that takes one connection takes
one, audio never goes round in a circle. A patch that cannot work is
refused when it is made, with the reason, instead of doing nothing later.

The example sequencer project is such a patch: one grid shared between a
sequencer and a looper, four rows each, with the connections the grid, a
gamepad and a synth need, all in its `trama.yaml`.

## A module has a core half and an engine half

The core half keeps the module's state and decides, on the core's thread,
where it may allocate and take its time. When the module keeps time or
makes sound, its engine half runs on the audio thread: a clock, a step
player or a node of the audio graph. The core half never touches the audio
thread; it sends engine commands named after its module. This keeps every
decision testable without a sound card, and everything on the beat inside
the engine, counted in samples.

## The engine patch carries the modules' state

When modules or connections change, the core describes the whole engine
patch again, with every pattern as it is, instead of telling the engine
what changed. The patch is complete on its own, so it does not matter
which commands reached the engine before it. A clock or step player in both
the old patch and the new one is the same one, by name: it keeps its place
in the bar and the note it holds, and notes that would be left hanging are
released where they were sent.

A looper's recordings are the exception: they are audio, minutes of it,
and only the engine holds them. A looper in both patches, by node id, keeps
its memory and its loops, and a recorder its tape.

## One main clock, connected and never assumed

Every project has a main clock, as a mixer has a main output. A module
that follows a tempo follows the clock connected to its `clock` input, and
plays only while one is: nothing is connected by default, and a patch says
what follows what in its connections, where the canvas and `trama.yaml`
show it, instead of in a rule nobody sees. A sequencer without a clock has
no step player in the engine; a looper on a clock without one keeps its
loops and stops its tracks, as with a clock that is stopped, and the status
warns about both. A project saved while modules followed the main clock
without a connection opens with those warnings; its user connects the
clock.

The engine runs any number of clocks, each step player names the one it
follows, and nothing assumes there is only one. MIDI clock to a synth is a
connection, like notes.

## A clock is heard and seen through a metronome

A clock keeps time and nothing else: it has no sound and no light for its
beats. To hear and see it, a `metronome` module follows it through its
`clock` input, as a sequencer does, and has an audio output and a light.
The sound and the light are not outputs of the clock because they bring
settings the clock has no reason to have (whether the first beat of a bar
stands out, which sound), and because a project may want none, or several,
each connected where it is wanted: the click through a gain to the sound
card's output, the light to a pad of a grid.

The click is generated in the engine, on the exact sample of each beat, as
the notes and the loops of the same clock are, so what is heard lines up
with them. The light is the core's, driven by reports from the engine, as a
sequencer's playhead is; it follows the click by the time those reports
take, which is fine for seeing a beat and would not be for keeping one.

## Bars have four beats

A clock counts bars of four beats from the pulse it starts on, and loopers
act on them. It is the bar most music people loop is in. The number of
beats is part of the clock's description in the engine patch, so it can
differ from one clock to another.

## Loops follow the tempo like tape

A loop on a clock lasts whole bars, and when the tempo changes it plays
faster or slower to keep filling them, which moves its pitch too, the way
tape does. Keeping the pitch while changing the speed (time-stretching)
sounds better but costs far more and makes sounds of its own. The place in
a loop comes from the clock's place in the bar, sample by sample, so a loop
never drifts from the clock however long it plays; at the speed it was
recorded at, it plays its samples as they are.

## A looper is on a clock, or free

Each looper keeps time one way: its loops follow a clock, start and stop on
its bars and last whole bars, or they are free, start and stop at once and
last as long as they were recorded. Both kinds on one grid are two
loopers, each with a zone of the grid, and the scene buttons can go to
both, since a control may feed any number of inputs. Every module keeps
its own settings this way.

## Each track of a looper has its own audio

Every track has an input and an output jack per channel, mono or stereo,
so one track can loop a synth and another a microphone, and each loop can
go through a gain of its own on the way out. Cables that meet at a track's
input are recorded together, as on a mixer.

## A press on a playing clip is a setting

By default a press on the clip a track plays stops it on the next bar, so a
grid needs no row of stop buttons. A looper can instead play the clip again
from its start, as some clip launchers do, and then stops tracks with its
`stop` input. A press on what a track waits to do cancels it.

## Loops live in memory taken up front

Recording on the audio thread must not allocate, nor wait for the system
to provide a page the first time it is written. A looper takes the memory
for all its recording time when it joins the patch, in chunks, and writes
to every page then. Clips take chunks as they record and give them back
when they are emptied, so one long loop or many short ones fit in the
same memory. A chunk given back goes to the end of the queue of free
chunks, so a clip emptied while it plays keeps its sound for the few
milliseconds it takes to fade out.
When the memory is full, a recording keeps what fits, in whole bars on a
clock.

## Recordings start one round trip late

What reaches the input was played along with what the speakers played a
moment before: the output's latency, the input's, and the cushion between
them. A loop recorded from the bar as it arrives would sound late by all of
that. The sound card adapter adds up what the system reports for each part
and what waits in the cushion, and a looper starts and ends every recording
that much later than the bar. The server's `--latency-trim` takes
milliseconds off or adds them, for latency the system does not report, such
as an interface's converters.

## The block size and the latency trim belong to the computer

A project names its sound card in `gear.yaml`, so it opens on another
computer and says what is missing. How that card runs best, the block size
this computer keeps up with and the latency its converters add, belongs to
the computer and not to the song, and a project carried elsewhere would
bring settings that cut out there. So the block size is a setting of the
computer, and `--latency-trim` an option of the server, for whatever
project it opens.

## The block size is chosen on the page, kept in a file, and 256 by default

Monitoring and playing live feel the block size more than anything else:
at 48 kHz a block of 1024 frames lasts 21 ms and one of 256 lasts 5.3 ms,
and what the system chooses is often the larger. So Trama asks for 256
frames, small enough to play along with and with room to spare on the CPU
of an ordinary computer, and the page offers 64, 128, 256, 512 and 1024,
so a computer that cuts out can take more and one that keeps up can take
less, without restarting the server or knowing a command line.

The choice is kept in `settings.yaml` in the user data folder, which the
server reads when it starts, so it belongs to the computer like the user's
presets do, and not to a project. The server's `--block-size` is for one
run and does not write to the file. A block size is part of the stream the
sound card opens, so changing it opens what is open again, as another sound
card does, with the same refusal when that would lose unsaved changes. A
sound card that will not open with the size asked for opens with the
system's choice and says so, so a default never leaves a computer without
sound.

The settings the page edits are one resource of the API, with the values
the page may offer in the same answer, so the server decides which are
valid and the page only draws them.

## Names are fixed-size

Devices and modules are named with up to 32 lowercase letters, digits, `-`
and `_`. Engine commands, events and MIDI name the module or device they
are for, and they cross to and from the audio thread, which never
allocates; a name that fits in 32 bytes is copied like a number. Short
lowercase names are also easy to type in commands.

## One name, one thing

A device and a module of a project never share a name, and `audio-in` and
`audio-out` are taken by the sound card. The text `synth.notes` then means
one thing, without a prefix saying whether `synth` is a device or a module,
and a device called `synth` cannot be confused with the synth module that
plays it.

## Points are written as text that counts from 1

Commands, project files and what Trama prints name the ends of
connections with one syntax: `controller.pads:1-4,1-8`, `seq.grid`,
`audio-out.2`. One syntax means a connection printed by `trama
connections` can be typed back, and `trama.yaml` reads like the commands
that built it. It has no parentheses, brackets or spaces, which shells
treat specially, so nothing needs quotes.

People count from 1: the channels of a sound card are labelled 1 and 2, a
scale's root is its first degree, the looper's ports are `in_1`. So
everything a person types or reads counts from 1, the API's JSON included,
which a person reading `curl`'s output reads too. The code counts from 0,
and the line between them is the text and the API.

MIDI notes and control numbers are the exception: they are MIDI's own
numbers, 0 to 127. Every manual, every controller's editor and every
DAW prints control change 74 and note 60 that way, and a sequencer's root
is already a MIDI note, so `keys.knob:1,74` is the knob the manual calls
74. MIDI channels count from 1, as MIDI people already count them:
`keys.key:1,60` is key 60 on channel 1.

## Every gamepad is a device

Each gamepad is a device of its own, so two players can have different
jobs. A project names its gamepads in `gear.yaml`, and each takes a gamepad that is there, the first
whose name matches, in the order they came: two gamepads of one model say
nothing that tells them apart.

## The audio graph is a patchbay

Audio goes through nodes connected by cables, the way gear is connected
with a patchbay, so anything that makes or changes sound plugs into the
same place. Each cable carries one channel: a microphone is one cable and
a stereo synth two, and nothing assumes a channel count. Cables that meet
at a jack are summed, as on a mixer. Loops are refused, because a graph
without loops has an order to run its nodes in.

The graph is a `GraphDescription` in `trama-protocol`, plain data that any
layer can write and that knows nothing about who wrote it. The core writes
it from the audio connections, and the engine prepares it into a graph it
can run.

## Patches are swapped, never built, on the audio thread

Building a patch allocates, and the audio thread must never allocate or
free. The controller prepares each patch, its graph included, on its own
thread and hands it over; the processor swaps it in and hands the old one
back to be freed. Patches travel in the same queue as the commands, so
everything reaches the processor in the order it was sent.

## Level changes glide over a fixed time

A gain that jumps clicks. Every change of level, mute included, glides
over 10 ms. A fixed time rather than one block keeps the sound the same
whatever the block size, which can be under a millisecond or near a
hundred. A synth's settings glide the same way, every number of them,
and so do the pitch bend and modulation wheels, which reach it a block at
a time; a choice, such as a waveform, changes at once, since there is
nothing between a saw and a pulse to glide through.

## A mixer is a small desk

Cables that meet at a jack are summed and a gain sets a level, so a patch
can mix without help; but a desk puts levels, pans and mutes in one place,
where a row of faders and a row of buttons reach them. The mixer is that
desk, and the gain stays for one level on its own, such as a metronome's.

Its channels are a setting, 1 to 16, each mono or stereo, since a
microphone and a synth meet on the same desk. Levels are in decibels with a
gain's span, -60 to +6 dB: the bottom of a fader is not silence, as the mute
is. A pan goes from -100 to 100, so a stick at rest is centred. A mono
channel pans with the -3 dB law of most desks, constant power, so it sounds
as loud wherever it sits; a stereo channel already has two sides, so its pan
is a balance that lowers the side it turns away from. The core works out
each channel's factor to each side, and the engine only multiplies and
glides.

It has no sends, since there are no effects to send to, no groups, since
one mixer's output can reach another's stereo channel, and no solo.

## A control's travel covers an input's span

An input that takes values takes them in its own unit, BPM, decibels or
hertz, so a value set from a command or the API means what it says. A
knob sends 0.0 to 1.0, though, and a cutoff from 0 to 1 Hz is no use. So
each such input declares a span, the values a control's whole travel
covers when its connection has no map of its own, along a curve that fits
it: an octave for each equal turn of a cutoff or a time, a straight line
for a level in decibels. `--learn` then connects a knob that does
something useful at once, and `--map` still chooses any other range.

A pitch bend wheel and a stick travel from -1.0 to 1.0 and rest in the
middle, so they cover the whole span with the middle at rest; knobs,
faders and triggers travel from 0.0 to 1.0. A stick is known by its name,
`left_stick_y` and the like, which is the same on every gamepad.

## An input on another clock is resampled

Two sound cards each have a clock of their own, and over minutes they
drift apart: the input arrives a little faster or slower than the output
plays, and the cushion between the two streams fills up or runs dry. Most
people's gear is like that: a laptop's built-in microphone and its
headphones are two devices. So Trama plays any input through any output,
and resamples an input on another clock than the output's:

- Pairs on one clock skip the resampler, and with it its delay and its
  CPU: on PipeWire every input and output, because PipeWire runs every
  stream of one program in the same cycle and adapts the devices to it;
  elsewhere, the input of the output device itself.
- The resampler is rubato's sinc resampler. It lets the ratio change
  while it runs, keeps aliasing inaudible and never allocates once made,
  and its license, MIT, is GPL-3.0 compatible. One of our own would sound
  worse for the same work.
- The cushion's fill measures the drift, and a slow loop steers the ratio
  from it: it follows the drift and lets the jitter of callbacks pass, so
  the pitch never moves by an audible amount.
- The input keeps the sample rate its device runs at. Asking for the
  output's would change the device for every program using it, and the
  resampler handles any rate.

Resampling touches only the sound card adapter in `trama-io`: the engine
receives blocks of input at the output's rate either way.

## The cushion starts at one block and grows

Waiting for more input before playing it means fewer gaps and more delay.
The cushion starts at one block, the least that works when the output
callback runs before the input one, and grows by a block at each underrun,
up to four, so a system that needs more gets it and one that does not
keeps the shortest delay. A resampled input is kept an input block and a
quarter above the cushion, because its blocks arrive at moments that
slide past the reads. Monitoring also feels the block size itself, which
is a setting of the computer.

## The round trip is reported once it has settled

The sound card reports the output's delay, and the input's, only as blocks
go by: the first measures come before the system has settled, and can be
far from the rest. The round trip is measured once the
cushion has filled, the first fifty measures are averaged evenly, and the
estimate is reported, and logged, from then on, smoothed over as many
blocks. It is the figure loops are delayed by, so a log that says it too
early would be wrong where it matters.

## Inputs stay closed and monitoring starts muted

The server opens an input only when the project lists `audio-in`. Opening
a microphone shows that it is in use on Linux desktops and asks for
permission on macOS, which no one should meet in a project that does not
use one. Nothing is connected to an input until the patch says so, and the
example monitor project's mixer channels start muted, because a microphone
next to speakers howls.

## A server owns the open project

Trama runs as a server with one project open, and every other way to use
it, a command in another terminal or a web page, is a client of one API.
One sound card and one set of controllers can serve one project, and the
state has one owner, so several clients at once see the same project and
the same changes, and nothing needs a screen. The core stays plain logic
on a thread of its own: requests reach it as messages, one at a time, as
inputs do.

The scratch project is open when the server starts. It lives in `scratch/`
in the user data folder, where the XDG rules on Linux and Application
Support on macOS put a program's data, laid out like a project folder.
The server opens the sound card and the devices the open project lists,
and no input unless the project lists one, as "Inputs stay closed" says.
Without a sound card it runs anyway, and says that nothing plays, so it
also runs in tests and on machines without audio.

## A project is a folder of YAML and WAV files

Everything a song needs is in one folder, so it can be moved, shared or
kept in version control like any other. The patch is YAML, which people
read and edit, and which diffs line by line; `serde_yaml` is archived, and
`serde_yaml_ng` is its maintained fork (MIT). The file has a version, so a
newer Trama reads older projects and an older one says it cannot read a
newer file, instead of misreading it.

Loops are WAV files of 32-bit floats, the samples the looper holds as they
are, which every audio editor opens; `hound` (Apache-2.0) writes and reads
them. A file a person put there at another sample rate or bit depth still
loads. The samples samplers play are files too, in `samples/` (see
"Samples belong to the project").

Each module is saved with what was played into it, the pattern or the
level, and not with what it is doing: a project opens stopped, so loading
one never starts a sound by itself.

## Saving never holds up the music

The core and the engine run while a project saves. A clip is copied out of
the engine a piece per block, at most 65 536 frames, so even minutes of
audio never take more than a sliver of a block; the controller allocates
the copy and the processor only fills it. Files are written by a thread
of their own, so the core never waits for the disk, whole to a temporary
file that is then renamed, so a crash or a power cut never leaves half a
file. Opening a project stops the music anyway, so its files are read on
the project's thread, but for the samples: the project reads only what
each one is, and samplers get their sound as a thread of its own decodes
it, since minutes of audio would keep the project from opening.

## A recorder is a module, put where the sound is

Recording is a module like the others, which sends on what reaches it, as
it came, and records it: what passes where it is put is what it records.
Between everything and the sound card's output it records the set as it
is heard; between a synth and the output, that synth; an output connected
to it besides where else it goes is recorded without the recorder being in
the way. Nothing records by itself, as nothing is connected by itself.

A recorder records one point, mono or stereo, so each stem is a recorder
of its own, with its own `record`. Two recorders that one control reaches
start on the same sample, because everything a press brings about reaches
the engine in one batch, which the processor reads in one block; their
takes line up in an audio editor.

## Takes are cut from a tape that never stops

A recorder copies everything it hears to a tape, a lock-free queue read
off the audio thread, and the engine only marks where takes start, pause,
resume and stop. Holding the last minutes, leaving out the pauses and
writing are the reader's, on a thread of its own, where memory and the
disk may take their time; the audio thread does the same work whatever the
takes do. Marks travel in the tape, before the piece that holds their
sample, so a take is cut on the exact sample however late the reader
reads.

What a recorder keeps is held by that reader, in memory taken when the
recorder joins: five minutes unless its settings say otherwise, about 115
MB of stereo at 48 kHz.

Every cut fades over 10 ms, as levels glide, so a take paused in the
middle of a sound does not click.

## A take keeps its controls and its project

Beside its audio, a take keeps every control that reached a module while
it recorded, written as `POST /api/control` takes it, with the frame of
the take it took effect on, and the project's files as they were when it
started. The tapes carry marks where those controls took effect, so the
frames are exact, and a control that came while the take was paused is
where it paused. The log is in the API's own language, so any program that
speaks the API reads it.

## Takes are written at once, and named by their time

A take is material for the project, like a sample: it is written as it is
recorded, whatever autosave says, since minutes of audio cannot wait in
memory for a save. Its folder is named after the local date and time its
sound starts, which is how a musician remembers a take; jiff (MIT) reads
the time zone in Rust, without unsafe code. Takes move with the scratch
project when it is saved as a project and are copied when a project is
saved elsewhere, as samples are; discarding the scratch project removes
them, after asking, like any change.

A WAV file's header counts up to 4 GB, hours of audio: a take that reaches
it goes on in a take of its own, without a cut, rather than stop.

## Presets are copied, and kept by the user

A preset is a module's entry, the same YAML `trama.yaml` has, so anything
a project can say about a module a preset can carry, and any module's
settings can be one. Using a preset copies it into the module: the project
keeps the settings, never the preset's name, so it opens on a computer
that lacks the preset, as a project carries everything it needs.

The user's presets are a library of their own, not a setting of one
computer: they live in the user data folder beside the scratch project,
one file each, which can be copied from one computer to another. Trama
has its own, a bass, a lead and a pad, built into the program; one of the
user's comes before Trama's of the same name, so a user can keep a bass
of their own. The API reads and writes them on its own thread, so the
project's thread never waits for the disk.

A synth, a gain and a keyboard take a preset while they play, since their
settings only change their sound, level or channel. A sequencer's rows or
steps change its grid, a looper's tracks and seconds its memory and its
recordings, and a sampler's rows, columns and mode its pads, so they take a
preset when they are added.

## Renders are compared with recordings

The engine's tests render the synth to WAV files to listen to, and compare
two short renders, sample by sample, with recordings kept in the
repository, so a change that alters the sound by accident fails a test.
A tolerance of -60 dB keeps the recordings small, 16-bit, and the
comparison meaningful; because the blocks sound the same on every
computer, the recordings hold on Linux and macOS alike. A change meant to
alter the sound records them again with `TRAMA_UPDATE_SNAPSHOTS=1`.

## Autosave, and a scratch project that is always saved

Losing a jam to a crash is worse than writing small files often, so a
project saves itself at most a second after a change unless it turns that
off, and the scratch project always does, which is what lets it survive a
crash or a restart. A project with autosave off is one someone wants to
save by hand, as in an editor: leaving it with unsaved changes, or quitting
with the first Ctrl+C, asks first.

The scratch project is a place to try things, not a second project: saving
it in a folder makes it that project, and leaving it any other way empties
it, after asking if it had anything in it. Keeping it would mean a pile of
leftovers behind every project opened from it.

## A project lists its gear

A project says which devices it uses, so it opens on another computer or
with other gear and says what is missing, instead of guessing. `gear.yaml`
is a file of its own beside `trama.yaml`: the patch says what goes where,
the gear says what is plugged in, and moving a project to other gear
changes only the gear. Everything lives in the project, hardware
included; there is no configuration for each computer.

Each device has a name the user chooses, which its connections use, so a
connection never names a model or a port. It is recognised by part of
the name the system gives it, ignoring case, the way `trama doctor` lists
it, because full port names carry numbers that change from one plug to
the next.

A MIDI port has two sides, and devices of a project take them apart: a
synth the output, a MIDI controller the input, a grid both. A synth with
keys is then two devices, one for what it plays and one for what it
sends. A MIDI controller always names its port, and never listens to a
virtual port Trama creates: any port would take in Trama's own synth port,
and Trama would hear its own notes.

The web page lists a piece of gear once, as a person sees it on the desk,
and adds its parts as devices of their own, a box each: a device stays one
kind on one port, and the dialog that places the gear asks which parts to
keep. Which ports and sound card devices make one piece of gear, and which
are the system's plumbing, is decided from what the system says of them,
never from a list of models: on PipeWire, what is on no bus of the
computer is a program's stream, a speaker on the network or a device in
software, and a device with exactly the channels of two or more others at
its address is the whole of a card PipeWire also offers in parts. Of an
output the parts are the gear, each a pair of jacks to play through, and
the whole is plumbing; of an input the whole is the gear, and its parts
are plumbing, because a project opens one input, and only the whole
brings every channel of the card into it.

A missing device is a warning and not an error: the project opens, and
that device's connections do nothing until it appears, so a forgotten
cable never stops a rehearsal. Trama never puts another device in its
place by itself, since the one it would pick may not be the one meant:
`trama replace` does, with a device of the same kind, and every connection
keeps working, because connections name controls by kind. A device the
project does not use is never connected; `trama use` adds it.

A device that restarts, or is plugged out and in, can be back within the
second between two looks at the MIDI ports, under the same name, while
the connections to its old ports are gone. Comparing names cannot see
that, so on Linux Trama also listens to the ALSA sequencer's
announcements, which say when a port ends, through the `alsa` crate that
`midir` already uses (MIT or Apache-2.0), and opens such a device again.
It is never reported missing in between, since nothing was lost for the
person playing.

## A synth keeps the channel it listens on

The MIDI channel a synth listens on is a fact of the synth, set on the
synth itself, and its own keys may send on another one. So the channel
belongs to the synth device, in `gear.yaml`, and not to what plays it:
keyboards and sequencers make their notes on channel 1, and every channel
message leaves for a synth on the channel it listens on. The channel is
set once, where the synth is, and another keyboard or sequencer playing
it needs no setting at all. A synth that plays several parts on several
channels is several devices on one port, one for each channel, so each
connection still says who plays what.

Nothing in MIDI says which channel a synth listens on, so Trama helps
find it: it plays middle C on one channel at a time, from the command
line or the web page, until the person hears it, and that channel is the
synth's. A project written when keyboards and sequencers had a channel
of their own gives it to the synths they play when it opens, so it sounds
as it did.

## The sound card is gear, and another one opens the project again

The sound card is listed with the other devices, as `audio-out` and
`audio-in`, the names its channels already have, so connections do not
change and one command chooses any device. Its output is Trama's clock,
and an engine is made for its sample rate, so another sound card needs
another engine: the project saves what saves itself and opens again with
it, as `load` opens a project, and the music stops. A sound card is looked
for when a project opens and when it is chosen, never by itself in the
middle of a set.

A named output that is not there gives way to the system's default, the
one exception to "Trama never replaces a device": without an output there
is no clock, and nothing plays, not even MIDI. A missing input is missing,
like any device, because opening a microphone no one chose is worse than
silence.

## Learning a connection

`trama connect --learn` connects the next control that moves, so no one
needs to know that a stick is `left_stick_y`. A press counts, and a stick,
trigger or pitch bend wheel moved halfway, so a gamepad resting on a table
does not. A knob counts as soon as it turns: it has no rest to measure
from, and a MIDI controller sends nothing unless someone touches it. An
input shaped like a keyboard takes the first key pressed, and connects
every key of its channel. An
input shaped like a grid needs a zone, which one press cannot say, so it
takes two pads at opposite corners. What is pressed while learning never
reaches the patch, its release included, so learning `clock.play` does not
start the music.

## The API is HTTP and a WebSocket on localhost

Requests are HTTP with JSON, which browsers, `curl` and any language
speak. Changes come over a WebSocket, which browsers have and which pushes
them as they happen instead of being asked again and again. The port is
8726, "TRAM" on a phone's keypad; `--port` picks another when it is taken.

The API runs on axum, the most maintained of Rust's HTTP servers, with
WebSockets built in, on a tokio runtime of one thread. Async code stays
inside the API's thread: the rest of Trama keeps its threads and
channels. Commands use ureq, a blocking HTTP client without TLS, since
they only talk to localhost. All three are MIT or Apache-2.0.

## Clients get a snapshot, then every change

A client that connects gets the whole status first and every change after
it. The project's thread puts both in the client's queue, in the order
they happened, so a client never misses a change between the two or sees
one twice. A client that falls 4096 changes behind is dropped rather than
waited for: a phone on a slow network must never slow the core, and it
reconnects to a fresh snapshot. Opening another project sends every client
a new snapshot, rather than a change for everything that went and came.
Lights and MIDI are for devices, and there are many of them, so clients get
what modules show instead: transport, steps, playheads.

## Pages of other sites cannot drive Trama

Listening on localhost keeps other computers out, but not the web pages
open in the user's browser, which can send requests to localhost. One
could start the transport, or turn up a gain. So the server answers only requests whose `Host` is
localhost with its port, which defeats a site that points its own name at
this computer, and refuses any `Origin` other than its own pages. Controls
must be JSON, which a page of another site cannot post without the
browser asking first, and the server never says yes. Trama's own page may
not be framed by another site, which could trick a click on it, and loads
and talks to nothing but this server.

## The web page is one more client, built into the program

The page is plain HTML, CSS and JavaScript, embedded in the `trama`
binary, so there is nothing to install or build, and it is always the page
of the server that serves it. It works on any screen with a browser, and
keeping it a client of the same API as the commands keeps Trama usable
with no screen at all. It draws what the changes WebSocket says and asks
the API for everything else: the server decides, refuses with its reason,
and the page shows it, so nothing the core knows is written twice. It
replaces the status in plain text at the server's address, which `trama
status` prints.

The API gives the page what it would otherwise have to work out: each
connection in parts as well as its text, what each device offers as its
adapter knows it, and each kind of module with its settings, their ranges
and their defaults.

## A design system of tokens and Custom Elements

Trama's design system is one set of tokens (`tokens.css`) and one set of
parts, each a native Custom Element in its own ES module, served by the
program under `/design` like the page itself. The browser loads them as
they are, so there is still nothing to install or build, and `cargo deny`
stays the only licence check. A framework would help little: dragging boxes and
drawing cables stay imperative code either way. The parts keep their
styles in shadow roots, so a page's CSS cannot break them, and they read
every colour and size from the tokens, so a theme is one set of values.
Its typefaces, DM Sans, DM Mono and Carlito, are bundled under the SIL
Open Font License, so the page looks the same on every computer and needs
nothing from the network.

Their look follows one rule: what is touched is an object, round, raised
and lit; what is read is drawn, thin lavender lines on squared paper or
frosted glass. Both share the ink, the lights, the radii and the type, so
they feel related without looking the same. Every colour is given for a
light and a dark theme, and a line that can be touched has 3:1 contrast
in both. The page at `/design` shows every part in each of its states, so
a change is checked on the real thing rather than on a picture.

## The page is built from the parts, in layers of modules

The page draws with the design system's parts and adds only layout and the
few things that live inside them, so it looks like the design page and a
change to a part reaches it with nothing else to do. Its JavaScript is ES
modules the browser loads as they are, in four layers that each use only
those below: helpers that know nothing of Trama, what the page knows and
works out with no DOM, what it asks the server, and what it draws and
what the person does. The rules of the patch, such as which jacks can
meet, stay apart from the drawing, so each file reads on its own and a
new view uses them without copying them. A store says what changed once
per turn of the browser, and each view draws again from it with markup
that is put in only when it changed; that is all a framework would bring
here, without a build or a download.

The theme follows the system unless the person picks light or dark in the
settings. The choice is kept by the browser and not in `settings.yaml`:
it belongs to the screen the page is on, and two browsers on one computer
can differ.

## The detail rises over what is selected, and Undo is the page's

The detail of what is selected sits at the top of the view, over it, with
a line from it, so the eye goes from the box to what it says and nothing
covers the box. When a box sits too high for that, the sheet goes beside
it rather than over it.

Removing a module or disconnecting cables happens at once, with an Undo,
rather than behind a question: it is quicker, and a slip costs one click.
The server keeps no history, so the page keeps what goes, as the requests
that make it again, before it asks the server to remove it, and Undo sends
them. A module's settings come from `GET /api/modules/<module>`, which
answers what a preset keeps, so Undo and Duplicate give back its settings
but not a looper's recordings or a sampler's samples. A device is not put
back that way, since what describes it in `gear.yaml` is not the page's to
keep, so removing one asks first.

A problem shows where it is: a module with no clock, a device that is not
plugged in, or a warning that names a box lights that box red, and its
detail says what is wrong and offers the fix. The server's warnings are
sentences, so the page tells which box one is about from the name it
starts with, or the box it says it is of; the warnings about no box stay
at the foot of the panel.

## Placing adds at once, and settings change afterwards

A row dropped on the canvas adds its module or gear at once, with its
defaults and a name of its own, rather than behind a form: the box is
there to connect straight away, and what needs changing is changed on it,
in its detail and on its name, where it stays to be changed again. A
module's settings change in one step, `POST /api/configure`, whatever the
kind: a kind that takes a preset while it plays takes them so, and any
other is added again with them under its name, keeping what was played
into it and the connections it still takes. A name changes in one step
too, `POST /api/rename`, and a module keeps its state and its engine
half, since its connections, its place and its gear entry all follow the
name.

A part of a piece of gear is named after the gear and what it is to
Trama, never what the gear calls its port: a synth's one USB port is a
`midi-controller` and a `midi-synth`, two boxes, `my-synth-midi-in` and
`my-synth-midi-out`, MIDI in and out as Trama sees them, since a
synth's own label says "MIDI Out" for both. Gear with an adapter is one
box, the adapter's, since what the adapter knows of it is everything the
box needs; its other ports are for other programs, and the finder still
lists them.

## One finder for everything, ranked on the page

Placing a module or a device, opening a project, changing a setting and
doing an action all start from one finder, ⌘K, rather than from a dialog
or a button each: the page has fewer controls to learn, and anything is a
few letters away. It replaces the dialogs that added a module or a device,
and the Arrange button. The page ranks the results itself as the person
types: every list is short and already in the store, so a request per key
would only add a delay. What was chosen lately is kept by the browser,
like the theme, since it belongs to the person at that screen.

⌘↵ connects what the finder places to what is selected, so a patch can be
built from the keyboard alone. Between two boxes it makes the cable a
person would most often draw, the first of notes, audio and clock that one
sends and the other takes, by the same rules as a drag; it never picks a
device's control, which only the person can say.

Each kind of module says what it does and has its jacks in
`GET /api/kinds`. The jacks come from the core, from a module of that kind
made with the default settings, so the page draws a kind's face before it
is placed without writing its ports twice. A project's preview comes from
`GET /api/sketch`, which reads its files and opens nothing, so looking at
a project never stops the one that plays.

## The canvas is part of the project

Where each box sits on the page's canvas is saved in `trama.yaml`, so
every page shows the same canvas, it travels with the project, and it
diffs with the rest of the patch. Moving a box is a change like any other.
The page browses the folders of the computer the server runs on through
the API, since a browser gives a page no paths.

The zoom is not: it belongs to the screen, as the theme does, and two
pages can look at one patch at different zooms. The page scales the boxes
and cables together and keeps every place in the canvas's own units, so a
box moved at 50% lands where it would at 100%, and the saved layout never
depends on a zoom.

## Recent projects belong to the computer

The projects opened or saved lately are kept in `settings.yaml`, with the
block size, rather than in the browser or in a project: they are folders
on the computer the server runs on, every page and command of that
computer shares them, and a project does not know which others were open
before it. The server adds to the list when a load or a save works, so a
project opened from a command is as recent as one opened from the page.

## The main clock says its sixteenth note

The page follows the main clock's bar with sixteen lights, so the engine
tells which sixteenth note a clock is on, every 6 pulses, as it tells a
sequencer's steps. It is a change a client sees, like a playhead, and not
a light of a device. The page draws what the change says and counts
nothing itself, so a page that joins late, or a slow one, never drifts
from the music.

## Touch is a pointer, and 44 px

A finger works the canvas the way a mouse does: the page takes every touch
on it, so one finger drags a box, a cable or the background, and two pinch
to zoom. A second finger lets go of what the first one was dragging,
rather than doing both. What a finger presses grows to 44 px on a coarse
pointer, the parts' own size for touch, and a fine pointer keeps the
denser layout.

## Commands press and turn what a control would

The page and a connected control reach a module's inputs through the same
request, `POST /api/control`. `trama press` and `trama set` send it too, so
a project plays from a terminal with no controller and no page: the
example monitor project is turned up with them.

## The examples do not save themselves

The example projects live in the repository with autosave off, so playing
one never changes the files git tracks, and `fake_gear` finds the
sequencer's pattern empty every time. `trama save <folder>` keeps a copy,
which `trama autosave on` lets save itself.

## One server at a time, found through a lock

Two servers would fight over the sound card, the controllers and the
scratch project. The server holds a lock file in the user data folder,
locked by the system, so a crash releases it and a stale file never
blocks the next start. The file also holds the port, so commands find
the server on any port without being told, and a second server can say
where the first one is.

## cpal's native PipeWire backend on Linux

PipeWire is the sound server of most current Linux desktops, and talking
to it directly avoids an extra ALSA layer. cpal falls back to ALSA when
PipeWire is not running. Building it needs PipeWire's development files and
libclang (the README lists the packages).

## Code and docs in English

It is the common language of Rust and open source, so anyone can read and
contribute.

## The repository describes the present

Code, comments and docs say what Trama is, not what it will be. Plans live
in GitHub issues, where they can change without leaving stale text behind.
`scripts/check-docs.sh` and the Claude Code hooks in `.claude/settings.json`
check the words that usually break this rule.
