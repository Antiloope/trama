# The design system

The design system is one set of tokens and one set of parts, so that
everything on a page built from them looks and moves alike. They live in
`crates/trama/src/page/design`, are embedded in the program, and are
served under `/design`. The server's address followed by `/design`
(`http://localhost:8726/design`) opens a page that shows every part in each
of its states, in both themes, so a change can be checked on the real thing.

| File                         | What it holds                                         |
|------------------------------|-------------------------------------------------------|
| `tokens.css`                 | every colour, size, radius, shadow and duration       |
| `parts.js`                   | imports every part; also exports `say`, `hang`, `ICONS`, `iconSvg`, `shortcut` and `matches` |
| `parts/*.js`                 | one part each, a Custom Element in its own ES module   |
| `parts/shared.js`            | what the parts share: the styles of objects and drawn things, shortcuts |
| `fonts/`                     | DM Sans, DM Mono and Carlito in woff2, with their licences |
| `index.html`, `design.css`, `design.js` | the page at `/design`                      |

There is nothing to build: the browser loads these files as they are.
`crates/trama/src/server/page.rs` lists every file the server serves, the
page's and the design system's, and a test fails when a file of
`crates/trama/src/page` is missing from that list. Trama's own page, at
the server's address, is built from these parts.

## Using it on a page

```html
<link rel="stylesheet" href="/design/tokens.css">
<script type="module" src="/design/parts.js"></script>

<t-button look="primary">Save and open</t-button>
<t-knob label="cutoff" min="20" max="20000" value="1450" unit="Hz" curve="exponential"></t-knob>
```

A page's own CSS uses the tokens (`var(--accent)`, `var(--space-3)`,
`var(--radius-box)`) and writes no colour of its own; a size of its own
is only for what sits inside a part and matches it, such as a jack's.

## Themes

Every colour token is `light-dark(light, dark)`. A page follows the
system's theme; `data-theme="light"` or `data-theme="dark"` on any element
fixes the theme of everything inside it, menus and dialogs included.

## Two materials

**What you touch is an object; what you read is drawn.**

- **Objects** (boxes, keys, the primary action, knobs, faders) are round
  and raised, lit from above, cast a shadow, and sink when pressed. When
  on, they rise over a short line of light.
- **Drawn things** (the side panel, the detail of a box, menus, dialogs,
  messages, section titles, secondary buttons) are thin lavender lines on
  squared paper or frosted glass, with DM Mono labels and no shadow of
  their own; what floats casts the shadow of what is above everything.

Both share the ink (the accent), the lights, the radii and the type:

- **Lights:** what is live glows, a fixed value is filled ink, off is an
  outline, missing is red.
- **Radii:** 20 for boxes, frames and sheets, 16 for menus, 14 for wells,
  10 for items inside a menu, 8 for rows and keys, and fully round for
  buttons and fields.
- **Type:** Carlito names objects, DM Sans names drawn things, DM Mono is
  for values and labels.

## Typefaces

DM Sans, DM Mono and Carlito are bundled under the SIL Open Font License
1.1, each with its licence in `fonts/OFL-*.txt`, and `tokens.css` declares
them, so every computer shows the same page. DM Sans (its weight and
optical size axes) and DM Mono (400 and 500) are cut down to Latin, with
punctuation, arrows and the mathematical minus. Carlito's licence reserves
its name for copies that are not changed, so it is served whole, only
compressed. Symbols a typeface lacks, such as ⌘ and ⇧, come from the
system's.

## Tokens

| Group      | Tokens |
|------------|--------|
| surfaces   | `--bg`, `--surface`, `--raised`, `--highest`, `--line` |
| ink        | `--ink`, `--mute`, `--accent`, `--on-accent`, `--soft`, `--on-soft` |
| problems   | `--error`, `--error-line`, `--error-fill` |
| ports      | `--audio`, `--control`, `--notes`, `--clock`, `--lights` |
| zones      | `--zone-1` to `--zone-8`: the zones of a grid's pads, eight hues at the lightness of the ports |
| lights     | `--lit`, `--unlit` |
| the plan   | `--paper`, `--dots`, `--grid`, `--plan-line`, `--plan-edge`, `--plan-label`, `--plan-fill`, `--plan-hover`, `--frost`, `--frost-blur`, `--scrim` |
| objects    | `--object`, `--object-shadow`, `--object-on`, `--object-on-shadow`, `--object-pressed`, `--object-pressed-shadow`, `--primary-shadow`, `--well`, `--well-shadow`, `--hole`, `--sheath`, `--plug` |
| depth      | `--box`, `--box-shadow`, `--box-up-shadow`, `--float-shadow` |
| focus      | `--focus-ring`: a 3 px halo stuck to the edge, shown only for the keyboard |
| type       | `--font-name`, `--font-ui`, `--font-mono`; `--text-title` 24, `--text-panel` 18, `--text-heading` 15, `--text-body` 13, `--text-small` 12, `--text-label` 11, `--text-caps` 10.5, `--text-box-name` 30 |
| space      | `--space-1` to `--space-6`: 4, 8, 12, 16, 24, 32 px |
| sizes      | `--row` and `--button` 28 px, `--button-large` 34 px, all 44 px on a touch screen; `--panel-width` 280 px; `--plan-grid` 12 px |
| radii      | `--radius-box` 20, `--radius-menu` 16, `--radius-well` 14, `--radius-item` 10, `--radius-key` 8, `--radius-round` |
| motion     | `--quick` 120 ms, `--draw` 220 ms, `--reveal` 260 ms, `--theme-change` 200 ms, `--ease`; all 0 with reduced motion |

Lines that can be touched (drawn buttons, fields, menus) use `--plan-edge`,
a solid colour with 3:1 contrast against what is behind it in both themes;
`--plan-line` is for lines that are only read.

## Parts

Each part's module starts with what its attributes, events and methods
are. In short:

| Part | What it is |
|------|------------|
| `<t-button>` | a button: `look="object"`, `"primary"` (the one action a dialog or a problem is for) or `"drawn"`; `toggle`, `on`, `momentary`, `light`, `danger`, `icon`, `size="large"`, `disabled` |
| `<t-choices>` | one choice among a few `<option>`s: keys over their lights, which go on to a second line when they do not fit, in a frame with `label`, or a drawn strip; `change` |
| `<t-field>` | a drawn text field, with `icon` and a shortcut in `keys`; `invalid`, `readonly`; `change` |
| `<t-number>` | a sunk number field with its `unit`: typing, − and +, ↑ ↓, or dragging the unit sideways |
| `<t-select>` | a choice among many `<option>`s, in a drawn field that opens a menu |
| `<t-knob>` | a cap in a ring of 21 lights; a span on a curve, from the centre, or moved by a cable (`source`, `kind`) |
| `<t-fader>` | a cap on a slot beside a ladder of 14 lights; 0 dB at 85 % of the travel |
| `<t-ladder>` | a drawn ladder of 14 steps, for a value read on the plan |
| `<t-light>` | a light: `state` live, fixed, off or missing; `colour` |
| `<t-keycap>` | a shortcut as a key cap, written the way this computer writes it |
| `<t-icon>` | a drawn 16 px icon by `name`; `ICONS` lists them |
| `<t-panel>` | the side panel: squared paper, a ruler, slots `head` and `foot` |
| `<t-section>` | a section title of a drawn list |
| `<t-frame>` | a drawn frame named by its `label` |
| `<t-row>` | a row of a drawn list: its jacks' colours, a count or a `state`; `selected` |
| `<t-empty>` | where nothing is yet: a dashed outline and a line on how to fill it |
| `<t-box>` | a module's or a device's front: head, middle, strip of `<t-jack>`s; `selected`, `held`, `device`, `missing`; `light="missing"` lights a device red too |
| `<t-jack>` | a jack: `kind`, `dir`, `name`, `connected`, `selected`; `count` folds that many jacks into one, `picked` numbers it among those picked for one drag, `colour` rings it in another token's colour; `target` and `dim` while a cable is dragged; `to` says what it is connected to, for a screen reader; 44 px wide on a coarse pointer |
| `<t-cables>` | a layer of hanging cables between jacks; `look` cable, light or missing; `lit` draws the light back over a cable, `count` writes how many it carries, `selected` lights it; a cable with an `id` can be clicked, which fires `choose`, and right-clicked, which fires `menu`, along a band 44 px wide on a coarse pointer; it follows its jacks when the canvas around it is scaled |
| `<t-sheet>` | the detail of what is selected, on frosted glass, with a leader line to its box, from below it or across from beside it; `problem` |
| `<t-menu>` | a floating menu of `items`, with submenus, shortcuts, a chosen dot and destructive rows |
| `<t-dialog>` | a modal sheet with a heading, a lead line and actions; Escape cancels, ↵ presses the primary, as the focus stays on the dialog when it has no field; one that asks nothing, such as the finder, has no heading and is named by its `label` |
| `<t-message>`, `say()` | a short message at the bottom centre: 4 s, 8 s with an action, or until a live one ends |
| `<t-banner>` | a problem with the whole page, across the top until it is gone |
| `<t-tooltip>` | a drawn label with a name and a shortcut, after half a second or on keyboard focus |

Every part that can be pressed or moved works with the keyboard and shows
the focus halo, and a problem always shows the error icon and text, never
colour alone.

## Adding or changing a part

1. Write it in `parts/`, starting from `shared.js`: `shade()` gives it a
   shadow root with the shared styles, and `define()` names it. Use only
   tokens for colours, sizes and durations.
2. Import it in `parts.js` and list the file in
   `crates/trama/src/server/page.rs`.
3. Show it on the design page, in each of its states.
4. Look at it in both themes, with the mouse, the keyboard and, where it
   moves, with reduced motion.
