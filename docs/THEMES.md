# Theme Contract

**Reviewed:** 2026-12-07

**Status:** Dark-by-default appearance, paired dark and light slots, one unified
`ThemePalette` shape and validator, live preview Theme menu, declarative user
theme files (`<config dir>/noter/themes/<slug>.toml`), and the offline
`noter theme list` / `noter theme check FILE` commands are implemented.

## Screenshots

These views show the [same Markdown file](assets/noter-demo.md) as the
[default Dark theme](../README.md). Switch to Text Mode to see the exact
source, including the Markdown delimiters.

### Light in Markdown Mode

![Noter editing Markdown in the Light theme](assets/noter-light.png)

### Light in Text Mode

![Noter showing exact Markdown source in Text Mode](assets/noter-light-text.png)

### Green Screen (CRT) in Markdown Mode

![Noter editing Markdown in the Green Screen CRT theme](assets/noter-green-screen.png)

## Principles

Themes may change presentation, never document semantics or privacy behavior.
Every theme uses the same native text shaping, bundled document font, editing
model, accessibility tree, and local-only data path. Switching themes repaints
the window without mutating the document or triggering a document re-layout.

## Default, appearance, and slots

- **Dark is the default.** A clean configuration opens in Dark even on a light
  desktop. Existing configurations with `theme = "system"` remain System.
- **Appearance (`System`, `Dark`, `Light`):** `Dark` shows the dark-slot theme,
  `Light` shows the light-slot theme, and `System` follows the desktop
  appearance live by swapping between the configured dark slot and light slot.
- **Built-in themes:** Dark, Light, Green Screen, and Amber Screen. Green
  Screen and Amber Screen keep their bright phosphor body text (`#AEFFB5` and
  `#FFD789`) and white strong text (`#FFFFFF`), are selectable for the dark
  slot, and are never the default.
- **Follow Omarchy (Linux):** On Linux, either slot can select `Follow Omarchy`
  to adapt to the session `colors.toml` palette within 4.5:1 contrast bounds
  without executing external programs or making network requests.

## Unified palette shape and validator

Every built-in theme and every user theme file produces one complete opaque
`ThemePalette` (`bg`, `surface`, `window`, `raised`, `active`, `outline`,
`text`, `strong_text`, `muted`, `accent`, `success`, `warning`, `error`,
`info`, `selection`, `selected_text`) and passes through one shared fail-closed
validator (`ThemePalette::validate` in `src/theme.rs`). No color literals exist
in `src/theme.rs` outside the four built-in palette constants.

The shared validator requires:

- `text` and `strong_text` against `bg` at 7:1 or better;
- `success` against `surface` and `window` at 7:1 or better;
- `muted`, `accent`, `info`, `warning`, and `error` against `bg` (plus `warning`
  and `error` against `surface`, and `error` against `window`) at 4.5:1 or
  better;
- `selected_text` against `selection` and `active`, `text` against `raised`,
  and `strong_text` against `active` at 4.5:1 or better;
- `outline` against `surface` at 3:1 or better; and
- opaque colors for every palette field.

Built-in accents are additionally tested to exclude saturated magenta or neon
hues. An invalid palette fails closed to the slot's built-in (`Dark` or
`Light`) with a one-line reason naming the failing role and measured ratio.

## Try Rain on Paper

[Rain on Paper](themes/rain-on-paper.toml) is an optional light palette.
It pairs warm paper (`#f8f2e7`) with graphite text (`#2b2923`). Mineral
teal (`#235a58`) marks links and accents. A pale moss selection
(`#d5e5dc`) keeps selected text dark (`#1e2f29`). Body contrast is
13.05:1 and selected text contrast is 10.76:1.

From a checkout, run `noter theme check docs/themes/rain-on-paper.toml`.
Choose **Theme > Open themes folder**, then copy just that file there.
Reopen **Theme**, hover **Rain on Paper** to preview, and press Escape
to cancel or click to select it. The toolbar shows **Custom** for local
themes. Hover the button to see the full name. No sample is installed
automatically.

The original digital colors were proposed in
[#166](https://github.com/blisspixel/noter/issues/166), inspired by
Sanzō Wada's approach to color combinations. No plate or edition artwork
is included. The TOML is covered by this repository's
[Apache License 2.0](../LICENSE).

On Linux ARM64, the validator accepted the palette. A native X11 comparison
with Dark and Light at 100% and 120% editor zoom covered the same demo
text in Markdown and Text modes, including a local link and emphasis,
inline code, the focused Find field, selection and caret. Canceling the
preview restored Dark. This comparison used an isolated preferences folder.

## Declarative user theme files

User themes are plain local TOML files placed in the platform themes folder:

- Linux / BSD: `$XDG_CONFIG_HOME/noter/themes/<slug>.toml` (or
  `~/.config/noter/themes/<slug>.toml`)
- macOS: `~/Library/Application Support/noter/themes/<slug>.toml`
- Windows: `%APPDATA%\noter\themes\<slug>.toml`

Opening the Theme menu rescans this folder so newly added files appear without
a restart, and offers **Open themes folder**. Each card previews the theme on
hover or keyboard focus and commits on click or Enter.

Format rules:

- Slug matches `^[a-z0-9_][a-z0-9._+-]*$` (at most 64 ASCII bytes, no `..`).
- Regular file only (symlinks are refused), maximum size 16 KiB (16,384 bytes).
- Required fields: `schema = 1`, `name = "..."`, and strict `#rrggbb` values
  for `bg`, `surface`, `text`, `muted`, `accent`, `success`, `warning`,
  `error`, `info`, and `selection`.
- Optional fields: `slot = "dark" | "light"` and strict `#rrggbb` overrides for
  `window`, `raised`, `active`, `outline`, `strong_text`, and `selected_text`.
- Unknown keys, duplicate keys, unknown tables, non-`#rrggbb` values, and
  unsupported schema versions are refused with a one-line error.
- No scripts, shaders, assets, fonts, URLs, commands, key bindings, or network
  access are accepted.

From the terminal, `noter theme list` lists built-in and local user themes and
`noter theme check FILE` prints the validator report without making any network
request.
