// SPDX-License-Identifier: GPL-3.0-or-later

// Trama's web page: one more client of the server, like the command line.
// It keeps a copy of what the changes WebSocket says (a snapshot, then
// every change) and draws it; everything it changes goes through the API,
// and whatever the server refuses comes back with its reason. The page
// decides nothing the server decides: it only draws.

'use strict';

{
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
  const esc = (text) => String(text).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const KIND = { audio: 'var(--audio)', control: 'var(--control)', notes: 'var(--notes)', clock: 'var(--clock)', lights: 'var(--lights)', midi: 'var(--notes)' };
  const ZONES = ['#74c0fc', '#8ce99a', '#ffc078', '#e599f7', '#ffe066', '#ffa8a8', '#63e6be', '#b197fc', '#a5d8ff', '#d8f5a2'];
  const SOUND_CARD = ['audio-in', 'audio-out'];
  const LEARN_SECONDS = 30;
  const BOX_WIDTH = 230;

  const world = $('#world');
  const boxes = $('#boxes');
  const wires = $('#wires');
  const drawing = $('#drawing');
  const side = $('#side');
  const stage = $('#stage');

  // What the server said last.
  const S = {
    project: { folder: null, unsaved: false, autosave: true },
    card: null,
    modules: new Map(), // name -> { name, kind, ports: { inputs, outputs } | null }
    devices: new Map(), // name -> DeviceInfo
    connections: [],
    layout: new Map(), // name -> { x, y }
    transport: new Map(), // clock -> { playing, bpm }
    playhead: new Map(),
    warnings: [],
  };
  // What only this page knows.
  const V = {
    selected: null,
    zone: null,
    learning: null,
    unfolded: new Set(),
    picked: { sends: [], receives: [] }, // rows chosen with Shift, in the order they were chosen
    typed: new Map(), // device -> points typed for a MIDI controller
    arranged: new Map(), // where unplaced boxes go
    live: false,
  };

  // ---------- the API ----------

  async function call(method, path, body) {
    const response = await fetch(path, {
      method,
      headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (response.status === 204) return null;
    const answer = await response.json().catch(() => null);
    if (!response.ok) {
      const error = new Error((answer && answer.error) || `${response.status} ${response.statusText}`);
      error.unsaved = Boolean(answer && answer.unsaved);
      throw error;
    }
    return answer;
  }
  const get = (path) => call('GET', path);
  const post = (path, body) => call('POST', path, body ?? {});

  // Sends a request, and says why when it is refused.
  async function attempt(work) {
    try {
      return await work();
    } catch (error) {
      toast(error.message, true);
      return undefined;
    }
  }

  function toast(text, bad) {
    const element = $('#toast');
    element.textContent = text;
    element.className = bad ? 'bad' : '';
    element.hidden = false;
    clearTimeout(toast.timer);
    toast.timer = setTimeout(() => { element.hidden = true; }, bad ? 5500 : 3000);
  }

  // ---------- changes ----------

  function watch() {
    const socket = new WebSocket(`ws://${location.host}/api/changes`);
    socket.onmessage = (message) => {
      const event = JSON.parse(message.data);
      if (event.snapshot) snapshot(event.snapshot);
      else if (event.change) change(event.change);
    };
    socket.onopen = () => setLive(true);
    socket.onclose = () => {
      setLive(false);
      setTimeout(watch, 1000);
    };
  }

  function setLive(live) {
    V.live = live;
    const element = $('#live');
    element.textContent = live ? '● live' : '● reconnecting…';
    element.className = live ? '' : 'off';
  }

  function snapshot(status) {
    S.project = status.project;
    S.card = status.sound_card || null;
    S.modules = new Map(status.modules.map((m) => [m.name, { ...m, ports: null }]));
    S.devices = new Map(status.devices.map((d) => [d.name, d]));
    S.connections = status.connections;
    S.layout = new Map((status.layout || []).map((p) => [p.name, { x: p.x, y: p.y }]));
    S.transport = new Map();
    S.playhead = new Map();
    S.warnings = status.warnings;
    for (const change of status.state) state(change);
    V.selected = null;
    V.zone = null;
    V.picked = { sends: [], receives: [] };
    V.arranged = new Map();
    render();
    Promise.all([...S.modules.keys()].map(fetchPorts)).then(() => {
      V.arranged = new Map();
      render();
    });
  }

  async function fetchPorts(name) {
    try {
      const ports = await get(`/api/ports/${encodeURIComponent(name)}`);
      const module = S.modules.get(name);
      if (module) module.ports = { inputs: ports.inputs, outputs: ports.outputs };
    } catch (error) {
      // A module removed meanwhile has no ports to show.
    }
  }

  // What modules show: the transport, steps and playheads.
  function state(change) {
    if (change.transport) {
      const { clock, playing, bpm } = change.transport;
      const was = S.transport.get(clock);
      S.transport.set(clock, { playing, bpm });
      if (was && was.playing && !playing) for (const name of S.playhead.keys()) S.playhead.set(name, null);
      return true;
    }
    if (change.playhead) {
      S.playhead.set(change.playhead.module, change.playhead.step);
      paintPlayheads();
      return 'playhead';
    }
    return false;
  }

  function change(change) {
    const shown = state(change);
    if (shown === 'playhead') return;
    if (shown) return render();
    if (change.project) S.project = change.project;
    else if (change.module_added) {
      const { name, kind } = change.module_added;
      S.modules.set(name, { name, kind, ports: null });
      fetchPorts(name).then(render);
    } else if (change.module_removed) {
      S.modules.delete(change.module_removed.name);
      S.layout.delete(change.module_removed.name);
    } else if (change.connected) {
      learnConnections([change.connected.connection]);
    } else if (change.disconnected) {
      const gone = change.disconnected.connection.text;
      S.connections = S.connections.filter((c) => c.text !== gone);
    } else if (change.device) {
      S.devices.set(change.device.name, change.device);
    } else if (change.device_removed) {
      S.devices.delete(change.device_removed.name);
      S.layout.delete(change.device_removed.name);
    } else if (change.layout) {
      const { name, x, y } = change.layout;
      S.layout.set(name, { x, y });
    }
    if (change.connected || change.disconnected || change.device || change.device_removed || change.module_added || change.module_removed) {
      refreshWarnings();
    }
    render();
  }

  // A connection told twice, by an answer and by a change, is kept once.
  function learnConnections(made) {
    for (const connection of made) {
      if (!S.connections.some((c) => c.text === connection.text)) S.connections.push(connection);
    }
  }

  // Warnings are in the status, not in the changes.
  function refreshWarnings() {
    clearTimeout(refreshWarnings.timer);
    refreshWarnings.timer = setTimeout(async () => {
      try {
        S.warnings = (await get('/api/status')).warnings;
        renderTop();
      } catch (error) {
        // The next change asks again.
      }
    }, 300);
  }

  // ---------- points ----------

  const ownerOf = (text) => text.slice(0, text.indexOf('.'));
  const partOf = (text) => text.slice(text.indexOf('.') + 1);
  const isDevice = (name) => S.devices.has(name) || SOUND_CARD.includes(name);

  // The sound card's sides are boxes too, even when gear.yaml names neither.
  function deviceList() {
    const list = [...S.devices.values()];
    const used = new Set(S.connections.flatMap((c) => [c.from.of, c.to.of]));
    const sides = [['audio-in', 'audio-input'], ['audio-out', 'audio-output']];
    for (const [name, kind] of sides) {
      if (S.devices.has(name) || (name === 'audio-in' && !used.has(name))) continue;
      list.push({
        name,
        kind,
        looks_for: name === 'audio-out' ? "the system's default output" : "the system's default input",
        connected: S.card ? (name === 'audio-out' ? S.card.name : S.card.input && S.card.input.name) || null : null,
        offers: { channels: name === 'audio-out' ? (S.card ? S.card.channels : 2) : (S.card && S.card.input ? S.card.input.channels : 2) },
      });
    }
    return list;
  }
  const deviceInfo = (name) => deviceList().find((d) => d.name === name);
  const isLive = (device) => device.kind === 'audio-output' || Boolean(device.connected);

  function portOf(module, port, side) {
    const found = S.modules.get(module);
    if (!found || !found.ports) return null;
    return found.ports[side].find((p) => p.name === port) || null;
  }
  function lightsOf(module) {
    const found = S.modules.get(module);
    if (!found || !found.ports) return new Set();
    return new Set(found.ports.outputs.filter((p) => p.kind === 'lights').map((p) => p.name));
  }

  // Ports shown together, as one row, until unfolded.
  function groupOf(module, port, side) {
    const found = S.modules.get(module);
    if (!found || !found.ports) return null;
    const ports = found.ports[side];
    if (port.kind === 'audio' && ports.filter((p) => p.kind === 'audio').length > 4) return side === 'inputs' ? 'audio in' : 'audio out';
    const valued = ports.filter((p) => p.kind === 'control' && p.span && !p.grid);
    if (side === 'inputs' && port.kind === 'control' && port.span && !port.grid && valued.length > 6) return 'settings';
    return null;
  }
  function inAnchor(module, port) {
    const definition = portOf(module, port, 'inputs');
    const group = definition && groupOf(module, definition, 'inputs');
    return group && !V.unfolded.has(`${module}:${group}`) ? `group-in:${module}:${group}` : `in:${module}.${port}`;
  }
  function outAnchor(module, port) {
    const definition = portOf(module, port, 'outputs');
    const group = definition && groupOf(module, definition, 'outputs');
    return group && !V.unfolded.has(`${module}:${group}`) ? `group-out:${module}:${group}` : `out:${module}.${port}`;
  }

  function cells(part) {
    switch (part.is) {
      case 'pads': return { rows: part.rows, columns: part.columns };
      case 'pad': return { rows: [part.row, part.row], columns: [part.column, part.column] };
      case 'row-buttons': return { beside: part.rows };
      case 'row-button': return { beside: [part.row, part.row] };
      default: return null;
    }
  }

  // The points of a device that connections use, sorted as they are written.
  function devicePoints(device) {
    const sources = new Map();
    const sinks = [];
    const channels = (device.offers && device.offers.channels) || 0;
    if (device.kind === 'audio-input') for (let c = 1; c <= channels; c++) sources.set(`${device.name}.${c}`, null);
    else if (device.kind === 'audio-output') for (let c = 1; c <= channels; c++) sinks.push(`${device.name}.${c}`);
    else if (device.kind === 'midi-synth') sinks.push(`${device.name}.midi`);
    else {
      for (const c of S.connections) {
        if (c.from.of === device.name) sources.set(c.from.text, c.from);
        if (c.to.of === device.name && !isDevice(c.from.of)) sources.set(c.to.text, c.to);
      }
    }
    const rank = (point) => {
      const is = point ? point.is : '';
      return ['pads', 'pad', 'row-buttons', 'row-button', 'keys', 'key', 'knob', 'bend', 'control'].indexOf(is);
    };
    const sorted = [...sources.entries()].sort((a, b) => rank(a[1]) - rank(b[1]) || a[0].localeCompare(b[0], undefined, { numeric: true }));
    return { sources: sorted, sinks };
  }
  function zoneColours(device) {
    const colours = new Map();
    let index = 0;
    for (const [text, point] of devicePoints(device).sources) if (point && cells(point)) colours.set(text, ZONES[index++ % ZONES.length]);
    return colours;
  }

  function describe(text) {
    const connection = S.connections.find((c) => c.from.text === text || c.to.text === text);
    const point = connection && (connection.from.text === text ? connection.from : connection.to);
    const zone = V.zone && zoneText() === text ? zonePart() : point;
    if (!zone) return isDevice(ownerOf(text)) ? 'a control of a device' : 'a port of a module';
    switch (zone.is) {
      case 'pads': return `a zone: the pads of rows ${zone.rows[0]} to ${zone.rows[1]}, columns ${zone.columns[0]} to ${zone.columns[1]}`;
      case 'pad': return `the pad in row ${zone.row}, column ${zone.column}`;
      case 'row-buttons': return `the buttons beside rows ${zone.rows[0]} to ${zone.rows[1]}`;
      case 'row-button': return `the button beside row ${zone.row}`;
      case 'keys': return `keys ${zone.notes[0]} to ${zone.notes[1]} on MIDI channel ${zone.channel}`;
      case 'key': return `key ${zone.note} on MIDI channel ${zone.channel}`;
      case 'knob': return `control change ${zone.number} on MIDI channel ${zone.channel}`;
      case 'bend': return `the pitch bend wheel on MIDI channel ${zone.channel}`;
      case 'midi': return "the device's MIDI input: notes and MIDI clock";
      case 'channel': return `channel ${zone.channel} of the sound card`;
      case 'control': return `the control called ${zone.name}`;
      default: return `${zone.port}, a port of ${ownerOf(text)}`;
    }
  }

  // ---------- cables ----------

  function cables() {
    const found = new Map();
    const paired = new Set();
    const C = S.connections;
    for (const c of C) {
      if (paired.has(c)) continue;
      const fromDevice = isDevice(c.from.of);
      const toDevice = isDevice(c.to.of);
      let a, b, kind, lit = false, lightOnly = false, missing = false;
      if (fromDevice && !toDevice) {
        a = `device:${c.from.text}`;
        b = inAnchor(c.to.of, c.to.port);
        kind = (portOf(c.to.of, c.to.port, 'inputs') || { kind: 'control' }).kind;
        const back = C.find((x) => x.from.text === c.to.text && x.to.text === c.from.text);
        if (back) { paired.add(back); lit = true; }
        const device = deviceInfo(c.from.of);
        missing = Boolean(device) && !isLive(device);
      } else if (!fromDevice && toDevice) {
        const output = portOf(c.from.of, c.from.port, 'outputs');
        const isLight = output ? output.kind === 'lights' : !['midi', 'channel'].includes(c.to.is);
        const device = deviceInfo(c.to.of);
        missing = Boolean(device) && !isLive(device);
        if (isLight) {
          if (C.some((x) => x.from.text === c.to.text && x.to.text === c.from.text)) continue;
          a = `device:${c.to.text}`;
          b = inAnchor(c.from.of, c.from.port);
          kind = 'lights';
          lightOnly = true;
        } else {
          a = outAnchor(c.from.of, c.from.port);
          b = `sink:${c.to.text}`;
          kind = output ? output.kind : 'notes';
        }
      } else if (fromDevice && toDevice) {
        a = `device:${c.from.text}`;
        b = `sink:${c.to.text}`;
        kind = 'audio';
      } else {
        a = outAnchor(c.from.of, c.from.port);
        b = inAnchor(c.to.of, c.to.port);
        kind = (portOf(c.from.of, c.from.port, 'outputs') || { kind: 'audio' }).kind;
      }
      const key = [a, b, kind, lit, lightOnly].join('|');
      if (!found.has(key)) found.set(key, { key, a, b, kind, lit, lightOnly, missing, connections: [] });
      found.get(key).connections.push(c);
    }
    return [...found.values()];
  }
  function cableOf(text) {
    return cables().find((w) => w.connections.some((c) => c.text === text)) ||
      cables().find((w) => w.lit && w.connections.some((c) => S.connections.some((x) => x.text === text && x.from.text === c.to.text && x.to.text === c.from.text)));
  }

  // ---------- drawing ----------

  function anchors() {
    const origin = world.getBoundingClientRect();
    const found = new Map();
    for (const element of $$('[data-anchor]', world)) {
      const r = element.getBoundingClientRect();
      found.set(element.dataset.anchor, { x: r.left + r.width / 2 - origin.left, y: r.top + r.height / 2 - origin.top });
    }
    return found;
  }
  function curve(p, q) {
    const dx = Math.max(50, Math.abs(q.x - p.x) * 0.45) + (q.x < p.x ? 140 : 0);
    return [p, { x: p.x + dx, y: p.y }, { x: q.x - dx, y: q.y }, q];
  }
  const pathOf = ([a, b, c, d]) => `M${a.x},${a.y} C${b.x},${b.y} ${c.x},${c.y} ${d.x},${d.y}`;

  function drawWires() {
    const found = anchors();
    const selected = V.selected && V.selected.type === 'cable' ? cableOf(V.selected.text) : null;
    let svg = '';
    for (const w of cables()) {
      const p = found.get(w.a);
      const q = found.get(w.b);
      if (!p || !q) continue;
      const points = curve(p, q);
      const d = pathOf(points);
      const count = w.connections.length;
      const width = (w.lightOnly ? 1.6 : 2.4) + Math.min(count - 1, 6) * 0.8;
      const middle = {
        x: 0.125 * points[0].x + 0.375 * points[1].x + 0.375 * points[2].x + 0.125 * points[3].x,
        y: 0.125 * points[0].y + 0.375 * points[1].y + 0.375 * points[2].y + 0.125 * points[3].y,
      };
      svg += `<g class="${w.missing ? 'missing' : ''} ${selected && selected.key === w.key ? 'on' : ''}" data-cable="${esc(w.connections[0].text)}">`
        + `<path class="hit" d="${d}"/><path class="line" d="${d}" stroke="${KIND[w.kind] || KIND.control}" stroke-width="${width}" ${w.lightOnly ? 'stroke-dasharray="3 4"' : ''}/>`
        + (w.lit ? `<path class="lit" d="${d}"/>` : '')
        + (count > 1 ? `<text x="${middle.x}" y="${middle.y - 6}" text-anchor="middle">×${count}</text>` : '')
        + '</g>';
    }
    wires.innerHTML = svg;
  }
  let drawQueued = false;
  function queueDraw() {
    if (drawQueued) return;
    drawQueued = true;
    requestAnimationFrame(() => { drawQueued = false; drawWires(); });
  }

  function placeOf(name) {
    return S.layout.get(name) || V.arranged.get(name) || { x: 20, y: 20 };
  }

  // Columns: devices that send, modules by how far from a device they
  // are, devices that receive. Only boxes without a place of their own.
  function arrange(all) {
    const heights = new Map($$('.box', boxes).map((b) => [b.dataset.box, b.offsetHeight]));
    const depth = new Map();
    const feeds = (name) => S.connections.filter((c) => c.to.of === name && S.modules.has(c.from.of) && c.from.of !== name).map((c) => c.from.of);
    const depthOf = (name, seen) => {
      if (depth.has(name)) return depth.get(name);
      if (seen.has(name)) return 0;
      seen.add(name);
      const sources = feeds(name);
      const found = sources.length ? 1 + Math.max(...sources.map((s) => depthOf(s, seen))) : 0;
      depth.set(name, found);
      return found;
    };
    for (const name of S.modules.keys()) depthOf(name, new Set());
    const deepest = Math.max(0, ...depth.values());
    const columns = Array.from({ length: deepest + 3 }, () => []);
    for (const device of deviceList()) {
      const receives = device.kind === 'midi-synth' || device.kind === 'audio-output';
      columns[receives ? deepest + 2 : 0].push(device.name);
    }
    for (const name of S.modules.keys()) columns[1 + depth.get(name)].push(name);
    const places = new Map();
    let x = 20;
    for (const column of columns.filter((c) => c.length)) {
      let y = 20;
      for (const name of column) {
        places.set(name, { x, y });
        y += (heights.get(name) || 200) + 28;
      }
      x += BOX_WIDTH + 90;
    }
    if (all) return places;
    V.arranged = places;
    return places;
  }

  function render() {
    renderTop();
    renderBoxes();
    const unplaced = [...S.modules.keys(), ...deviceList().map((d) => d.name)].some((n) => !S.layout.has(n) && !V.arranged.has(n));
    if (unplaced) {
      arrange(false);
      renderBoxes();
    }
    drawWires();
    renderSide();
  }

  function renderTop() {
    const project = S.project;
    $('#project').textContent = project.folder || 'scratch project';
    $('#unsaved').hidden = !project.unsaved;
    $('#autosave').checked = project.autosave;
    $('#autosave').disabled = !project.folder;
    $('#close').disabled = !project.folder;
    const clock = S.transport.get('clock') || { playing: false, bpm: 120 };
    $('#play').textContent = clock.playing ? '■ Stop' : '▶ Play';
    if (document.activeElement !== $('#bpm')) $('#bpm').value = clock.bpm;
    const card = S.card;
    $('#card').textContent = card ? `${card.name} · ${card.sample_rate / 1000} kHz${card.block_size ? ` · ${card.block_size} frames` : ''} · out ${card.channels}${card.input ? ` · in ${card.input.channels}` : ''}` : 'no sound card: nothing plays';
    const warnings = $('#warnings');
    warnings.hidden = S.warnings.length === 0;
    warnings.textContent = `⚠ ${S.warnings.length} warning${S.warnings.length === 1 ? '' : 's'}`;
  }

  function renderBoxes() {
    boxes.innerHTML = deviceList().map(deviceBox).join('') + [...S.modules.values()].map(moduleBox).join('');
    let width = 900;
    let height = 700;
    for (const element of boxes.children) {
      width = Math.max(width, element.offsetLeft + element.offsetWidth + 160);
      height = Math.max(height, element.offsetTop + element.offsetHeight + 160);
    }
    world.style.width = `${width}px`;
    world.style.height = `${height}px`;
    for (const svg of [wires, drawing]) {
      svg.setAttribute('width', width);
      svg.setAttribute('height', height);
    }
  }

  const selectedPoint = () => (V.selected && V.selected.point) || null;
  const pickedClass = (point, side) => (V.picked[side].includes(point) ? ' picked' : '');

  function inputRow(module, port, lights) {
    const point = `${module.name}.${port.name}`;
    const tags = [];
    if (port.grid) tags.push(`${port.grid[0]}×${port.grid[1]}`);
    if (port.keyboard) tags.push('keys');
    if (port.span) tags.push(port.span.replace('..', '…'));
    if (!port.several) tags.push('one');
    if (lights.has(port.name)) tags.push('light');
    const needsClock = port.kind === 'clock' && !S.connections.some((c) => c.to.text === point);
    const classes = ['row', 'in', selectedPoint() === point ? 'on' : '', V.learning && V.learning.to === point ? 'learning' : '', pickedClass(point, 'receives')].join(' ');
    return `<div class="${classes}" data-receives="${esc(point)}"><i class="dot${needsClock ? ' need' : ''}" data-anchor="in:${esc(point)}" style="--kind:${KIND[port.kind]}"></i>`
      + `<span class="name">${esc(port.name)}</span>${tags.map((t) => `<span class="tag">${esc(t)}</span>`).join('')}`
      + (needsClock ? '<span class="need">needs a clock: does not play</span>' : '') + '</div>';
  }
  function outputRow(module, port) {
    const point = `${module.name}.${port.name}`;
    return `<div class="row out ${selectedPoint() === point ? 'on' : ''}${pickedClass(point, 'sends')}" data-sends="${esc(point)}"><span class="tag">${esc(port.kind)}</span><span class="name">${esc(port.name)}</span><i class="dot" data-anchor="out:${esc(point)}" style="--kind:${KIND[port.kind]}"></i></div>`;
  }
  function groupRows(module, group, ports, side, lights) {
    const key = `${module.name}:${group}`;
    const open = V.unfolded.has(key);
    const anchor = open ? '' : `data-anchor="group-${side === 'inputs' ? 'in' : 'out'}:${esc(key)}"`;
    const dot = `<i class="dot ${open ? 'folded' : ''}" ${anchor} style="--kind:${KIND[ports[0].kind]}"></i>`;
    // A folded group of audio is one end for a cable that carries all of it.
    const whole = !open && ports[0].kind === 'audio' ? ` data-group-${side === 'inputs' ? 'receives' : 'sends'}="${esc(key)}"` : '';
    const head = `<div class="row ${side === 'inputs' ? 'in' : 'out'}" data-fold="${esc(key)}"${whole}>${side === 'inputs' ? dot : ''}<span class="name">${open ? '▾' : '▸'} ${esc(group)}</span><span class="tag">×${ports.length}</span>${side === 'outputs' ? dot : ''}</div>`;
    return head + (open ? ports.map((p) => (side === 'inputs' ? inputRow(module, p, lights) : outputRow(module, p))).join('') : '');
  }

  function moduleViz(module) {
    if (module.kind === 'clock') {
      const clock = S.transport.get(module.name) || { playing: false, bpm: 120 };
      return `<div class="viz"><b>${clock.playing ? '▶ playing' : '■ stopped'}</b> · ${clock.bpm} BPM${module.name === 'clock' ? ' · the main clock' : ''}</div>`;
    }
    if (module.kind === 'step-sequencer') {
      return `<div class="viz" data-playhead="${esc(module.name)}">${playheadText(module.name)}</div>`;
    }
    return '';
  }

  function moduleBox(module) {
    const place = placeOf(module.name);
    let rows = '';
    if (module.ports) {
      const lights = lightsOf(module.name);
      const groups = new Map();
      for (const side of ['inputs', 'outputs']) {
        for (const port of module.ports[side]) {
          if (side === 'outputs' && port.kind === 'lights') continue;
          const group = groupOf(module.name, port, side);
          if (group) {
            const key = `${side}|${group}`;
            if (!groups.has(key)) groups.set(key, []);
            groups.get(key).push(port);
            continue;
          }
          rows += side === 'inputs' ? inputRow(module, port, lights) : outputRow(module, port);
        }
        for (const [key, ports] of groups) {
          const [groupSide, group] = key.split('|');
          if (groupSide === side) rows += groupRows(module, group, ports, side, lights);
        }
      }
    }
    const on = V.selected && V.selected.box === module.name ? ' on' : '';
    return `<div class="box module${on}" data-box="${esc(module.name)}" style="left:${place.x}px;top:${place.y}px">`
      + `<div class="head" data-drag="${esc(module.name)}"><b>${esc(module.name)}</b><span class="kind">${esc(module.kind)}</span></div>`
      + `${moduleViz(module)}<div class="ports">${rows || '<div class="row quiet">…</div>'}</div></div>`;
  }

  function padsViz(device) {
    const size = device.offers && device.offers.pads;
    if (!size) return '';
    const colours = zoneColours(device);
    const areas = [...colours.entries()].map(([text, colour]) => {
      const connection = S.connections.find((c) => c.from.text === text || c.to.text === text);
      const point = connection.from.text === text ? connection.from : connection.to;
      return [cells(point), colour];
    });
    const padColour = (r, c) => (areas.find(([z]) => z.rows && r >= z.rows[0] && r <= z.rows[1] && c >= z.columns[0] && c <= z.columns[1]) || [])[1] || '';
    const besideColour = (r) => (areas.find(([z]) => z.beside && r >= z.beside[0] && r <= z.beside[1]) || [])[1] || '';
    let html = `<div class="pads" style="--columns:${size.columns}">`;
    for (let r = size.rows; r >= 1; r--) {
      for (let c = 1; c <= size.columns; c++) {
        const colour = padColour(r, c);
        html += `<i data-pad="${esc(device.name)}|${r}|${c}" class="${inZone(device.name, r, c, false) ? 'chosen' : ''}" style="${colour ? `background:${colour}` : ''}" title="pad:${r},${c}"></i>`;
      }
      const colour = besideColour(r);
      html += `<i class="beside ${inZone(device.name, r, 0, true) ? 'chosen' : ''}" data-pad="${esc(device.name)}|${r}|beside" style="${colour ? `background:${colour}` : ''}" title="row_button:${r}"></i>`;
    }
    return `${html}</div><div class="chips">drag across pads to mark a zone</div>`;
  }

  function deviceBox(device) {
    const missing = !isLive(device);
    const { sources, sinks } = devicePoints(device);
    const place = placeOf(device.name);
    const colours = device.offers && device.offers.pads ? zoneColours(device) : new Map();
    const audio = device.kind === 'audio-input';
    const sourceRow = (text, pending) => `<div class="row out ${selectedPoint() === text ? 'on' : ''}${pending ? ' pending' : ''}${pickedClass(text, 'sends')}" data-sends="${esc(text)}">`
      + (colours.get(text) ? `<span class="swatch" style="background:${colours.get(text)}"></span>` : '')
      + `<span class="name">${esc(partOf(text))}</span>${pending ? '<span class="tag">new: drag me</span>' : ''}`
      + `<i class="dot" data-anchor="device:${esc(text)}" style="--kind:${audio ? KIND.audio : KIND.control}"></i></div>`;
    let rows = sources.map(([text]) => sourceRow(text, false)).join('');
    const zone = V.zone && V.zone.device === device.name ? zoneText() : null;
    if (zone && !sources.some(([text]) => text === zone)) rows += sourceRow(zone, true);
    for (const text of sinks) {
      const kind = device.kind === 'audio-output' ? 'audio' : 'notes';
      rows += `<div class="row in ${selectedPoint() === text ? 'on' : ''}${pickedClass(text, 'receives')}" data-receives="${esc(text)}"><i class="dot" data-anchor="sink:${esc(text)}" style="--kind:${KIND[kind]}"></i>`
        + `<span class="name">${esc(partOf(text))}</span><span class="tag">${kind === 'audio' ? 'audio' : 'notes, clock'}</span></div>`;
    }
    let chips = '';
    const named = (device.offers && device.offers.named) || [];
    const unused = named.map((n) => `${device.name}.${n}`).filter((text) => !sources.some(([t]) => t === text));
    if (unused.length) chips = `<div class="chips">not connected: ${unused.map((text) => `<span class="chip" data-sends="${esc(text)}">${esc(partOf(text))}</span>`).join('')}</div>`;
    if (device.offers && device.offers.midi_controls) {
      const typed = (V.typed.get(device.name) || []).filter((text) => !sources.some(([t]) => t === text));
      chips = `<div class="chips">keys, knobs and bend show up once connected ${typed.map((text) => `<span class="chip" data-sends="${esc(text)}">${esc(partOf(text))}</span>`).join('')}</div>`
        + `<form class="typed" data-typed="${esc(device.name)}"><input placeholder="knob:1,74 or keys:1,36-59" aria-label="A control of ${esc(device.name)}" spellcheck="false"><button>Add</button></form>`;
    }
    const on = V.selected && V.selected.box === device.name ? ' on' : '';
    const shown = device.connected || "the system's default";
    const status = missing ? '<span class="state bad">missing</span>' : `<span class="state" title="${esc(shown)}">${esc(shown)}</span>`;
    return `<div class="box device${missing ? ' missing' : ''}${on}" data-box="${esc(device.name)}" style="left:${place.x}px;top:${place.y}px">`
      + `<div class="head" data-drag="${esc(device.name)}"><b>${esc(device.name)}</b><span class="kind">${esc(device.kind)}</span>${status}</div>`
      + `${padsViz(device)}<div class="ports">${rows}</div>${chips}</div>`;
  }

  function playheadText(module) {
    const grid = (portOf(module, 'grid', 'inputs') || {}).grid;
    const steps = grid ? `${grid[1]} steps` : 'steps';
    const step = S.playhead.get(module);
    return step ? `<b>step ${step}</b> of ${steps}` : steps;
  }
  function paintPlayheads() {
    for (const element of $$('[data-playhead]')) element.innerHTML = playheadText(element.dataset.playhead);
  }

  // ---------- zones ----------

  function zoneText() {
    const z = V.zone;
    if (!z) return null;
    if (z.beside) {
      const [a, b] = [Math.min(z.r1, z.r2), Math.max(z.r1, z.r2)];
      return a === b ? `${z.device}.row_button:${a}` : `${z.device}.row_buttons:${a}-${b}`;
    }
    const [r1, r2] = [Math.min(z.r1, z.r2), Math.max(z.r1, z.r2)];
    const [c1, c2] = [Math.min(z.c1, z.c2), Math.max(z.c1, z.c2)];
    return r1 === r2 && c1 === c2 ? `${z.device}.pad:${r1},${c1}` : `${z.device}.pads:${r1}-${r2},${c1}-${c2}`;
  }
  function zonePart() {
    const z = V.zone;
    const [r1, r2] = [Math.min(z.r1, z.r2), Math.max(z.r1, z.r2)];
    if (z.beside) return r1 === r2 ? { is: 'row-button', row: r1 } : { is: 'row-buttons', rows: [r1, r2] };
    const [c1, c2] = [Math.min(z.c1, z.c2), Math.max(z.c1, z.c2)];
    return r1 === r2 && c1 === c2 ? { is: 'pad', row: r1, column: c1 } : { is: 'pads', rows: [r1, r2], columns: [c1, c2] };
  }
  function inZone(device, r, c, beside) {
    const z = V.zone;
    if (!z || z.device !== device || Boolean(z.beside) !== beside) return false;
    const rows = r >= Math.min(z.r1, z.r2) && r <= Math.max(z.r1, z.r2);
    return beside ? rows : rows && c >= Math.min(z.c1, z.c2) && c <= Math.max(z.c1, z.c2);
  }
  function paintZone() {
    for (const element of $$('[data-pad]', world)) {
      const [device, r, c] = element.dataset.pad.split('|');
      element.classList.toggle('chosen', inZone(device, Number(r), Number(c), c === 'beside'));
    }
  }

  // ---------- the side panel ----------

  const table = (rows) => `<table>${rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join('')}</tr>`).join('')}</table>`;
  const listOf = (connections) => (connections.length ? `<div class="list">${connections.map((c) => `<code>${esc(c.text)}</code>`).join('')}</div>` : '<div class="sub">none</div>');

  function travel(point) {
    if (point.is === 'bend') return [-1, 1];
    if (point.is === 'knob') return [0, 1];
    if (point.is === 'control' && /stick/.test(point.name)) return [-1, 1];
    if (point.is === 'control' && /trigger/.test(point.name)) return [0, 1];
    return null;
  }

  function showSide(shown) {
    side.hidden = !shown;
    $('#patch').classList.toggle('bare', !shown);
  }

  function renderSide() {
    const s = V.selected;
    let html = '';
    showSide(true);
    if (V.learning) {
      const L = V.learning;
      html = `<h3>Learning ${esc(L.to)}</h3><div class="sub">Waiting <b id="learn-left">${L.left}</b> s for a control of the project to move.</div>`
        + `<p>${L.shape === 'grid' ? 'This input is shaped like a grid: press <b>two pads at opposite corners</b>, two buttons beside rows, or the first and last keys of a range.' : L.shape === 'keyboard' ? 'This input is shaped like a keyboard: press a key, and every key of its channel connects.' : 'Press a button or a pad, turn a knob, or move a stick, trigger or pitch bend wheel halfway.'}</p>`
        + '<div class="note">What is pressed while Trama learns never reaches the patch, its release included.</div>'
        + '<div class="actions"><button class="danger" id="learn-cancel">Cancel</button></div>';
      side.innerHTML = html;
      return;
    }
    if (!s) {
      side.innerHTML = '';
      showSide(false);
      return;
    }
    if (s.type === 'module') html = moduleSide(s);
    else if (s.type === 'device') html = deviceSide(s);
    else if (s.type === 'cable') html = cableSide(s);
    else if (s.type === 'input') html = inputSide(s);
    else if (s.type === 'output') html = outputSide(s);
    else if (s.type === 'point') html = pointSide(s);
    if (html === null) {
      V.selected = null;
      renderSide();
      return;
    }
    side.innerHTML = html;
    if (s.type === 'device') fillReplacements(s.box);
  }

  function moduleSide(s) {
    const module = S.modules.get(s.box);
    if (!module) return null;
    const mine = S.connections.filter((c) => c.from.of === module.name || c.to.of === module.name);
    const ports = module.ports ? module.ports.inputs.map((p) => [esc(p.name), `in · ${esc(p.kind)}${p.grid ? ` · ${p.grid[0]}×${p.grid[1]}` : ''}${p.span ? ` · ${esc(p.span)}` : ''}${p.several ? '' : ' · one'}`])
      .concat(module.ports.outputs.filter((p) => p.kind !== 'lights').map((p) => [esc(p.name), `out · ${esc(p.kind)}`])) : [];
    const presets = ['synth', 'gain', 'keyboard'].includes(module.kind);
    return `<h3>${esc(module.name)}</h3><div class="sub">${esc(module.kind)}${module.name === 'clock' ? ' · the main clock' : ''}</div>`
      + `<h4>Ports</h4>${table(ports)}`
      + `<h4>Connections (${mine.length})</h4>${listOf(mine.slice(0, 16))}${mine.length > 16 ? `<div class="sub">and ${mine.length - 16} more</div>` : ''}`
      + '<div class="actions">'
      + (module.name === 'clock' ? '<span class="sub">The main clock belongs to the project: it cannot be removed.</span>' : `<button class="danger" data-remove="${esc(module.name)}">Remove</button>`)
      + (presets ? `<button data-use-preset="${esc(module.name)}">Use a preset…</button>` : '')
      + `<button data-save-preset="${esc(module.name)}">Save as a preset…</button></div>`
      + (s.confirm ? `<div class="note">Removing <b>${esc(module.name)}</b> also removes its ${mine.length} connection${mine.length === 1 ? '' : 's'}.<div class="actions"><button class="danger" data-remove-now="${esc(module.name)}">Remove</button><button data-keep>Cancel</button></div></div>` : '');
  }

  function deviceSide(s) {
    const device = deviceInfo(s.box);
    if (!device) return null;
    const mine = S.connections.filter((c) => c.from.of === device.name || c.to.of === device.name);
    const o = device.offers || {};
    const offers = [
      o.pads ? `${o.pads.rows} rows × ${o.pads.columns} columns of pads, with a button beside each row` : '',
      o.named && o.named.length ? `controls by name: ${o.named.join(', ')}` : '',
      o.lights ? 'a light on each control' : '',
      o.midi_controls ? 'keys, knobs and pitch bend, by MIDI channel and number: not known until used' : '',
      o.midi_input ? 'a MIDI input, for notes and MIDI clock' : '',
      o.channels ? `${o.channels} channels` : '',
    ].filter(Boolean);
    const replaceable = ['grid', 'gamepad', 'midi-synth', 'midi-controller'].includes(device.kind);
    const card = SOUND_CARD.includes(device.name);
    return `<h3>${esc(device.name)}</h3><div class="sub">${esc(device.kind)}</div>`
      + table([['looks for', esc(device.looks_for)], ['connected as', device.connected ? esc(device.connected) : '<b class="warning">missing</b>']])
      + (isLive(device) ? '' : '<div class="note">It is missing: its connections do nothing until it is plugged in, and Trama connects it by itself then. Trama never picks another in its place: replace it below.</div>')
      + `<h4>Offers</h4>${offers.length ? offers.map((t) => `<div>${esc(t)}</div>`).join('') : '<div class="sub">nothing known</div>'}`
      + `<h4>Connections (${mine.length})</h4>${listOf(mine.slice(0, 16))}${mine.length > 16 ? `<div class="sub">and ${mine.length - 16} more</div>` : ''}`
      + (replaceable ? `<h4>Replace with another ${esc(device.kind)}</h4><div id="replacements" class="sub">Looking…</div>` : '')
      + '<div class="actions">'
      + (card && !S.devices.has(device.name) ? '<span class="sub">The system\'s default.</span>' : `<button class="danger" data-remove="${esc(device.name)}">Remove from the project</button>`)
      + '</div>';
  }

  async function fillReplacements(name) {
    const element = $('#replacements');
    if (!element) return;
    const device = deviceInfo(name);
    let others = [];
    try {
      others = (await get('/api/devices')).others.filter((o) => o.kind === device.kind);
    } catch (error) {
      element.textContent = error.message;
      return;
    }
    const now = $('#replacements');
    if (!now) return;
    now.innerHTML = others.length
      ? others.map((o) => `<div class="option"><span style="flex:1">${esc(o.name)}</span><button data-replace="${esc(name)}" data-with="${esc(o.name)}">Use this one</button></div>`).join('')
      : `No other ${esc(device.kind)} is plugged in.`;
  }

  function cableSide(s) {
    const cable = cableOf(s.text);
    if (!cable) return null;
    const list = cable.connections;
    const backs = list.map((c) => S.connections.find((x) => x.from.text === c.to.text && x.to.text === c.from.text)).filter(Boolean);
    let html = `<h3>${cable.kind === 'lights' ? 'Light' : 'Cable'} · ${esc(cable.kind)}${list.length > 1 ? ` · ${list.length} connections` : ''}</h3>${listOf(list)}`;
    if (backs.length) html += `<h4>Light back</h4>${listOf(backs)}<div class="sub">A press and its light are two connections, drawn as one cable.</div>`;
    if (cable.missing) html += '<div class="note">One end is a missing device: this does nothing until it is plugged in.</div>';
    const c = list[0];
    if (list.length === 1 && cable.kind === 'control') {
      const port = portOf(c.to.of, c.to.port, 'inputs');
      const moves = travel(c.from);
      if (port && port.span && moves) {
        const [low, high] = port.span.split('..');
        const map = (c.map || `${moves[0]}..${moves[1]}:${low}..${high}`).match(/^(-?[\d.]+)\.\.(-?[\d.]+):(-?[\d.]+)\.\.(-?[\d.]+)$/) || [];
        html += '<h4>Transform</h4><div class="two">'
          + `<div class="field"><label for="t-from-low">control from</label><input id="t-from-low" value="${esc(map[1] ?? moves[0])}"></div>`
          + `<div class="field"><label for="t-from-high">to</label><input id="t-from-high" value="${esc(map[2] ?? moves[1])}"></div>`
          + `<div class="field"><label for="t-to-low">${esc(c.to.port)} from</label><input id="t-to-low" value="${esc(map[3] ?? low)}"></div>`
          + `<div class="field"><label for="t-to-high">to</label><input id="t-to-high" value="${esc(map[4] ?? high)}"></div></div>`
          + `<div class="field"><label for="t-curve">curve</label><select id="t-curve"><option ${c.curve ? '' : 'selected'}>linear</option><option ${c.curve ? 'selected' : ''}>exponential</option></select></div>`
          + `<div class="sub">Without a map, the control's travel covers ${esc(c.to.port)}'s span, ${esc(port.span)}.</div>`
          + `<div class="actions"><button id="transform">Apply</button>${c.map ? '<button id="untransform">Remove the map</button>' : ''}</div>`;
      }
    }
    html += `<div class="actions"><button class="danger" id="disconnect">Disconnect${list.length > 1 ? ` all ${list.length}` : ''}</button></div>`;
    return html;
  }

  function inputSide(s) {
    const [module, name] = [ownerOf(s.point), partOf(s.point)];
    const port = portOf(module, name, 'inputs');
    if (!port) return null;
    const from = S.connections.filter((c) => c.to.text === s.point);
    const shape = port.grid ? `, shaped like a grid of ${port.grid[0]} × ${port.grid[1]}` : port.keyboard ? ', shaped like a keyboard' : '';
    return `<h3>${esc(s.point)}</h3><div class="sub">an input · ${esc(port.kind)}${shape}${port.span ? `, ${esc(port.span)}` : ''}, ${port.several ? 'takes several connections' : 'takes one connection'}${lightsOf(module).has(name) ? ', with a light output of the same name' : ''}</div>`
      + `<h4>Connected from</h4>${listOf(from)}`
      + (port.kind === 'clock' && !from.length ? '<div class="note">Without a clock connected here, it does not play. Drag a clock output here, such as <code>clock.clock</code>.</div>' : '')
      + (port.kind === 'control' ? '<div class="actions"><button class="primary" id="learn">Learn</button><span class="sub">or drag a control here</span></div>' : '<div class="sub">Drag an output here to connect it.</div>');
  }

  function outputSide(s) {
    const [module, name] = [ownerOf(s.point), partOf(s.point)];
    const port = portOf(module, name, 'outputs');
    if (!port) return null;
    return `<h3>${esc(s.point)}</h3><div class="sub">an output · ${esc(port.kind)}</div><h4>Connected to</h4>${listOf(S.connections.filter((c) => c.from.text === s.point))}<div class="sub">Drag it to an input to connect it.</div>`;
  }

  function pointSide(s) {
    const device = deviceInfo(ownerOf(s.point));
    const mine = S.connections.filter((c) => c.from.text === s.point || c.to.text === s.point);
    let html = `<h3>${esc(s.point)}</h3><div class="sub">${esc(describe(s.point))}${device && !isLive(device) ? ' · <b class="warning">its device is missing</b>' : ''}</div><h4>Connections</h4>${listOf(mine)}`;
    if (V.zone && zoneText() === s.point) {
      const many = ['pads', 'row-buttons'].includes(zonePart().is);
      const inputs = [];
      for (const module of S.modules.values()) {
        if (!module.ports) continue;
        for (const port of module.ports.inputs) {
          if (port.kind === 'control' && (many ? port.grid : !port.grid && !port.keyboard)) inputs.push(`${module.name}.${port.name}`);
        }
      }
      html += `<h4>Connect ${many ? 'this zone' : 'this control'}</h4><div class="field"><label for="zone-to">to</label><select id="zone-to">${inputs.map((i) => `<option>${esc(i)}</option>`).join('')}</select></div>`
        + '<div class="actions"><button class="primary" id="zone-connect">Connect</button><button id="zone-clear">Clear the selection</button></div>'
        + '<div class="sub">A pad already in a zone keeps its zone and gets one more connection; its light stays with the zone.</div>';
    } else if (!mine.length) {
      html += '<div class="note">Not connected. Drag it to an input, or select an input and press Learn.</div>';
    }
    return html;
  }

  // ---------- requests from the page ----------

  async function connect(from, to, extra) {
    const answer = await attempt(() => post('/api/connect', { from, to, lights: $('#lights-back').checked, ...(extra || {}) }));
    if (answer) {
      learnConnections(answer.connections);
      if (V.zone && zoneText() === from) V.zone = null;
      V.selected = { type: 'cable', text: answer.connections[0].text };
      render();
    }
  }

  // One request for each cable, so the server refuses each on its own; the
  // page says how many went through and why the others did not.
  async function connectMany(pairs) {
    const lights = $('#lights-back').checked;
    const made = [];
    let refused = 0;
    let why = '';
    for (const [from, to] of pairs) {
      try {
        const answer = await post('/api/connect', { from, to, lights });
        learnConnections(answer.connections);
        made.push(...answer.connections);
      } catch (error) {
        refused++;
        why = why || error.message;
      }
    }
    if (made.length) V.selected = { type: 'cable', text: made[0].text };
    render();
    if (refused) toast(`${made.length} connected, ${refused} refused: ${why}`, true);
    else toast(`Connected ${made.length} cables`);
  }

  async function disconnect(cable) {
    for (const c of cable.connections) {
      if (!S.connections.some((x) => x.text === c.text)) continue;
      await attempt(() => post('/api/disconnect', { from: c.from.text, to: c.to.text, lights: true }));
    }
    V.selected = null;
    render();
  }

  function control(module, input, action, extra) {
    return attempt(() => post('/api/control', { module, input, ...(extra || {}), action }));
  }
  async function press(module, input, extra) {
    await control(module, input, { press: { velocity: 1.0 } }, extra);
    await control(module, input, 'release', extra);
  }

  async function learn(to) {
    if (V.learning) return;
    const port = portOf(ownerOf(to), partOf(to), 'inputs');
    const abort = new AbortController();
    V.learning = { to, shape: port && port.grid ? 'grid' : port && port.keyboard ? 'keyboard' : 'one', left: LEARN_SECONDS, abort };
    V.learning.timer = setInterval(() => {
      if (!V.learning) return;
      V.learning.left = Math.max(0, V.learning.left - 1);
      const element = $('#learn-left');
      if (element) element.textContent = V.learning.left;
    }, 1000);
    render();
    try {
      const response = await fetch('/api/learn', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ to, lights: $('#lights-back').checked }),
        signal: abort.signal,
      });
      const answer = await response.json().catch(() => null);
      if (!response.ok) toast((answer && answer.error) || response.statusText, true);
      else if (answer.connections.length) {
        learnConnections(answer.connections);
        toast(`Connected ${answer.connections[0].text}`);
        V.selected = { type: 'cable', text: answer.connections[0].text };
      }
    } catch (error) {
      if (error.name !== 'AbortError') toast(error.message, true);
    }
    clearInterval(V.learning.timer);
    V.learning = null;
    render();
  }

  async function savePlace(name) {
    const place = placeOf(name);
    await attempt(() => post('/api/layout', { name, x: Math.round(place.x), y: Math.round(place.y) }));
  }

  // ---------- cables in bundles ----------

  const ENDS = '[data-sends], [data-receives], [data-group-sends], [data-group-receives]';

  // What a row or a folded group of ports stands for.
  function endOf(element) {
    const d = element.dataset;
    if (d.sends) return { side: 'sends', point: d.sends };
    if (d.receives) return { side: 'receives', point: d.receives };
    if (d.groupSends) return { side: 'sends', group: d.groupSends };
    return { side: 'receives', group: d.groupReceives };
  }

  function groupPoints(key, side) {
    const cut = key.lastIndexOf(':');
    const module = key.slice(0, cut);
    const group = key.slice(cut + 1);
    const found = S.modules.get(module);
    if (!found || !found.ports) return [];
    const list = side === 'sends' ? 'outputs' : 'inputs';
    return found.ports[list].filter((p) => groupOf(module, p, list) === group).map((p) => `${module}.${p.name}`);
  }

  // The points an end brings to a cable: all of a folded group, or every
  // row chosen with Shift when this row is one of them.
  function reach(end) {
    if (end.group) return { points: groupPoints(end.group, end.side), many: true };
    const picked = V.picked[end.side];
    if (picked.length > 1 && picked.includes(end.point)) return { points: [...picked], many: true };
    return { points: [end.point], many: false };
  }

  function pick(end, element) {
    const list = V.picked[end.side];
    const at = list.indexOf(end.point);
    if (at >= 0) list.splice(at, 1);
    else list.push(end.point);
    element.classList.toggle('picked', at < 0);
  }

  function clearPicks() {
    V.picked = { sends: [], receives: [] };
    for (const element of $$('.picked', world)) element.classList.remove('picked');
  }

  // Where a run of cables goes on from an input: the inputs of its kind
  // that follow in its module, or the channels of the sound card, which
  // come round to the first after the last.
  function inputsFrom(point) {
    const owner = ownerOf(point);
    if (isDevice(owner)) {
      const device = deviceInfo(owner);
      const channels = device && device.kind === 'audio-output' ? (device.offers && device.offers.channels) || 0 : 0;
      const list = Array.from({ length: channels }, (_, i) => `${owner}.${i + 1}`);
      return list.includes(point) ? { list, wrap: true } : { list: [point], wrap: false };
    }
    const port = portOf(owner, partOf(point), 'inputs');
    if (!port) return { list: [point], wrap: false };
    const same = S.modules.get(owner).ports.inputs.filter((p) => p.kind === port.kind);
    return { list: same.map((p) => `${owner}.${p.name}`), wrap: false };
  }

  // Many outputs to many inputs go in order; one output feeds every input;
  // many outputs to one input go on from it, so a stereo pair dropped on
  // the sound card's first channel lands on left and right.
  function pairsOf(outs, ins) {
    if (!outs.many) return ins.points.map((to) => [outs.points[0], to]);
    if (ins.many) return outs.points.slice(0, ins.points.length).map((from, i) => [from, ins.points[i]]);
    const { list, wrap } = inputsFrom(ins.points[0]);
    const start = list.indexOf(ins.points[0]);
    const pairs = [];
    outs.points.forEach((from, i) => {
      const at = wrap ? (start + i) % list.length : start + i;
      if (at < list.length) pairs.push([from, list[at]]);
    });
    return pairs;
  }

  function drop(origin, target) {
    const [outs, ins] = origin.side === 'sends' ? [reach(origin), reach(target)] : [reach(target), reach(origin)];
    const pairs = pairsOf(outs, ins);
    if (outs.many || ins.many) clearPicks();
    if (pairs.length === 1) connect(pairs[0][0], pairs[0][1]);
    else if (pairs.length) connectMany(pairs);
    else toast('Nothing to connect there', true);
  }

  function toggleFold(key) {
    if (V.unfolded.has(key)) V.unfolded.delete(key);
    else V.unfolded.add(key);
    render();
  }

  // ---------- pointer: boxes, cables, pads ----------

  let drag = null;
  let swallow = false;
  const local = (event) => {
    const origin = world.getBoundingClientRect();
    return { x: event.clientX - origin.left, y: event.clientY - origin.top };
  };

  world.addEventListener('pointerdown', (event) => {
    const t = event.target;
    if (t.closest('input, button, select, form')) return;
    const pad = t.closest('[data-pad]');
    if (pad) {
      event.preventDefault();
      const [device, r, c] = pad.dataset.pad.split('|');
      V.zone = c === 'beside' ? { device, beside: true, r1: Number(r), r2: Number(r) } : { device, r1: Number(r), c1: Number(c), r2: Number(r), c2: Number(c) };
      drag = { type: 'zone' };
      paintZone();
      return;
    }
    const head = t.closest('[data-drag]');
    if (head) {
      event.preventDefault();
      const name = head.dataset.drag;
      const place = placeOf(name);
      drag = { type: 'box', name, x0: event.clientX, y0: event.clientY, ox: place.x, oy: place.y, moved: false, element: head.parentElement };
      return;
    }
    const element = t.closest(ENDS);
    if (element) {
      event.preventDefault();
      const end = endOf(element);
      if (event.shiftKey && end.point) {
        pick(end, element);
        return;
      }
      const dot = element.querySelector('[data-anchor]');
      const from = dot ? anchors().get(dot.dataset.anchor) : null;
      const r = element.getBoundingClientRect();
      const origin = world.getBoundingClientRect();
      drag = {
        type: 'wire',
        end,
        count: reach(end).points.length,
        from: from || { x: r.left + r.width / 2 - origin.left, y: r.top + r.height / 2 - origin.top },
        x0: event.clientX,
        y0: event.clientY,
        moved: false,
      };
    }
  });

  stage.addEventListener('pointerdown', (event) => {
    if (drag || event.button !== 0) return;
    const t = event.target;
    if (t !== stage && t !== world && t !== wires && t !== boxes) return;
    // The scrollbars belong to the stage too: leave them to the browser.
    const area = stage.getBoundingClientRect();
    if (event.clientX >= area.left + stage.clientWidth || event.clientY >= area.top + stage.clientHeight) return;
    event.preventDefault();
    drag = { type: 'pan', x0: event.clientX, y0: event.clientY, left: stage.scrollLeft, top: stage.scrollTop, moved: false };
  });

  window.addEventListener('pointermove', (event) => {
    if (!drag) return;
    if (drag.type === 'pan') {
      const dx = event.clientX - drag.x0;
      const dy = event.clientY - drag.y0;
      if (Math.abs(dx) + Math.abs(dy) > 3) {
        drag.moved = true;
        stage.classList.add('panning');
      }
      if (drag.moved) {
        stage.scrollLeft = drag.left - dx;
        stage.scrollTop = drag.top - dy;
      }
    } else if (drag.type === 'box') {
      const dx = event.clientX - drag.x0;
      const dy = event.clientY - drag.y0;
      if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
      const place = { x: Math.max(0, drag.ox + dx), y: Math.max(0, drag.oy + dy) };
      S.layout.set(drag.name, place);
      drag.element.style.left = `${place.x}px`;
      drag.element.style.top = `${place.y}px`;
      queueDraw();
    } else if (drag.type === 'wire') {
      if (Math.abs(event.clientX - drag.x0) + Math.abs(event.clientY - drag.y0) > 5) drag.moved = true;
      if (drag.moved) {
        const q = local(event);
        const points = drag.end.side === 'sends' ? curve(drag.from, q) : curve(q, drag.from);
        drawing.innerHTML = `<path d="${pathOf(points)}" fill="none" stroke="currentColor" stroke-width="2" stroke-dasharray="5 4"/>`
          + (drag.count > 1 ? `<text x="${q.x + 12}" y="${q.y - 8}" fill="currentColor" font-size="12" font-weight="600">×${drag.count}</text>` : '');
      }
    } else if (drag.type === 'zone') {
      const element = document.elementFromPoint(event.clientX, event.clientY);
      const pad = element && element.closest('[data-pad]');
      if (!pad) return;
      const [device, r, c] = pad.dataset.pad.split('|');
      const z = V.zone;
      if (device !== z.device || (c === 'beside') !== Boolean(z.beside)) return;
      z.r2 = Number(r);
      if (!z.beside) z.c2 = Number(c);
      paintZone();
    }
  });

  window.addEventListener('pointerup', (event) => {
    if (!drag) return;
    const d = drag;
    drag = null;
    drawing.innerHTML = '';
    stage.classList.remove('panning');
    // A click on the bare background still deselects; a pan must not.
    swallow = d.type !== 'pan' || d.moved;
    setTimeout(() => { swallow = false; }, 0);
    if (d.type === 'box') {
      if (d.moved) savePlace(d.name);
      else {
        V.selected = { type: isDevice(d.name) ? 'device' : 'module', box: d.name };
        render();
      }
    } else if (d.type === 'wire') {
      if (d.moved) {
        const element = document.elementFromPoint(event.clientX, event.clientY);
        const other = element && element.closest(d.end.side === 'sends' ? '[data-receives], [data-group-receives]' : '[data-sends], [data-group-sends]');
        if (other) drop(d.end, endOf(other));
        else {
          const fold = element && element.closest('[data-fold]');
          if (fold) {
            V.unfolded.add(fold.dataset.fold);
            toast('Unfolded: drop the cable on one of its jacks');
            render();
          }
        }
      } else if (d.end.group) toggleFold(d.end.group);
      else clicked(d.end.side === 'sends' ? d.end.point : null, d.end.side === 'receives' ? d.end.point : null);
    } else if (d.type === 'zone') {
      V.selected = { type: 'point', point: zoneText() };
      render();
    }
  });

  function clicked(sends, receives) {
    if (receives) V.selected = isDevice(ownerOf(receives)) ? { type: 'point', point: receives } : { type: 'input', point: receives };
    else if (sends) {
      V.selected = isDevice(ownerOf(sends)) ? { type: 'point', point: sends } : { type: 'output', point: sends };
      if (V.zone && sends !== zoneText()) V.zone = null;
    }
    render();
  }

  world.addEventListener('click', (event) => {
    if (swallow) return;
    const cable = event.target.closest('g[data-cable]');
    if (cable) {
      V.selected = { type: 'cable', text: cable.dataset.cable };
      render();
      return;
    }
    const fold = event.target.closest('[data-fold]');
    if (fold) {
      toggleFold(fold.dataset.fold);
      return;
    }
    if (event.target === world || event.target === wires) {
      V.selected = null;
      V.zone = null;
      clearPicks();
      render();
    }
  });
  stage.addEventListener('click', (event) => {
    if (swallow) return;
    if (event.target === stage) {
      V.selected = null;
      V.zone = null;
      clearPicks();
      render();
    }
  });
  world.addEventListener('submit', (event) => {
    const form = event.target.closest('[data-typed]');
    if (!form) return;
    event.preventDefault();
    const device = form.dataset.typed;
    const text = $('input', form).value.trim();
    if (!/^(key:\d+,\d+|keys:\d+(,\d+-\d+)?|knob:\d+,\d+|bend:\d+)$/.test(text)) {
      toast('Write it as key:1,60, keys:1,36-59, knob:1,74 or bend:1', true);
      return;
    }
    if (!V.typed.has(device)) V.typed.set(device, []);
    V.typed.get(device).push(`${device}.${text}`);
    render();
  });

  // ---------- the side panel's buttons ----------

  side.addEventListener('click', async (event) => {
    const t = event.target;
    const s = V.selected;
    if (t.id === 'learn') return learn(s.point);
    if (t.id === 'learn-cancel') return V.learning && V.learning.abort.abort();
    if (t.id === 'disconnect') {
      const cable = cableOf(s.text);
      if (cable) disconnect(cable);
      return;
    }
    if (t.id === 'transform' || t.id === 'untransform') {
      const cable = cableOf(s.text);
      const c = cable.connections[0];
      if (t.id === 'untransform') return connect(c.from.text, c.to.text, { lights: false });
      const values = ['#t-from-low', '#t-from-high', '#t-to-low', '#t-to-high'].map((id) => $(id).value.trim());
      const curveName = $('#t-curve').value;
      return connect(c.from.text, c.to.text, { map: `${values[0]}..${values[1]}:${values[2]}..${values[3]}`, curve: curveName === 'linear' ? undefined : curveName, lights: false });
    }
    if (t.dataset.remove) {
      if (S.modules.has(t.dataset.remove)) {
        V.selected = { ...s, confirm: true };
        return renderSide();
      }
      return remove(t.dataset.remove);
    }
    if (t.dataset.removeNow) return remove(t.dataset.removeNow);
    if (t.hasAttribute('data-keep')) {
      V.selected = { ...s, confirm: false };
      return renderSide();
    }
    if (t.dataset.replace) {
      const answer = await attempt(() => post('/api/replace', { name: t.dataset.replace, with: t.dataset.with }));
      if (answer !== undefined) toast(`${t.dataset.replace} is now ${t.dataset.with}`);
      return;
    }
    if (t.id === 'zone-connect') return connect(zoneText(), $('#zone-to').value);
    if (t.id === 'zone-clear') {
      V.zone = null;
      V.selected = null;
      return render();
    }
    if (t.dataset.savePreset) return savePresetDialog(t.dataset.savePreset);
    if (t.dataset.usePreset) return usePresetDialog(t.dataset.usePreset);
    return undefined;
  });

  async function remove(name, discard) {
    try {
      await post('/api/remove', { name, discard: Boolean(discard) });
      V.selected = null;
      render();
    } catch (error) {
      if (error.unsaved) askToLeave(error.message, () => remove(name, true));
      else toast(error.message, true);
    }
  }

  // ---------- dialogs ----------

  const modal = $('#modal');
  const card = $('.card', modal);
  function openDialog(html) {
    card.innerHTML = html;
    modal.hidden = false;
    const field = card.querySelector('input:not([type=radio]), select');
    if (field) field.focus();
  }
  function closeDialog() {
    modal.hidden = true;
    card.innerHTML = '';
  }
  modal.addEventListener('click', (event) => {
    if (event.target === modal || event.target.dataset.cancel !== undefined) closeDialog();
  });
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Delete' || event.key === 'Backspace') {
      const typing = event.target.closest && event.target.closest('input, select, textarea, [contenteditable]');
      const s = V.selected;
      if (typing || !modal.hidden || !s || s.type !== 'cable') return;
      const cable = cableOf(s.text);
      if (!cable) return;
      event.preventDefault();
      disconnect(cable);
      return;
    }
    if (event.key !== 'Escape') return;
    if (!modal.hidden) closeDialog();
    else if (V.learning) V.learning.abort.abort();
    else {
      V.selected = null;
      V.zone = null;
      clearPicks();
      render();
    }
  });

  // What is open has unsaved changes: save, discard or stay.
  function askToLeave(reason, discard) {
    openDialog(`<h3>Unsaved changes</h3><p>${esc(reason)}.</p><div class="actions"><button data-cancel>Cancel</button><button class="danger" id="leave-discard">Discard them</button><button class="primary" id="leave-save">${S.project.folder ? 'Save' : 'Save as…'}</button></div>`);
    $('#leave-discard').addEventListener('click', () => { closeDialog(); discard(); });
    $('#leave-save').addEventListener('click', async () => {
      closeDialog();
      if (S.project.folder) {
        if ((await attempt(() => post('/api/save', {}))) !== undefined) discard();
      } else {
        browse('Save the scratch project as', 'save', async (folder) => {
          if ((await attempt(() => post('/api/save', { folder }))) !== undefined) discard();
        });
      }
    });
  }

  // A browser of the folders of the computer Trama runs on.
  function browse(title, mode, done, start) {
    const saving = mode === 'save';
    let name = saving ? 'new-song' : '';
    const show = async (path) => {
      let list;
      try {
        list = await get(`/api/folders${path ? `?path=${encodeURIComponent(path)}` : ''}`);
      } catch (error) {
        toast(error.message, true);
        if (path) show(null);
        return;
      }
      const here = list.path;
      const parts = here.split('/').filter(Boolean);
      const crumbs = ['/'].concat(parts).map((part, i) => `<button type="button" data-go="${esc(i === 0 ? '/' : `/${parts.slice(0, i).join('/')}`)}">${esc(part)}</button>`).join('<span class="quiet">/</span>');
      const join = (folder) => (here === '/' ? `/${folder}` : `${here}/${folder}`);
      openDialog(`<h3>${esc(title)}</h3><div class="crumbs">${crumbs}</div>`
        + `<div class="folders">${list.parent ? `<div class="folder" data-go="${esc(list.parent)}"><span class="grow">..</span></div>` : ''}`
        + (list.folders.map((f) => `<div class="folder" data-go="${esc(join(f.name))}"><span class="grow">${esc(f.name)}</span>${f.project ? `<span class="tag">project</span>${saving ? '' : `<button type="button" data-pick="${esc(join(f.name))}">Open</button>`}` : ''}</div>`).join('') || '<div class="folder quiet">No folders here.</div>')
        + '</div><form id="browse">'
        + (saving ? `<div class="field"><label for="new-folder">a new folder for the project, inside ${esc(here)}</label><input id="new-folder" value="${esc(name)}" spellcheck="false"></div>` : '<div class="sub">Open a folder marked project.</div>')
        + '<details><summary class="quiet">or type a path</summary><input id="typed-path" style="width:100%;margin-top:4px" spellcheck="false" placeholder="/home/you/music/song"></details>'
        + `<div class="actions"><button type="button" data-cancel>Cancel</button><button class="primary" type="submit">${saving ? 'Save' : 'Open the typed path'}</button></div></form>`);
      for (const element of $$('[data-go]', card)) {
        element.addEventListener('click', (event) => {
          if (event.target.closest('[data-pick]')) return;
          if (saving) name = $('#new-folder').value;
          show(element.dataset.go);
        });
      }
      for (const element of $$('[data-pick]', card)) {
        element.addEventListener('click', () => { closeDialog(); done(element.dataset.pick); });
      }
      $('#browse').addEventListener('submit', (event) => {
        event.preventDefault();
        const typed = $('#typed-path').value.trim();
        if (typed) {
          closeDialog();
          done(typed);
          return;
        }
        if (!saving) {
          toast('Pick a project, or type its folder', true);
          return;
        }
        const folder = $('#new-folder').value.trim();
        if (!folder || folder.includes('/')) {
          toast('Name the new folder', true);
          return;
        }
        closeDialog();
        done(join(folder));
      });
    };
    show(start || null);
  }

  async function open(folder, discard) {
    try {
      await post('/api/load', { folder, discard: Boolean(discard) });
    } catch (error) {
      if (error.unsaved) askToLeave(error.message, () => open(folder, true));
      else toast(error.message, true);
    }
  }
  async function close(discard) {
    try {
      await post('/api/unload', { discard: Boolean(discard) });
    } catch (error) {
      if (error.unsaved) askToLeave(error.message, () => close(true));
      else toast(error.message, true);
    }
  }

  async function addModuleDialog() {
    let kinds;
    let presets = [];
    try {
      kinds = (await get('/api/kinds')).kinds;
      presets = (await get('/api/presets')).presets;
    } catch (error) {
      toast(error.message, true);
      return;
    }
    const taken = (name) => S.modules.has(name) || isDevice(name);
    const free = (base) => {
      let name = base;
      for (let i = 2; taken(name); i++) name = `${base}-${i}`;
      return name;
    };
    const fields = (kind) => kind.settings.map((s) => {
      const id = `setting-${s.name}`;
      const label = `${s.name}${s.unit ? ` (${s.unit})` : ''}`;
      if (Array.isArray(s.default)) {
        const each = s.choices && s.choices.length ? `, each ${s.choices.join(' or ')}` : '';
        return `<div class="field"><label for="${id}">${esc(`${label}${each}`)}</label><input id="${id}" spellcheck="false" data-setting="${esc(s.name)}" data-list value="${esc(s.default.join(', '))}"></div>`;
      }
      if (s.choices && s.choices.length) {
        return `<div class="field"><label for="${id}">${esc(label)}</label><select id="${id}" data-setting="${esc(s.name)}">${s.choices.map((c) => `<option value='${esc(JSON.stringify(c))}' ${JSON.stringify(c) === JSON.stringify(s.default) ? 'selected' : ''}>${esc(c)}</option>`).join('')}</select></div>`;
      }
      return `<div class="field"><label for="${id}">${esc(label)}</label><input id="${id}" type="number" step="any" data-setting="${esc(s.name)}" value="${esc(s.default)}" ${s.min !== undefined ? `min="${s.min}"` : ''} ${s.max !== undefined ? `max="${s.max}"` : ''}></div>`;
    }).join('');
    const presetsOf = (kind) => presets.filter((p) => p.kind === kind.kind);
    const show = (kind) => {
      const own = presetsOf(kind);
      $('#module-settings').innerHTML = fields(kind);
      $('#preset-field').hidden = own.length === 0;
      $('#preset').innerHTML = '<option value="">none: the settings below</option>' + own.map((p) => `<option value="${esc(p.name)}">${esc(p.name)}${p.factory ? ' (Trama\'s)' : ''}</option>`).join('');
      $('#module-settings').hidden = false;
    };
    openDialog('<h3>Add a module</h3><form id="add"><div class="two">'
      + `<div class="field"><label for="kind">kind</label><select id="kind">${kinds.map((k) => `<option>${esc(k.kind)}</option>`).join('')}</select></div>`
      + `<div class="field"><label for="module-name">name</label><input id="module-name" spellcheck="false" value="${esc(free(kinds[0].kind.split('-').pop()))}"></div></div>`
      + '<div class="field" id="preset-field"><label for="preset">from a preset</label><select id="preset"></select></div>'
      + '<div id="module-settings" class="two"></div>'
      + '<p class="hint">Nothing is connected to it: a module that follows a tempo needs a clock connected to play.</p>'
      + '<div class="actions"><button type="button" data-cancel>Cancel</button><button class="primary" type="submit">Add</button></div></form>');
    const kindOf = () => kinds.find((k) => k.kind === $('#kind').value);
    show(kinds[0]);
    $('#kind').addEventListener('change', () => {
      show(kindOf());
      $('#module-name').value = free(kindOf().kind.split('-').pop());
    });
    $('#preset').addEventListener('change', () => { $('#module-settings').hidden = Boolean($('#preset').value); });
    $('#add').addEventListener('submit', async (event) => {
      event.preventDefault();
      const kind = kindOf();
      const name = $('#module-name').value.trim();
      let module = { kind: kind.kind };
      if ($('#preset').value) {
        const preset = await attempt(() => get(`/api/presets/${encodeURIComponent($('#preset').value)}`));
        if (!preset) return;
        module = preset.module;
      } else {
        for (const element of $$('[data-setting]', card)) {
          const { value } = element;
          if ('list' in element.dataset) module[element.dataset.setting] = value.split(/[\s,]+/).filter(Boolean);
          else module[element.dataset.setting] = element.tagName === 'SELECT' ? JSON.parse(value) : Number(value);
        }
      }
      const answer = await attempt(() => post('/api/add', { name, module }));
      if (answer === undefined) return;
      closeDialog();
      const right = Math.max(0, ...$$('.box', boxes).map((b) => b.offsetLeft + b.offsetWidth));
      const place = { x: right + 40, y: stage.scrollTop + 20 };
      S.layout.set(name, place);
      V.selected = { type: 'module', box: name };
      await attempt(() => post('/api/layout', { name, x: Math.round(place.x), y: Math.round(place.y) }));
      const box = $(`[data-box="${CSS.escape(name)}"]`, boxes);
      if (box) box.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
  }

  async function addDeviceDialog() {
    let others;
    try {
      others = (await get('/api/devices')).others;
    } catch (error) {
      toast(error.message, true);
      return;
    }
    if (!others.length) {
      toast('Every device plugged in is in the project already, or none is plugged in');
      return;
    }
    const base = { grid: 'grid', gamepad: 'gamepad', 'midi-synth': 'synth', 'midi-controller': 'keys', 'audio-output': 'audio-out', 'audio-input': 'audio-in' };
    const free = (b) => {
      let name = b;
      for (let i = 2; S.modules.has(name) || isDevice(name); i++) name = `${b}-${i}`;
      return name;
    };
    const nameFor = (kind) => {
      const b = base[kind] || 'device';
      return SOUND_CARD.includes(b) ? b : free(b);
    };
    const plumbing = others.filter((o) => o.system).length;
    let showAll = plumbing === others.length;
    let chosen = others.findIndex((o) => showAll || !o.system);
    const option = (o, i, label, alone) => `<label class="option${alone ? ' alone' : ''}"><input type="radio" name="other" value="${i}" ${i === chosen ? 'checked' : ''}><span style="flex:1">${esc(label)}</span>${o.system ? '<span class="tag">system</span>' : ''}<span class="tag">${esc(o.kind)}${o.model ? ` · ${esc(o.model)}` : ''}</span></label>`;
    const choices = () => {
      const groups = [];
      others.forEach((o, i) => {
        if (!showAll && o.system) return;
        const last = groups[groups.length - 1];
        if (last && last.name === o.group) last.items.push([o, i]);
        else groups.push({ name: o.group, items: [[o, i]] });
      });
      // A device on its own is a title row. One with several ports keeps a
      // heading, so a following device is never read as one of its ports.
      return groups.map((g) => {
        const [only, index] = g.items[0];
        return g.items.length === 1 && !only.part
          ? option(only, index, only.name, true)
          : `<div class="gear" role="group" aria-label="${esc(g.name)}"><div class="gear-name">${esc(g.name)}</div>${g.items.map(([o, i]) => option(o, i, o.part || o.name, false)).join('')}</div>`;
      }).join('');
    };
    openDialog('<h3>Add a device</h3><p class="hint">Plugged in, and not in the project.</p><form id="use"><div class="choices" id="choices"></div>'
      + (plumbing && plumbing < others.length ? '<div class="more"><button type="button" id="show-all"></button></div>' : '')
      + `<div class="field"><label for="device-name">name in the project</label><input id="device-name" spellcheck="false" value="${esc(nameFor(others[chosen].kind))}"></div>`
      + '<div class="actions"><button type="button" data-cancel>Cancel</button><button class="primary" type="submit">Add</button></div></form>');
    const list = $('#choices', card);
    const draw = () => {
      list.innerHTML = choices();
      const toggle = $('#show-all', card);
      if (toggle) toggle.textContent = showAll ? 'Hide system ports' : `Show all (${plumbing} more)`;
    };
    draw();
    list.addEventListener('change', (event) => {
      chosen = Number(event.target.value);
      $('#device-name').value = nameFor(others[chosen].kind);
    });
    const toggle = $('#show-all', card);
    if (toggle) {
      toggle.addEventListener('click', () => {
        showAll = !showAll;
        if (!showAll && others[chosen].system) {
          chosen = others.findIndex((o) => !o.system);
          $('#device-name').value = nameFor(others[chosen].kind);
        }
        draw();
      });
    }
    $('#use').addEventListener('submit', async (event) => {
      event.preventDefault();
      const other = others[chosen];
      const name = $('#device-name').value.trim();
      const device = other.kind === 'grid' ? { kind: 'grid', model: other.model, port: other.name }
        : ['gamepad', 'audio-output', 'audio-input'].includes(other.kind) ? { kind: other.kind, device: other.name }
          : { kind: other.kind, port: other.name };
      const use = async (discard) => {
        try {
          await post('/api/use', { name, device, discard });
          closeDialog();
        } catch (error) {
          if (error.unsaved) askToLeave(error.message, () => use(true));
          else toast(error.message, true);
        }
      };
      use(false);
    });
  }

  async function savePresetDialog(module) {
    openDialog(`<h3>Save ${esc(module)} as a preset</h3><form id="save-preset"><div class="field"><label for="preset-name">preset name</label><input id="preset-name" spellcheck="false" value="my-${esc(module)}"></div><p class="hint">Kept in presets/ in the user data folder, for any project.</p><div class="actions"><button type="button" data-cancel>Cancel</button><button class="primary" type="submit">Save</button></div></form>`);
    $('#save-preset').addEventListener('submit', async (event) => {
      event.preventDefault();
      const preset = $('#preset-name').value.trim();
      if ((await attempt(() => post('/api/save-preset', { module, preset }))) !== undefined) {
        closeDialog();
        toast(`Saved the preset ${preset}`);
      }
    });
  }

  async function usePresetDialog(module) {
    const kind = S.modules.get(module).kind;
    const presets = await attempt(() => get('/api/presets'));
    if (!presets) return;
    const own = presets.presets.filter((p) => p.kind === kind);
    if (!own.length) {
      toast(`There is no preset of a ${kind}`);
      return;
    }
    openDialog(`<h3>Use a preset on ${esc(module)}</h3><form id="use-preset"><div class="field"><label for="preset-pick">preset</label><select id="preset-pick">${own.map((p) => `<option>${esc(p.name)}</option>`).join('')}</select></div><div class="actions"><button type="button" data-cancel>Cancel</button><button class="primary" type="submit">Use</button></div></form>`);
    $('#use-preset').addEventListener('submit', async (event) => {
      event.preventDefault();
      if ((await attempt(() => post('/api/use-preset', { preset: $('#preset-pick').value, module }))) !== undefined) closeDialog();
    });
  }

  // The settings of the computer Trama runs on.
  async function settingsDialog() {
    const settings = await attempt(() => get('/api/settings'));
    if (!settings) return;
    const sizes = settings.block_sizes.includes(settings.block_size)
      ? settings.block_sizes
      : [...settings.block_sizes, settings.block_size].sort((a, b) => a - b);
    const rate = S.card ? S.card.sample_rate : null;
    const hint = (frames) => `${rate ? `${(frames / rate * 1000).toFixed(1)} ms a block at ${rate / 1000} kHz. ` : ''}Smaller blocks shorten the delay between playing and hearing, and cost more CPU.`;
    openDialog('<h3>Settings</h3><form id="settings-form"><h4>Sound card</h4>'
      + '<div class="field"><label for="block-size">block size</label><select id="block-size">'
      + sizes.map((frames) => `<option value="${frames}"${frames === settings.block_size ? ' selected' : ''}>${frames} frames${frames === settings.block_size ? ' (now)' : ''}</option>`).join('')
      + `</select></div><p class="hint" id="block-hint">${esc(hint(settings.block_size))}</p>`
      + '<p class="hint">A new block size opens the project again with the sound card, so the music stops. It is kept for the next time Trama runs on this computer.</p>'
      + '<div class="actions"><button type="button" data-cancel>Close</button><button class="primary" type="submit">Apply</button></div></form>');
    $('#block-size').addEventListener('change', (event) => { $('#block-hint').textContent = hint(Number(event.target.value)); });
    $('#settings-form').addEventListener('submit', (event) => {
      event.preventDefault();
      applySettings(Number($('#block-size').value), settings.block_size, false);
    });
  }

  async function applySettings(blockSize, now, discard) {
    if (blockSize === now) {
      closeDialog();
      return;
    }
    try {
      await post('/api/settings', { block_size: blockSize, discard });
      closeDialog();
      toast(`Blocks of ${blockSize} frames`);
    } catch (error) {
      if (error.unsaved) askToLeave(error.message, () => applySettings(blockSize, now, true));
      else toast(error.message, true);
    }
  }

  // ---------- the top bar and the toolbar ----------

  $('#play').addEventListener('click', () => press('clock', 'play'));
  $('#bpm').addEventListener('change', (event) => {
    const bpm = Number(event.target.value);
    if (bpm > 0) control('clock', 'tempo', { move: { value: bpm } });
  });
  $('#autosave').addEventListener('change', (event) => attempt(() => post('/api/autosave', { on: event.target.checked })));
  $('#save').addEventListener('click', () => {
    if (S.project.folder) attempt(() => post('/api/save', {}));
    else browse('Save the scratch project as', 'save', (folder) => attempt(() => post('/api/save', { folder })));
  });
  $('#save-as').addEventListener('click', () => browse('Save as', 'save', (folder) => attempt(() => post('/api/save', { folder }))));
  $('#open').addEventListener('click', () => browse('Open a project', 'open', (folder) => open(folder, false)));
  $('#close').addEventListener('click', () => close(false));
  $('#warnings').addEventListener('click', () => {
    openDialog(`<h3>Warnings</h3>${S.warnings.map((w) => `<div class="warning">${esc(w)}</div>`).join('')}`
      + '<div class="actions"><button type="button" data-cancel>Close</button></div>');
  });
  $('#settings').addEventListener('click', settingsDialog);
  $('#add-module').addEventListener('click', addModuleDialog);
  $('#add-device').addEventListener('click', addDeviceDialog);
  $('#arrange').addEventListener('click', async () => {
    const places = arrange(true);
    for (const [name, place] of places) S.layout.set(name, place);
    render();
    for (const [name, place] of places) await attempt(() => post('/api/layout', { name, x: place.x, y: place.y }));
  });
  window.addEventListener('resize', queueDraw);

  watch();
}
