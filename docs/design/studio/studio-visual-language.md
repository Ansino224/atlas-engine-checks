# Studio visual language: functional minimalism for a native engine editor

Status: design, decided (delegated to the lead engineer 2026-10-17): the owner chose the direction, this document fixes the details. The Studio's own values since 2026-11-29 are the owner's approved canvas (sections 5.6 and 9.4, decision VL-13); the changes the owner approved on 2026-12-26 and nobody has built yet are in section 5.7. The tokens, themes, component specs, icon set, status rings and the [gallery](../../reference/ui-gallery.html) are implemented in [`atlas-ui-style`](../../modules/atlas-ui-style.md); the widgets that draw them (`atlas-ui`) are not built yet. This document **supersedes the values** (not the structure) of [ui-style-library](ui-style-library.md) sections 2 and 3 and the component look of its section 4; the rules of its sections 5 to 9 stand. Since 2026-11-28 it is also the one home of every visual value that [studio-ux](studio-ux.md) section 2 and the [mockup](../../archive/design/studio-mockup.html) used to give (decision VL-9). It builds on [studio-ux](studio-ux.md) (navigation, workflow), [studio-panel-set](studio-panel-set.md) (the ten-window minimum), [accessibility](accessibility.md) (contrast, focus, reduced motion), [text-and-fonts](text-and-fonts.md) (families, shaping) and [studio-responsiveness](studio-responsiveness.md) (latency budgets).

The request, in the owner's words: the interface must not look AI-made; the references are a Linear-style issue list with its sidebar and a Raycast-style command palette; the target is "functional minimalism: precise typography, strong visual hierarchy, few colours, subtle dividers and compact controls".

## 1. Principles

1. **The tool disappears; the content is the interface.** Entities, components, assets, `ATL-` codes and milliseconds are what the eye should land on. Chrome is grey, small and quiet.
2. **Hierarchy comes from weight, tone and position, then size.** One body size (13 px) carries almost everything; primary, secondary and tertiary text tones and a medium weight make the structure. Large type is rare (a palette input, a dialog title, the project hub title).
3. **Colour carries meaning only.** One accent (selection edge, focus, primary action, link, the running status) and three semantic colours (success, warning, danger). Everything else is a near-grey with a slight cool bias. A screen with nothing wrong and nothing selected is grey.
4. **Structure is a one-pixel line or a one-step surface change, never both.** Dividers are hairlines at very low contrast; groups are bands one step lighter; floating layers are the only things with a shadow.
5. **Dense by default, comfortable on request, keyboard first.** Compact density (24 px rows, 13 px type) is the default; every action has a command id, a palette entry and, where it earns one, a key chip shown next to it.
6. **Every number is a token** that `atlas-ui-style` can express and test (logical pixels, 4 px grid), and **every colour pair is audited** (section 5.4). A rule that cannot be tested is written as a checklist item and reviewed.

## 2. What we take from the two references, and what we improve

| | Taken from reference 1 (Linear-style list and sidebar) | Taken from reference 2 (Raycast-style palette) | Improved here |
|---|---|---|---|
| Layout | sidebar with icon plus label items; compact "New" button beside an icon-only search button; section label in muted small text; collapsible groups; header row with title, count and a dashed "+ Filter" chip | one floating panel; a large search field with a muted placeholder and a keycap hint at the right; hairline under it; small section labels; footer with the primary hint and "Actions" | one grammar for all three (list, palette, tables): same row anatomy, same selected rectangle, same keycap, same section label |
| Rows | priority-bars icon, muted id, thin status ring, title in primary text; 1 px very low contrast dividers | 20 px icon, name, inline muted subtitle, right-aligned muted type label; selected row is a lighter rounded rectangle | ids and numbers in a **mono face with tabular figures**; status ring shapes differ per status (colour is never the only signal, section 9.3); a tertiary tone defined and audited (the references use two or three greys with no rule) |
| Colour | almost none; one green for "in review" | none (the app icons carry the colour) | a **written rule** (section 5): neutral ramp of 17 named steps, one accent, three semantics; selected row is neutral, the accent marks focus and the current tab |
| Contrast | very low contrast metadata and dividers (some metadata is below 3:1) | muted subtitles and labels around 3:1 | **every text step is at least 4.5:1 on every surface it can sit on**, including hovered and selected rows; dividers have a measured floor (1.15:1) and a ceiling by design; high contrast is a real theme (7:1 text, 3:1 dividers) |
| Shape | about 6 px radius on rows, a quiet button | about 12 px radius on the panel, soft shadow | radii capped at 6 px on controls and 10 px on floating panels; the 12 px of the reference is a mild case of "too round" for a dense tool |
| States | hover is a lighter rectangle | selected is a lighter rectangle | all eight states are designed for every component (rest, hover, pressed, focused, selected, disabled, error, loading); focus is a **visible 2 px ring**, which neither reference shows |
| Motion | not visible | not visible | 60 ms for hover colour, 80 ms for press and focus, 120 ms for menus, 180 ms for the palette; all zero with reduced motion |

What we deliberately do **not** copy: the purple wallpaper and window chrome of the first image (decoration), the soft app-icon colours in the second image (they are app content; our icons are one-colour line icons), the very large type of the palette input (we use 16 px, still the largest text on screen), the avatar and presence dot (no accounts in the editor).

## 3. The "not AI-looking" checklist

This list is part of the design and part of review. Items marked **[test]** are enforced by a test in `atlas-ui-style`; the others are review items.

- [ ] No purple or blue gradients, anywhere. No gradient on a button, a panel or a background (the system has no gradient token; every colour is a flat role).
- [ ] No glassmorphism, no blur used for decoration, no translucency except the modal scrim. **[test]** (only `scrim` has alpha)
- [ ] No glow: no coloured shadow, no outer light on focus (the focus ring is a flat 2 px line). 
- [ ] No emoji and no decorative icon-in-a-circle cards. Icons are thin line icons used only where they clarify.
- [ ] Radius: controls at most 6 px, floating panels 8 to 10 px, pills only for counters. **[test]**
- [ ] Shadows only on floating layers (menu, popover, tooltip, toast, dialog, palette); panels and cards are flat. **[test]**
- [ ] No hero areas: no big headline blocks, no illustration, no marketing copy. An empty panel is blank unless there is an action to offer; then it shows that one action and nothing else (2026-11-28, lead decision on audit AU-14; the interface rule forbids explanatory text).
- [ ] Colour is never decoration: only status, selection, error and focus use colour. **[test]** (neutral roles have chroma 0.02 or less; the accent family is one hue)
- [ ] No centred layouts for tools: content is left-aligned, columns line up on a 4 px grid.
- [ ] No grid of cards made of icon, title and a one-line description for navigation. Navigation is a list with an icon, a label and at most a key chip.
- [ ] No lorem ipsum or placeholder names: every sample uses real engine content (entities, components, assets, `ATL-` codes, frame times in ms, units).
- [ ] One accent. A second accent colour in the UI chrome of any screenshot is a bug; the viewport state colours of section 5.5 are not accents.
- [ ] Type: at most three weights (400, 500, 600) and three tones of text in one view.
- [ ] Alignment: numbers right-aligned and tabular where they form columns; labels baseline-aligned with values.

## 4. The product, in one paragraph (what the design is for)

A developer or technical artist sits in front of Atlas Studio for hours: scenes, assets, a console that scrolls, and a viewport that is the only large coloured area. They glance at it, search it, and drive it from the keyboard. The reference feeling is a good terminal plus a good issue tracker: **cold, exact, dense, calm**. The colour world is the engineering bench: graphite and steel greys (the neutral ramp), the cyan-blue of a measuring instrument's display (the accent), the amber of a warning lamp, the green and red of an oscilloscope trace and a fault light. **Signature**: the **keycap chip** and the **mono id**. Every row that can be run, opened or jumped to carries its key chip or its `ATL-` id in the same small mono style, so the editor reads as a list of addressable things.

## 5. Colour

### 5.1 The system

- **Neutrals** are OKLCH colours with chroma 0.002 to 0.010 and hue 265 (a slight cool bias, nearly grey). One ramp per theme, 17 named steps, each with one job. Hue and chroma are the same on every step of a theme, only lightness moves; this keeps the greys related instead of random.
- **Accent**: a cyan-blue, hue 235 (dark) and 240 (light), chroma 0.11 to 0.14. It is used for: the focus ring, the primary button fill, the current tab underline, the selected-edge of checkboxes, switches, radios and sliders, links, the "running" status ring, the override marker. Nothing else.
- **Semantic**: success (hue 150), warning (hue 75 to 85), danger (hue 25 to 27). Used for status rings, error text and borders, destructive buttons, console levels. They are never used for decoration, and never for a surface fill larger than a button.
- **Selection is neutral**: a selected row or item is a lighter rectangle (`bg_selected`), not a coloured one. This follows both references and keeps the viewport the only colourful area.
- **Dark is the default.** Light is designed separately (not an inversion): surfaces are near white with one step of grey between app, band and hover, and text is near black. **High contrast** (black with white text, 2 px edges and a yellow focus ring) is a theme of `atlas-ui-style` for game interfaces only. The owner refused it for the Studio on 2026-12-26: the Studio offers dark and light, and nothing here asks a builder of a Studio screen for a high contrast form.

### 5.2 Neutral steps (what each is for)

| Step | Role token | Job |
|---|---|---|
| 1 | `bg_app` | the window, the sidebar, the strips between panels, the tab strip, the status bar |
| 2 | `bg_input` | the inside of fields and boxes (inset: darker than its surroundings in dark, white in light) |
| 3 | `bg_panel` | the default surface of a panel and of the content area |
| 4 | `bg_band` | a group header band and other quiet strips on a panel |
| 5 | `bg_overlay` | menus, popovers, the command palette, dialogs, toasts, tooltips |
| 6 | `bg_raised` | buttons, headers, cards above a panel |
| 7 | `bg_hover` | a row or button under the pointer |
| 8 | `bg_pressed` | a row or button while pressed |
| 9 | `bg_selected` | the selected row, item or toggled button |
| 10 | `bg_keycap` | the fill of a keycap chip |
| 11 | `border` | **divider**: hairlines between rows, panels and bands (subtle) |
| 12 | `border_strong` | the edge of a button, chip or keycap whose label identifies it (soft) |
| 13 | `border_control` | the edge of an input or any control with no label (3:1) |
| 14 | `text` | primary text: names, values, titles |
| 15 | `text_muted` | secondary text: labels, descriptions, inactive tabs, sidebar items at rest |
| 16 | `text_tertiary` | metadata: ids, units, hints, placeholders, section labels, table headers |
| 17 | `text_disabled` | unavailable controls (kept at 3:1, WCAG exempts it, we do not) |

Elevation in dark is lightness: app < panel < band < overlay < raised < hover < pressed < selected < keycap (a test asserts the order). In light, surfaces are near white and the steps go down for hover, pressed and selected.

### 5.3 Values

Dark (default). Hex values are exact (a golden test pins the main ones).

| Token | Hex | OKLCH (L C h) |
|---|---|---|
| `bg_app` | `#141518` | 0.195 0.006 265 |
| `bg_input` | `#0f1013` | 0.175 0.006 265 |
| `bg_panel` | `#1a1c1f` | 0.225 0.006 265 |
| `bg_band` | `#202225` | 0.250 0.006 265 |
| `bg_overlay` | `#212326` | 0.255 0.006 265 |
| `bg_raised` | `#242528` | 0.265 0.006 265 |
| `bg_hover` | `#292a2d` | 0.285 0.006 265 |
| `bg_pressed` | `#2c2e31` | 0.300 0.006 265 |
| `bg_selected` | `#2f3033` | 0.310 0.006 265 |
| `bg_keycap` | `#333437` | 0.325 0.006 265 |
| `border` | `#313336` | 0.320 0.006 265 |
| `border_strong` | `#4b4d50` | 0.420 0.006 265 |
| `border_control` | `#727479` | 0.560 0.008 265 |
| `text` | `#edeef1` | 0.950 0.004 265 |
| `text_muted` | `#b4b6ba` | 0.775 0.006 265 |
| `text_tertiary` | `#96989c` | 0.680 0.006 265 |
| `text_disabled` | `#707175` | 0.550 0.006 265 |
| `accent` / `_hover` / `_pressed` | `#5eb6e6` / `#77c5f2` / `#4aa3d2` | 0.74 0.11 235 / 0.79 0.10 235 / 0.68 0.11 235 |
| `text_on_accent` | `#050f15` | 0.16 0.02 235 |
| `focus_ring` | `#7bd0f9` | 0.82 0.10 230 |
| `success` | `#62c37a` | 0.74 0.14 150 |
| `warning` | `#eebc4a` | 0.82 0.14 85 |
| `danger` / `text_danger` | `#f05653` / `#ff8a82` | 0.66 0.19 25 / 0.76 0.15 25 |
| `override_marker` | `#5eb6e6` | the accent |
| `scrim` | `#00000096` | black, 59 percent |

Light.

| Token | Hex | | Token | Hex |
|---|---|---|---|---|
| `bg_app` | `#eff0f2` | | `border` | `#dee0e2` |
| `bg_input` / `bg_raised` / `bg_overlay` | `#ffffff` | | `border_strong` | `#ccced1` |
| `bg_panel` | `#f9fafb` | | `border_control` | `#7e8085` |
| `bg_band` | `#f1f2f4` | | `text` | `#181b1f` |
| `bg_hover` | `#e8e9ec` | | `text_muted` | `#4a4d53` |
| `bg_pressed` | `#d7d9dc` | | `text_tertiary` | `#5b5e63` |
| `bg_selected` | `#dee0e3` | | `text_disabled` | `#84868b` |
| `bg_keycap` | `#e6e8eb` | | `accent` / `_hover` / `_pressed` | `#006a9d` / `#005b88` / `#004d74` |
| `focus_ring` | `#006a9d` | | `text_on_accent` | `#fcfcfc` |
| `success` | `#298646` | | `warning` | `#a06b01` |
| `danger` / `text_danger` | `#b7191c` / `#a50e15` | | `scrim` | `#0000006e` |

High contrast (game interfaces only, 5.1): surfaces `#000000` (app, input), `#090909` panel, `#121212` band, `#0d0d0d` overlay, `#161616` raised, `#333333` hover, `#383838` pressed, `#002f56` selected (the one place a hue is used for fill), `#303030` keycap; `border` `#868686`, `border_strong` `#bebebe`, `border_control` `#dedede`; text `#ffffff` / `#e8e8e8` / `#dedede` / disabled `#aeaeae`; accent `#9cdaff`, focus ring `#ffefb2` (yellow, so it is distinct from the accent), success `#70ec90`, warning `#ffe47d`, danger `#ff847d`. All edges are 2 px.

### 5.4 Contrast rules and measured results

The audit (`audit_theme`) holds every built-in theme to these minimums; a user theme runs the same audit when installed.

| Promise | Dark and light | High contrast |
|---|---|---|
| text (primary, secondary, tertiary, danger text, text on fills) | 4.5:1 | 7:1 |
| control edges, indicators, focus ring, status colours | 3:1 | 4.5:1 |
| disabled text | 3:1 | 4.5:1 |
| **divider** (`border` against a surface) | 1.15:1 | 3:1 |
| **soft edge** (`border_strong`: buttons, chips, keycaps) | 1.3:1 | 4.5:1 |
| **fill step** (selected row and keycap fill against their surface) | 1.15:1 | 1.3:1 |

Measured (2026-10-17, `atlas-ui-style` golden run; surfaces are app / panel / band / raised / overlay unless stated):

| Pair | Dark | Light | High contrast |
|---|---|---|---|
| `text` on all 9 surfaces and states | 11.4 to 16.4 | 12.2 to 17.3 | 11.7 to 21.0 |
| `text_muted` on all (lowest is the selected row) | 6.5 to 9.4 | 6.0 to 8.5 | 9.6 to 17.1 |
| `text_tertiary` on all (lowest is the selected row) | **4.57** to 6.58 | **4.60** to 6.51 | 8.7 to 15.6 |
| `text_disabled` on app / panel / band / raised / overlay | 3.75 / 3.50 / 3.27 / 3.14 / 3.23 | 3.20 / 3.49 / 3.25 / 3.64 / 3.64 | 8.2 to 9.5 |
| `border` (divider) on app / panel / band / raised / overlay | 1.44 / 1.35 / 1.26 / 1.21 / 1.24 | 1.16 / 1.27 / 1.18 / 1.32 / 1.32 | 4.97 to 5.77 |
| `border_strong` (soft edge), same surfaces | 2.15 / 2.01 / 1.88 / 1.81 / 1.86 | 1.38 / 1.51 / 1.41 / 1.58 / 1.58 | 9.7 to 11.3 |
| `border_control` (field edge), lowest on a surface | 3.28 | 3.47 | 13.4 |
| selected row against app / panel / overlay | 1.38 / 1.29 / 1.19 | 1.16 / 1.27 / 1.32 | 1.54 / 1.46 / 1.43 |
| keycap fill against panel / overlay | 1.37 / 1.27 | 1.17 / 1.23 | 1.51 / 1.47 |
| `accent` on surfaces (lowest on a selected row) | 5.85 to 8.43 | 4.47 to 5.92 | 9.0 to 13.9 |
| `success` / `warning` / `danger` on a selected row | 6.04 / 7.49 / 3.87 | 3.46 / 3.45 / 5.01 | 9.1 / 10.8 / 5.7 |
| `text_on_accent` on accent / hover / pressed | 8.58 / 10.18 / 6.87 | 5.77 / 7.18 / 8.85 | 13.9 / 16.7 / 11.5 |

Weakest links, stated honestly: dark `danger` on a selected row (3.87, above the 3:1 promise, below 4.5:1: a failed status ring is also a distinct shape, and danger text uses the lighter `text_danger`); light `success` and `warning` on a pressed row (3.2, status rings are 3:1 graphics); light dividers on the app surface are 1.16:1 (above the 1.15 floor by design: a divider should be found, not seen). Tertiary text is the closest to the line (4.57 and 4.60); a new surface step lighter than `bg_selected` in dark would break it, which the audit would report.

The three themes **pass the audit for every component in every state** (55 components, 8 states, 3 themes), see section 12.

### 5.5 Viewport tokens (added 2026-11-28, lead decision on audit AU-23)

The 3D view is the one coloured area, and its state colours are not UI colours. They are named tokens of the theme, in their own `viewport.*` group, audited like the others, and they never appear outside the viewport and its gizmos:

| Token | Value (all themes unless a theme overrides) | Use |
|---|---|---|
| `viewport.selection` | `#ff9a3c` (orange) | selection outline of objects in the 3D and 2D view |
| `viewport.hover` | `#ffd84a` | the gizmo handle or object under the pointer |
| `viewport.axis_x` | `#e5534b` | the X axis: gizmo handles, axis gizmo, the readout of a drag, the axis letters of the inspector (O3), the grid's line |
| `viewport.axis_y` | `#5cc46b` | the Y axis, in the same places but the grid |
| `viewport.axis_z` | `#4f8fe0` | the Z axis, in the same places |
| `viewport.grid_minor`, `grid_major` | neutral steps set by the viewport ground pass | ground grid lines |
| `viewport.camera_body`, `camera_lens` | neutral light and dark steps, 3:1 against each other and the clear colour | the camera model (2026-12-19) |
| `viewport.camera_frame` | neutral light step; orange when selected; a quarter of its opacity beyond the view rectangle | the frame of a camera |

**The axis tokens in code** (UNS-2, 2026-12-24): `atlas_ui_style::viewport::AXIS_COLORS`, the one place of the three values; no screen writes them. A letter in an axis colour takes `axis_text`: the token on a dark surface (3:1; worked out from the values, 4.1 to 9.1 on the panel and the overlay plate of the dark themes), 56 percent of it on a light one, where the token is too pale (4.5:1; worked out from the values, 5.9 to 8.6).

**The camera in the view** (2026-12-19; behaviour in [camera-system](../rendering/camera-system.md#6-studio) section 6). Model: 0.4 m long, between 24 and 72 logical pixels on the screen; hidden behind something, a quarter of its opacity; the live mark is a filled disc a third of the body's height. Frame: lines of 1 px, the view rectangle 2 px; handles 8 px. Inset: 20, 25 (default) or 40 percent of the view's width, 12 px from the edges and 8 px between insets, radius 8, a header of 24 px; none when it would be under 160 px wide. Looking through: bars in `bg_base`, an outline of 2 px in `viewport.selection`, the name and its buttons on the plate of the view buttons.

Why orange and not the accent: engine users read an orange outline as "selected in the scene" (Unity and Godot do the same), and an accent-blue outline would be lost against a sky. This is the one exception to "one accent" (section 3): a viewport token is a state colour of the view, not a second UI accent, so the checklist item reads "a second accent colour **in the UI chrome** is a bug". The audit checks each viewport token against the viewport's clear colour and the ground at 3:1.

### 5.6 The Studio theme (the approved canvas, 2026-11-29)

The owner approved a canvas of the Studio on 2026-11-29 (scene workspace, inspector, docking, visual system). Its values are the **Studio theme**, `Theme::studio()` of `atlas-ui-style`: a dark theme with the dark minimums of section 5.4, used by Atlas Studio (the dark choice of the Studio is this theme; the in-game interface keeps the dark theme of section 5.3). The canvas named nine colours; the other roles are derived so that the audit passes (`contrast_audit_passes_with_the_new_palette`). The accent of this theme is a blue (`#4c8dff`), and the selected row is the accent at 26 percent over the panel: the owner's canvas replaces decisions VL-2 and VL-3 for the Studio (see VL-13).

| Role | Canvas name | Hex | | Role | Hex |
|---|---|---|---|---|---|
| `bg_app` | background | `#121419` | | `bg_band` | `#1f232a` |
| `bg_panel` | panel | `#1a1d23` | | `bg_overlay` | `#20242b` |
| `bg_raised` | raised | `#262a33` | | `bg_hover` | `#2a2f39` |
| `bg_input` | field | `#23272f` | | `bg_pressed`, `bg_keycap` | `#30353f` |
| `text` | text | `#e8eaee` | | `bg_selected` | `#263754` |
| `text_muted` | secondary | `#a9afba` | | `border` | `#323845` |
| `accent`, `override_marker` | accent | `#4c8dff` | | `border_strong` | `#3c4250` |
| `warning` | warning | `#f0b429` | | `border_control` | `#717887` |
| `danger` | error | `#f2555a` | | `text_tertiary` | `#9ba2ae` |
| `success` | (the Y axis) | `#5cc46b` | | `text_disabled` | `#6e7581` |
| `focus_ring` | (info and environment icons) | `#7fb0ff` | | `accent_hover` / `_pressed` | `#6a9fff` / `#3d7ae6` |
| `text_on_accent` | | `#0b1220` | | `danger_hover` / `_pressed` | `#f46f73` / `#d94a4f` |
| `text_danger` | | `#ff7b7f` | | `text_on_danger` / `text_on_status` | `#14080a` / `#14120a` |

The scrim is the dark theme's. White text on the canvas's blue play button is 3.4:1, below the text minimum: text on the accent is the near-black `text_on_accent` (8:1).

**Viewport tokens** in this theme: selection `#ff9a3c` (section 5.5), axes X `#e5534b`, Y `#5cc46b`, Z `#4f8fe0` (the inspector's axis letters use the same three).

**Type.** The theme carries a type step (`Theme::type_bump`, 1 in the Studio theme, 0 elsewhere) that grows the small steps of section 6.2: caption 12 / 18, body **14 / 20**, subtitle 15 / 22; title and larger are unchanged. Labels of the Studio (`Text` and `FieldLabel` components) are the **label** step of section 6.2, 13 / 18, which the type step does not grow (CG-7, 2026-12-01); a label with no component is still the 12 px section label. The Studio draws Inter for the interface and JetBrains Mono for numbers, ids and code (section 6.1).

**Sizes** (logical pixels, at a UI scale of 100 percent): row 28 (hierarchy and inspector), panel header 36, panel gap 6 (the dock's splitter strips), radius 6 (controls) and 8 (panels and floating layers), icons 16 in lists and 18 in bars, icon buttons 28, icon stroke 1.75 on a 24 unit grid. The **UI scale** is a percentage from 100 to 200 on top of the screen's scale (`--ui-scale`, L-studio-28).

**Canvas sizes that were only in [studio-ux-v2](studio-ux-v2.md)** (moved here 2026-12-02, audit C-001; ux-v2 keeps the names): title bar (header) 44; toolbar row 48 (tools with icon and label); the inspector header's icon tile 36 and its name 15 / 600; the dirty dot of a scene tab 6, in `warning`; the progress bar of a task in the status bar 60 wide. Not built yet: the 44 and 48 rows ([L-studio-29](../../limitations/atlas-studio.md)) and the 15 / 600 name (L-studio-06).

**Canvas size tokens** (UF-1, 2026-12-04): the sizes above that are not on the spacing scale or a density, named once. Rust reads them as `CanvasSize` of `atlas-ui-style`, a mockup as `--size-<token>` of the [mockup kit](mockup-kit/atlas-studio.css); a size a screen design needs is added to this table first (a test keeps the table and `CanvasSize` equal).

| Token | Pixels | Used for |
|---|---|---|
| `panel-gap` | 6 | the dock's splitter strips and the margin around the dock |
| `header` | 44 | the title bar |
| `toolbar` | 48 | a toolbar row of tools with icon and label |
| `panel-header` | 36 | the header of a dock panel |
| `tab-height` | 28 | a pill tab (`DockTab`) of a panel header or a workspace switch |
| `tab-side` | 10 | the side padding of a pill tab |
| `row` | 28 | a hierarchy, inspector or file row |
| `icon-button` | 28 | an icon button in a bar or a header |
| `hub-row` | 64 | a project row of the [Hub](hub.md) (section 4.1) |
| `hub-list` | 400 | the Hub's project list (section 4.1) |
| `hub-thumb` | 96 | the width of a row picture (height 54, 16:9), centred in the 64 row |
| `hub-open` | 40 | the height of the Open button of the details panel |
| `hub-block-pad` | 20 | the padding of the details block |
| `hub-key` | 96 | the key column of a fact |
| `hub-fact` | 260 | the smallest width of a fact column |
| `hub-monogram` | 84 | the letters of the cover in the picture panel (3 times the display step, `text_muted` on `bg_raised`) |
| `hub-break-wide` | 1100 | under it the Hub's picture is capped lower (hub section 4.2) |
| `hub-break-picture` | 960 | under it the Hub's picture goes |
| `hub-break-list` | 760 | under it the Hub's list stands alone |

The Hub tokens (hub section 11) joined this table and `CanvasSize` on 2026-12-05 (HS-15d). **Cover ink** (lead decision 2026-12-05): the letters of a cover must meet WCAG AA (4.5 to 1) on its tile in every theme, so they are `text_muted` (6.5 to 1 on `bg_raised` in the Studio theme), not the `text_disabled` first proposed (3.1 to 1); `cover_initials_meet_aa_contrast_on_every_tile_colour` checks the four themes.

**Panels of the canvas** (built 2026-12-02, CG-2; `look.rs` names each): a panel is a card, `DockPanel` (the panel fill, a 1 px `border` edge, radius 8, flat), on `bg_app`; the panel gap is also the margin around the dock; the default layout's left column is 270 wide (Scene over Files, 3 to 2), the inspector column 330, the console under the viewport 220 high; the panel header (36) has 4 px before the grip and 6 px after the last button, a 2 px gap, the grip in `text_disabled`, pill tabs 28 high with 10 px sides (`DockTab`: radius 6, the active one `bg_raised` with `text`, the others `text_muted` on the panel) and a 1 px `border` line under it; a list in a panel (Files) has 6 px of padding, rows 28 high, 4 px before a top-level row and 18 px more per level.

**Play frame** (built 2026-11-30, PT-3): the role `play_frame`, `#2fd18c` in this theme (a green apart from the accent and from `viewport.selection`; the other themes derive it in `theme.rs`), drawn 2 px around the Scene view and the Game panel while a run is starting, running or paused; dashed while paused; a crash shows `danger` for 3 s. Behaviour: [studio-ux-v2](studio-ux-v2.md) section 3.3.

### 5.7 The interface approved on 2026-12-26

The owner approved the drawings of [the Studio interface](interface-proposal.md) on 2026-12-26, except high contrast. The table holds each value that changes. **Built today** is what the code draws, and 5.6 describes it. **Approved** is what the named package writes; then the row leaves this table and 5.6 takes the value. Where a section below gives another value for the Studio, this table wins for a builder of these packages. Contrast is WCAG 2, worked out from the values on 2026-12-25; the floors are those of 5.4.

| Token | Built today | Approved | Contrast and reason | Package |
|---|---|---|---|---|
| `bg_app`, Studio dark | `#121419` | `#0b0d10` | `bg_panel` on it 1.09 becomes 1.15. On it: `text` 16.2, `text_muted` 8.8, `text_tertiary` 7.6, `text_disabled` 4.2, `accent` 6.1, `danger` 5.8, `warning` 10.4, `play_frame` 9.8, `bg_hover` 1.45 | UI-ONE-2 |
| `bg_app`, light | `#eff0f2` | `#e8eaed` | `bg_panel` on it 1.09 becomes 1.15. On it: `text_tertiary` 5.4, `text_disabled` 3.02, `accent` 4.9, `warning` 3.8, `bg_raised` 1.21, `bg_pressed` 1.17 (the hover of the frame). `border` on it is 1.03, so the frame has no divider | UI-ONE-2 |
| `bg_current` (new), dark | `bg_selected` or `bg_raised` | `#30353f` | the value of `bg_pressed`. On `bg_app` 1.58, `bg_panel` 1.37, `bg_band` 1.28, `bg_overlay` 1.27, `bg_input` 1.22. On it: `text` 10.2, `text_muted` 5.6, `text_tertiary` 4.8, `focus_ring` 5.6, `danger` 3.6, `warning` 6.6, `success` 5.6, `text_danger` 4.9 | UI-ONE-3 |
| `bg_current`, light | `bg_raised` | `#dfe2e6` | On `bg_panel` 1.24, `bg_band` 1.16, `bg_input` 1.30. On it: `text` 13.3, `text_muted` 6.5, `text_tertiary` 5.0, `accent` 4.6, `danger` 5.1, `warning` 3.5, `success` 3.5. On the light frame it would be 1.01, so what is on in the bar takes `bg_raised` (1.21) | UI-ONE-3 |
| `bg_selected`, light | `#dee0e3` | `#d6e4f6` | A blue tint, so selection and "on" differ in light as in dark. On `bg_panel` 1.23. On it: `text` 13.4, `text_muted` 6.6, `text_tertiary` 5.0, `accent` 4.6, `danger` 5.1, `warning` 3.5, `success` 3.5 | UI-ONE-3 |
| Link on a filled row | `accent` | `focus_ring` | Dark: `accent` is 4.2 on `bg_hover`, 3.8 on `bg_current`, 3.7 on `bg_selected`; `focus_ring` is 6.1, 5.6 and 5.4. Light: the two are one value, 4.9, 4.6 and 4.6 | UI-ONE-3 |
| Field with a label, at rest | edge `border_control` | edge `border_strong` | Dark 1.68 on the panel, 1.49 on its fill; light 1.51 and 1.58; over the 1.3 of a soft edge, **under 3:1** (accepted, A13). Hover and a field without a label keep `border_control`: 3.81 and 3.38 dark, 3.78 and 3.95 light | UI-ONE-6 |
| Range fill | a slider | `bg_current` on `bg_input`, a 2 px `text_muted` line under it | fill 1.22 dark, 1.30 light; the line 6.8 dark, 8.5 light | UI-ONE-17 |
| Check box, on | `accent` fill | `bg_current`, tick in `text`, edge `border_control` | tick 10.2; edge 3.81 | UI-ONE-3 |
| Stop | `danger` in the first drawings; a ghost button today | `accent` fill, `text_on_accent` | 8:1 as Play | UI-ONE-10 |
| `DockPanel` edge | 1 px `border` | none | the fill step is the boundary (7.4). `Edges: Strong` draws it | UI-ONE-2 |
| `panel-gap` | 6 | 4 | | UI-ONE-2 |
| Panel radius | 8 | 6 | the largest control radius; floating layers keep 8 and 10 | UI-ONE-2 |
| `header` | 44 | 40 | | UI-ONE-16 |
| `toolbar` (the window row) | 48 | removed | its tools move to `view-strip` | UI-ONE-16 |
| `view-strip` (new) | | 36 | the tool row of a view or an editor | UI-ONE-15 |
| Axis gizmo | 76 with a disc | 56, the disc on hover | | UI-ONE-15 |
| `play_frame`, light | derived | `#167a4e` | 5.1 on `bg_panel`, 4.4 on the frame: a mark, never text | UI-ONE-10 |
| `graph.canvas` | | `#101216` dark, `#eceef0` light | the node on it 1.11; its `border_strong` edge 1.86 dark, 1.36 light | UI-ONE-14 |
| `graph.dot` | | `#2a2f39` dark, `#cfd2d6` light | 1.40 and 1.30 on the canvas | UI-ONE-14 |
| `graph.frame` | | `#15181d` dark, `#f3f4f6` light | told by its edge (1.77 dark, 1.43 light), not its fill (1.05); `text` on it 14.8 and 15.7 | UI-ONE-14 |
| `graph.pin_*` | | [interface](interface-proposal.md#52-pins-by-type) 5.2 | the same section | UI-ONE-14 |

Not changed: every text role, the accent, the semantic colours, `bg_selected` dark, `bg_input`, `border`, the type scale, rows of 28, `panel-header` 36, `tab-height` 28, `icon-button` 28, the icon sizes, shadows, motion.

**Weakest links, said plainly.** The dark panel is 1.153:1 on the frame and the light one 1.153:1: both at the floor. Light `text_disabled` on the frame is 3.02. The soft field edge is under 3:1 by design. `danger` on `bg_current` is 3.6, a mark and never text.

**Rules that change with it** (packages in the [interface page](interface-proposal.md#10-packages)):

- What is on (tab, tool, toggle, check box, segment) is `bg_current`, a grey. Blue is the main action, the focus and the selection. It takes the place of `bg_raised` for the current tab and of `bg_selected` for the active tool (sections 9.5, 10 and 11).
- A selected row is `bg_selected` in the panel with the keyboard and `bg_current` in any other; the panel with the keyboard has a 2 px `accent` line under its tab.
- The unit follows the label, not the number (section 11, *Inspector property rows*). An axis letter is inside its box.
- An entity's icon is neutral; the tints of a type or a state stay (9.5).
- With nothing selected the Inspector shows the parts of the open scene (it was blank, VL-11).
- `Edges: Strong` draws the edge of every field and panel with `border_control` (3:1) in both themes.
- One state table serves every surface: [interface](interface-proposal.md#416-one-state-table-for-every-surface) 4.16.

## 6. Typography

### 6.1 Families

- **UI face**: a precise grotesque designed for small sizes, with tabular figures, slashed or distinct zero, a variable weight axis and wide Latin, Cyrillic and Greek coverage.
- **Mono face**: for ids (`ATL-FORMAT-0003`, `a7f3c2`), values in tables, paths, keycaps, the console and code. Slashed zero, no ligatures by default.
- **Bundled in the Studio** (lead decision 2026-11-30, package studio-fonts 2026-12-01): Inter 4.1 (UI: 400, 500, 600) and JetBrains Mono 2.304 (mono: 400, 500), unchanged files of their official releases under the SIL Open Font License 1.1, their licence texts next to them (`crates/tools/atlas-studio/fonts/`; sources and hashes in [dependencies](../../dependencies.md)). No subset is made (a subset may count as a modified version, text-and-fonts section 4). A game draws with Noto Sans (GUI1-1); a page that bundles no face (the gallery) names the system stacks below.
- **Fallback stacks** (tokens `FontFamily::stack`): UI `"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, "SF Pro Text", Roboto, "Helvetica Neue", Arial, sans-serif`; mono `ui-monospace, "Cascadia Mono", "SF Mono", Consolas, Menlo, "DejaVu Sans Mono", monospace`.
- Tabular numerals are switched on (`tnum`) wherever numbers line up: number and vector fields, table cells, the status bar, counts, keycaps, group counts.

### 6.2 Scale (compact density; logical pixels; line heights are multiples of 2)

| Step | Size / line | Weight | Spacing | Used for |
|---|---|---|---|---|
| caption | 11 / 16 | 500 (labels), 400 (units) | +0.01 em | section labels, table headers, keycaps, badges, status bar, units |
| label | 13 / 18 | 400 | 0 | the name of a value, running text in a tool (`Text`, `FieldLabel`); the body size, but a theme's type step (section 5.6) does not grow it |
| body | **13 / 18** | 400, 500 for labels and buttons | 0 | everything else: rows, fields, buttons, menus, console, inspector |
| subtitle | 14 / 20 | 500 | -0.005 em | panel titles, dialog section titles |
| title | 16 / 24 | 500 | -0.01 em | dialog titles, the command palette input |
| heading | 20 / 28 | 600 | -0.015 em | empty states, project hub title |
| display | 28 / 36 | 600 | -0.02 em | splash and a large number (rare) |

Density changes **room, not letter size**: compact and comfortable share the 13 px body; touch adds 2 px to caption, body and subtitle.

### 6.3 Hierarchy without size

A row says four things with one size: the **title** (13 px, `text`, 400), a **subtitle** inline (`text_muted`, 400), **metadata** (`text_tertiary`, mono for ids, tabular numbers), and a **right label** (`text_tertiary`, caption). A **group header** is 500 weight, `text`, with its count in `text_tertiary`. A **section label** is caption 500, `text_tertiary`, no capitals (capitals shout). A **selected** row changes only its fill (weight stays), so a list does not reflow on selection.

## 7. Space, density, shape

### 7.1 Grid and spacing

4 px grid; the scale is `none 0, hair 2, xs 4, sm 8, md 12, lg 16, xl 24, 2xl 32, 3xl 48`. Paddings use `xs` to `md` inside controls, `md` to `lg` inside panels, `xl` between major groups. Odd values do not exist; half steps (2 px) are for optical alignment only (icons, rings, underlines). Sizes of the Studio canvas that sit off the scale (the 6 px panel gap, the 10 px tab sides, the 44 px header) are not spacing: they are the named canvas size tokens of section 5.6, never a bare number in a panel or a mockup. The [mockup kit](mockup-kit/atlas-studio.css) carries the scale as `--space-<step>`.

### 7.2 Densities

| Token | Compact (default) | Comfortable | Touch |
|---|---|---|---|
| row (tree, table, menu item) | 24 | 32 | 44 |
| control (button, field) | 24 | 32 | 44 |
| list row (icon, id, title, label; palette row) | 32 | 38 | 48 |
| group header band | 28 | 32 | 40 |
| sidebar item | 28 | 32 | 44 |
| palette input | 48 | 52 | 60 |
| body type | 13 / 18 | 13 / 18 | 15 / 20 |
| padding shift on the scale | 0 | +1 step | +2 steps |
| icon size | 16 | 16 | 24 |

A control is never below 24 px (WCAG 2.2 target size), so compact is also the floor.

### 7.3 Radii

`none 0`, `sm 3` (keycaps, tags, checkboxes), `md 4` (buttons, fields, table rows), `lg 6` (list rows, sidebar items, palette rows: the **largest control radius**), `xl 8` (menus, popovers, toasts, and the dock's panel cards, which stay flat), `2xl 10` (command palette, dialogs: the **largest panel radius**), `full` (counters, switches, radios, sliders, ring glyphs). A test asserts no control exceeds 6 px and no floating panel exceeds 10 px.

### 7.4 Borders and dividers

Hairline 1 px (2 px in high contrast, UI-3). A divider is `border`; a soft edge is `border_strong`; a field edge is `border_control`. Rule of thumb: **at most one of fill step, divider or edge on any boundary**. Group header bands have no divider (the band is the boundary). List rows have a bottom divider only (no box). Panels meet at a 1 px `border` between `bg_app` strips; there is no outer frame.

### 7.5 Elevation

Flat everywhere except floating layers. Surfaces rise by lightness (dark) or stay white (light). Shadows are tokens: `menu` 0 4 16 at 40 percent (menus, popovers, tooltips), `dialog` and `toast` 0 12 32 at 45 percent (dialogs, the command palette, toasts); they are **not** applied in high contrast, where a 2 px edge replaces them. A floating layer also carries a 1 px `border`, because in dark themes a shadow alone is nearly invisible.

## 8. Motion

All values are tokens and are zero with the reduced-motion setting.

| Token | ms | Easing | For |
|---|---|---|---|
| `instant` | 0 | none | focus ring appearing, selection change |
| `hover` | 60 | linear colour | hover colour change on rows, buttons, tabs |
| `fast` | 80 | ease-out (decelerate) | pressed, toggles, checkbox fill, tooltip fade |
| `base` | 120 | ease-out | menu and popover open, dropdown, inspector section expand |
| `slow` | 180 | ease-out | command palette and dialog open, panel slide |

Only opacity and a 4 px translate animate; layout never animates, nothing bounces or overshoots, nothing loops except the spinner and the running ring (and they stop under reduced motion, showing the static glyph). Entering uses `decelerate`, leaving uses `accelerate` at 80 percent of the entering time. A list never animates its rows on filtering (rows appear at once; a 60 ms fade on the whole list is the maximum).

## 9. Iconography

### 9.1 Style

Thin line icons on a **16 by 16 grid**, stroke 1.5 px (2 px at 24 and 32), round caps, round joins, no fill (the running status ring has one filled half), `currentColor`, so an icon takes the text tone of its row. Coordinates stay inside a 1.5 px safe margin (1.5 to 14.5) so the stroke is never clipped. **Optical alignment**: a circle's diameter is 11 (radius 5.25 or 5.5) so it looks as large as the 12 px square next to it; arrowheads are 4.5 px per side; the baseline of a glyph with a counter (clock, eye) sits 0.5 px above the centre; two icons in a row share the same stroke weight and never mix filled and outline styles. Icons are used only where they clarify: a row that has a text label next to it uses an icon only for the **type** (entity, asset kind) or a **status**.

### 9.2 The set for the ten windows (implemented: 52 icons, `Icon`)

| Window | Icons |
|---|---|
| project hub | `folder`, `file`, `clock`, `plus`, `search`, `settings`, `arrow_right` |
| scene tabs | `close`, `plus`, `more`, `sidebar` |
| hierarchy | `hierarchy`, `entity`, `eye`, `eye_off`, `lock`, `unlock`, `chevron_right`, `chevron_down`, `filter`, `search` |
| viewport | `select`, `move`, `rotate`, `scale`, `grid`, `camera`, `eye`, `play` |
| inspector | `reset`, `link`, `chevron_down`, `lock`, `edit`, `duplicate`, `trash`, `more` |
| asset browser | `folder`, `image`, `mesh`, `audio`, `script`, `material`, `file`, `list`, `search`, `filter` |
| game view | `play`, `pause`, `stop`, `step` |
| console | `terminal`, `info`, `warning`, `error`, `filter`, `trash`, `search`, `check` |
| settings dialog | `settings`, `search`, `check`, `reset` |
| export dialog | `export`, `folder`, `check`, `warning`, `save` |
| status bar, task centre, palette | `tasks`, `bell`, `spinner`, `command`, `search`, `check`, `close` |

Status glyphs (not icons, a separate set of shapes with the same stroke): `idle` dashed ring, `queued` ring, `running` ring with a filled half, `done` ring with a check, `warning` ring with an exclamation mark, `failed` ring with a cross (`Status`, `StatusGlyph`).

### 9.3 Own set or adopted set: recommendation

**Draw our own** (decision UI-1 stands). The set is small (about 60 icons for 1.0), every shape is a few path segments on one grid, and an own set means one stroke, one corner treatment, no licence file and no attribution page. The implemented 52 paths are the first version and live in the crate, so the gallery and the engine draw the same shapes. An adopted set (for example Lucide, ISC licence, or Feather, MIT) would be faster for the long tail but its 24 px grid with a 2 px stroke does not match our 16 px grid with a 1.5 px stroke, so every icon would be re-drawn anyway. **Licence note**: nothing third-party is bundled; if a larger set is ever adopted, a person must read its licence and the attribution duty first (needs-human NH-20, icon part).

### 9.4 The Studio icon set (the approved canvas, 2026-11-29)

The Studio draws its own set, `StudioIcon` of `atlas-ui-style` (`stroke_icons`): the icons of the canvas (its `grip` since CG-2) on a **24 unit grid** with a **1.75** stroke, round caps and joins, never filled, plus those the workspace needs (play, pause, stop, plus, chevron down and right, more, info, and `file` for the Files panel). Each is the SVG path data of the canvas, read by a small reader of the set's commands and flattened with no trigonometry; `atlas-ui` paints an image node whose text names an icon as polylines in the node's text colour, round(1.75 x side / 24) physical pixels wide (side in physical pixels), at least one: an odd width puts the points on pixel centres (`DrawCmd::Polyline::centred`), an even one on pixel corners, so a straight stroke covers whole pixels at 100 and 150 % (CG-7, 2026-12-01; the icon sheets `icon_sheet_1x` and `icon_sheet_1_5x` of `atlas-ui` are the goldens). No icon font and no SVG library.

| Group | Icons |
|---|---|
| tools | `select`, `move`, `rotate`, `scale`, `snap`, `grid` |
| actions | `search`, `visible`, `lock`, `copy`, `delete`, `layout`, `plus`, `more` |
| types | `entity`, `environment`, `light`, `camera`, `rigid_body`, `script`, `interface`, `animation`, `audio`, `folder`, `file` |
| states | `warning`, `error`, `info` |
| run and structure | `play`, `pause`, `stop`, `chevron_down`, `chevron_right`, `grip` |

Colour is only for a type or a state (`StudioIcon::tint`): environment and info `focus_ring`, light and warning `warning`, script `success`, error `danger`; every other icon takes `text_muted`, chevrons `text_tertiary`. Where they are used: the hierarchy (type icon and chevron per row: an entity shows the icon of its type, its first component with one, else `entity`, whether it has children or not, and the chevron says it has; `folder` is only for a group, an entity with children and no field at all; 2026-11-30, the owner's review), the inspector (chevron, component icon, remove), the console (a level icon per line and per chip), the title bar (Play, Pause, Stop at the right) and the viewport's tool strip (move, rotate, scale).

### 9.5 Icon system rules and tokens (2026-12-05)

The rules every icon of the Studio set follows, and its values. Which icons exist, their meaning and where they are used: [icons-and-logo](icons-and-logo.md) (108 icons, packages ICN-1 to ICN-4). These rules apply to `StudioIcon`; section 9.1 stays the rule of the older 16 grid `Icon` set of the gallery and the in-game theme.

**Grid.** 24 units. Live area 2 to 22: no stroke centre outside it. Keylines: a circle of diameter 18 (centre 12, 12), a square of 16 (4 to 20), a portrait rectangle 12 by 18 and a landscape one 18 by 12; an icon fills one keyline so circles, squares and tall shapes look the same size. Coordinates on whole or half units; a straight stroke along an axis on a whole unit.

**Stroke.** 1.75 units (regular); 2.25 units with the **heavy** weight, a Studio preference of the person (ICN-4). Caps and joins round; never filled. A corner is the round join only; a drawn corner radius is at least 2 units. A dot is a zero-length stroke (`h.01`), so it is a round cap. Two strokes keep at least 2 units of air (1.3 px at 16).

**Width in physical pixels**: max(1, round(weight x side / 24)), side in physical pixels (`icon_strokes` of `atlas-ui`). An odd width sits on pixel centres, an even one on pixel corners (9.4).

| Size (logical px) | Token | Use | Regular 1x / 1.5x / 2x | Heavy 1x / 1.5x / 2x |
|---|---|---|---|---|
| 16 | `icon-list` | rows, fields, chips, status | 1 / 2 / 2 | 2 / 2 / 3 |
| 18 | `icon-bar` | title bar, toolbar, panel header buttons, logo in a header | 1 / 2 / 3 | 2 / 3 / 3 |
| 20 | `icon-tile` | the palette's icon tile, Hub buttons | 1 / 2 / 3 | 2 / 3 / 4 |
| 24 | `icon-large` | the inspector header's 36 tile, the Hub with no project | 2 / 3 / 4 | 2 / 3 / 5 |

`icon-list` and `icon-bar` are `ICON_LIST` and `ICON_BAR` of `atlas-studio` `look.rs` today; `icon-tile` and `icon-large` are new names for sizes already drawn. One drawing serves every size: no per-size path. A shape too fine for 16 px is redrawn simpler for every size, not hinted per size.

**Metaphors.** One idea, one shape, across the engine. A variant adds a mark to its base and never changes it: a slash for off (`hidden`), an open shackle for open (`unlock`), a tick for done (`success`), an arrow for direction (`import`, `export`, `upgrade`). Pairs mirror (`undo` and `redo`, `step_back` and `step_forward`, `skip_start` and `skip_end`). A file type is the `file` sheet with a mark inside (`script_as`, `script_lua`, `script_rust`). The edit modes share one triangle (`vertex`, `edge`, `face`). No letters, except `font` (a capital T) and the logo.

**States** (the icon takes the tone of its control):

| State | Role |
|---|---|
| rest | `text_muted` (chevrons and field adornments `text_tertiary`) |
| hover, pressed, selected, active tool | `text` |
| disabled | `text_disabled` |
| on an accent fill (a primary button, a checked box) | `text_on_accent` |
| a type or a state icon (`StudioIcon::tint`) | its role, in every state but disabled |

**Colour.** Colour is only for a type or a state, and shape always says it too ([accessibility](accessibility.md)): `focus_ring` for `info` and `environment`; `warning` for `warning`, `light`, `sun`, `spot`; `success` for `success` and the script icons; `danger` for `error` and `record`; `accent` for the logo. Every other icon is neutral. The same paths draw both themes; only the roles change.

**Contrast** (WCAG 2.2 non-text, at least 3:1 against every surface an icon sits on; measured 2026-12-05, the weakest of `bg_app`, `bg_panel`, `bg_raised`, `bg_hover`, `bg_selected`):

| Role | Studio dark (5.6) | Light (5.3) |
|---|---|---|
| `text` | 9.92 | 13.06 |
| `text_muted` | 5.42 | 6.41 |
| `text_tertiary` | 4.65 | 4.92 |
| `focus_ring` | 5.44 | 4.47 |
| `success` | 5.44 | 3.46 |
| `warning` | 6.41 | 3.45 |
| `danger` | 3.54 | 5.01 |
| `accent` | 3.73 | 4.47 |
| `text_disabled` | 2.58 (on `bg_selected`; 3.10 on `bg_raised`) | 2.75 (on `bg_selected`; 3.00 on `bg_hover`) |

Every role passes 3:1 on every surface except `text_disabled` on a hover or selected fill: WCAG exempts disabled controls, and a disabled row takes no hover or selection, so the pair does not occur.

### 9.6 The logo (2026-12-05)

The engine's mark is the **Meridian A** ([icons-and-logo](icons-and-logo.md) section 5): an open A, two legs meeting at a sharp apex, no base, and a bar that is a circular arc.

**Geometry** (24 unit square). Outer edges from the apex (12, 3) to (4, 21) and (20, 21); the base cut flat at 21. Leg width `t` measured across the leg. The bar: a circular arc through the legs' centre lines at y 15.6, rising 2 units at the middle, stroked 0.9 `t`, butt ends inside the legs. The stroke icon `logo` is the same geometry drawn with the icon stroke: `M4 21L12 3l8 18M6.2 16A9.9 9.9 0 0 1 17.8 16`.

**Optical sizes of the app icon** (a plate with the mark in its centre):

| Side (px) | Mark share of the side | `t` (units) | Bar |
|---|---|---|---|
| 16 | 0.80 | 3.4 | straight |
| 24 | 0.74 | 3.0 | arc |
| 32 | 0.70 | 2.8 | arc |
| 48 | 0.66 | 2.6 | arc |
| 64 | 0.64 | 2.5 | arc |
| 256 | 0.60 | 2.4 | arc |

**Plate and colour.** Plate `bg_panel` of the Studio theme (`#1a1d23`), corner radius 22 percent of the side (at least 3 px), a 1 px `border` edge (`#323845`) from 32 px up; mark `accent` (`#4c8dff`, 5.27:1 on the plate). On a light surface without a plate the mark takes the light theme's `accent` (`#006a9d`). Monochrome: the mark alone in one colour, never the plate. Smallest mark: 12 px.

**Wordmark.** "Atlas Engine" in Inter, the bundled interface font: "Atlas" 600 and "Engine" 400, both `text`, tracking -1 percent, font size 0.62 of the mark's height, gap 0.36 of the mark's height, baseline on the mark's base. Clear space around a lockup: half the mark's height. In the Studio title bar the mark stands alone (`icon-bar`, the interface rule); the Hub header adds "Atlas" in body 500 ([hub](hub.md) 4.1).

## 10. States and motion of every component

The state table is the same for every interactive component; the colours below are roles, so it holds in all three themes.

| State | Rest | What changes | Never |
|---|---|---|---|
| rest | role colours of the component | | |
| hover | `bg_hover` fill (60 ms) | text rises one tone (muted to primary) | moves the layout, adds a border |
| pressed | `bg_pressed` fill (80 ms) | | |
| focused | a **2 px ring** (3 px in high contrast) in `focus_ring`, 1 px outside the edge | ring is drawn on top of any other state | is clipped by a parent, is removed for pointer users on keyboard focus |
| selected | `bg_selected` fill; for tabs a 2 px accent underline; for toggles an accent fill | | changes weight (rows must not reflow) |
| disabled | `text_disabled`, fill `bg_raised` or `bg_app`, edge `border` | | removes the element from layout |
| error | edge `danger`, text `text_danger`, plus an icon or message | | colour alone |
| loading | spinner glyph (static under reduced motion), control stays at its size | | blocks the window |

## 11. Component specs

Sizes are compact logical pixels; comfortable and touch follow the density table. Every colour is a role, every number a token.

**In the Studio theme, section 5.6 wins over this section** (VL-13, owner 2026-11-29). The code follows 5.6 where it is built: panel header 36 (`atlas-studio` `look.rs`), icon stroke 1.75 (`atlas-ui-style` `stroke_icons.rs`), body 14 by the type step (`theme.rs`), icon buttons 28. Canvas values not built yet (the toolbar row 48 instead of 32 below, pill tabs filled `bg_raised` in the 36 px header instead of the 28 px tabs with an accent underline below) are [L-studio-29](../../limitations/atlas-studio.md). The values below stay those of the in-game and gallery themes.

**Sidebar navigation** (`sidebar_item`, `section_label`). Width 220 px (resizable, collapses to a 40 px icon strip below 180: breakpoint tiny). Surface `bg_app`; separated from the content by one `border`. Header: workspace name (13 px, 500) and a 24 px icon-only search button (`button_icon`) and a compact "New" `button_secondary` with a `plus` icon. Items: 28 px high, 8 px side padding, radius 6, icon 16 then 8 px gap then label; at rest `text_muted` and 500, hover `bg_hover` and `text`, selected `bg_selected` and `text`. Optional right side: a keycap chip (`G H`) or a count in `text_tertiary`. Section labels (`text_tertiary`, caption 500, 8 px padding, 20 px high) head collapsible groups with a 12 px `chevron_right` that rotates to down (80 ms). A row has a trailing "..." `button_icon` visible on hover only. No avatars, no cards.

**Grouped list** (`group_header`, `list_row`, `status ring`). A header band: `bg_band`, 28 px, 12 px padding, status ring (16 px), name (500, `text`), count (`text_tertiary`, tabular), chevron at the far right for collapse; no divider. Rows: 32 px, bottom hairline `border`, 12 px padding; left to right: optional 12 px priority or type icon, **mono id** (`text_tertiary`, 12 px wide columns by content, tabular), status ring, title (`text`, ellipsis at the end), right-aligned metadata in `text_tertiary` (caption, tabular): milliseconds, size, count, owner. Hover `bg_hover`, selected `bg_selected` (whole row), focus ring 2 px inset. Group, then rows, then next group; the first row of a group has no top divider (the band is the divider). This is the pattern of the hierarchy (entities by layer), the asset list (by type), the task centre (by status), the console (by severity) and the issue-like lists of the project hub.

**Table rows** (`table_header`, `table_row`). Header: `bg_band`, 24 px, caption 500, `text_muted`, sort arrow 12 px; columns resize at a 4 px splitter that shows only on hover. Rows: 24 px, bottom hairline, tabular numbers right-aligned, ids mono, `text` for the key column and `text_muted` for the rest; hover and selected as in lists. Zebra stripes are not used.

**Tabs** (`tab`, `dock_tab`). 28 px high on `bg_app`; label 13 px 500; inactive `text_muted`, hover `text` on `bg_hover`; **current** `text` on `bg_panel` with a 2 px accent underline at the bottom edge; a close `button_icon` (12 px) appears on hover and on the current tab; a dirty dot (4 px, `text_muted`) replaces the close icon until hover. Tabs have no radius and no side borders; the strip has one bottom `border`.

**Toolbar** (`toolbar`). 32 px high on `bg_panel`, one bottom `border`; icon buttons 24 px with 4 px gaps; groups separated by a 1 px, 16 px tall `border` (no extra space); the active tool is a toggled `button_icon` (`bg_selected`). Items that do not fit go to a "..." overflow menu (collapse rule 6).

**Buttons** (`button_primary`, `button_secondary`, `button_ghost`, `button_icon`, `button_danger`). Height 24 (compact), padding 12, radius 4, label 13 px 500, optional 16 px icon with 4 px gap. **Primary**: accent fill, `text_on_accent`, no border, used at most once per dialog or panel. **Secondary**: `bg_raised` fill with a `border_strong` soft edge. **Ghost**: no fill or edge until hover. **Icon**: square 24 px, ghost style, label in a tooltip. **Danger**: `danger` fill, only for destructive confirmation. Weight 500 for every button. No gradient, no shadow, no capitals.

**Filter chips** (`filter_chip`, `tag`). 24 px (row height), radius 4, 8 px padding, caption-sized text is not used (13 px). The **add-filter chip** is a **dashed 1 px `border_strong`** outline, `plus` icon and the word "Filter", `text_muted`; hover `bg_hover` and `text`. A **filter in use** is a solid chip: `bg_selected`, accent edge, `field: value` with the field in `text_muted` and the value in `text`, and a close icon. A `tag` is a static label with a solid soft edge. Filters wrap onto the next line; they never scroll horizontally. A **level of the console** (UNS-2, 2026-12-24) is shown from the start, so a level that is on is not marked as a choice: a grey step, `bg_pressed` with a `border_strong` edge, and no fill when it is off; its icon has the level's colour only while its count is over zero, else `text_muted`.

**Keycap chips** (`keycap`). 18 px high, minimum width 18, radius 3, 4 px side padding, mono 11 px 500, `text_muted` on `bg_keycap` with a `border_strong` edge. One chip per key: `Ctrl`, `K` are two chips with a 2 px gap; the chord separator is a thin space. The platform glyph (the command key on macOS) replaces `Ctrl`. A keycap is a hint, never a button.

**Search field** (`search_field`, `text_field`, `number_field`, `vector_field`). 24 px, radius 4, `bg_input` fill, `border_control` edge (3:1), 8 px padding, `search` icon 16 px at the left in `text_tertiary`, placeholder in `text_tertiary`, a clear button when non-empty, a keycap hint at the right when empty (`/` or `Ctrl+F`). Focus: edge becomes `accent` plus the 2 px ring. Number and vector fields: tabular figures, unit in `text_tertiary` caption at the right, drag on the label to scrub. Selected text in any field sits on `bg_selected` (the neutral selection, VL-3), never on `accent`; the text keeps its own tone, which the audit proves at 4.5:1 on that fill (fix-number-select, 2026-12-11: the accent read 2.5:1 under the digits). The number keeps the field's 8 px (`sm`, the `number_field` horizontal padding; a step more per density) from the edge on both sides, also in the inspector's boxes, and an axis letter is centred on the box's line (added 2026-11-29, package studio-fixes, after the owner saw numbers touching the edge).

**Command palette** (`command_palette`, `palette_input`, `section_label`, `palette_row`, `keycap`). The one floating panel that defines the family look. Anatomy, 640 px wide (less on a narrow window, never more than 90 percent of it), top-centred 15 percent from the top of the window, radius 10, `bg_overlay`, 1 px `border`, shadow `dialog`:

1. **Input**: 48 px, `palette_input` (title step, 16 px), a `search` icon, placeholder "Search commands, entities and assets" in `text_tertiary`, at the right the mode hint `Ask` plus a `keycap` `Tab` (modes: commands, entities, assets, settings; `Tab` cycles the scope), a hairline `border` under it.
2. **Sections**: `section_label` ("Suggestions", "Commands", "Entities", "Assets"; 24 px high, 12 px padding); at most 3 sections visible at once.
3. **Rows**: 32 px (38 comfortable), radius 6, 8 px side margin inside the panel; 20 px rounded-square **icon tile** (radius 4, `bg_raised`, the 16 px icon inside in `text_muted`) or a 16 px icon, the **name** in `text`, an inline **subtitle** in `text_muted` ("Scene", "Renderer"), a right-aligned **type label** in `text_tertiary` caption ("Command", "Entity", "Asset"), and, instead of the label, the **key chips** of the command's shortcut when it has one. The **selected** row is `bg_selected`. Matched characters in the name are 600 weight (not coloured).
4. **Footer**: 32 px, hairline above, `bg_overlay`; at the left the engine mark or the current scope; at the right "Open" with a `keycap` `Enter`, a 16 px divider, "Actions" with `keycap` `Ctrl` `K`. The footer hint follows the selected row (the primary action's name).
5. **Keyboard model**: opening `Ctrl+K` (or `Ctrl+Shift+P` for commands only); typing filters (fuzzy, ranks recently used first); `Up` and `Down` move the selection, `PageUp` and `PageDown` by a page, `Home` and `End` to the ends; `Enter` runs the primary action; `Ctrl+K` opens the secondary actions menu of the selected row (a second palette-style list); `Tab` switches scope; `Ctrl+Enter` runs and keeps the palette open; `Esc` closes one level (actions menu, then palette); focus never leaves the input (virtual focus on rows, with `aria-activedescendant` style relations in the accessibility tree); the list is virtualised. Empty result: a single `text_muted` line "No results for 'xyz'" and, when a command could be created, one row to do it. Opens in 180 ms (fade and 4 px translate), closes in 80.

**Inspector property rows** (`property_row`). Label column 40 percent (min 96 px, max 160) in `text_muted`, value column the rest; row height 24 (32 for a vector row with three axis fields, each with a 2 px coloured axis tick the only coloured marks in the inspector: they use the three semantic hues at tertiary chroma; see the open decision O3); mixed values show an em dash placeholder in `text_tertiary` and "Mixed" in the tooltip; units in `text_tertiary` caption to the right of the number (`m`, `°`, `ms`, `px`; a degree is always its sign, as in the toolbar), and the three rows of a transform keep one unit column, 28 px, empty for the scale, so their boxes line up (UNS-2, 2026-12-24); a colour of three or four parts is always a swatch and its hex, never number boxes; an **override marker**: a 2 px vertical bar in `accent` on the left of the row, and a reset `button_icon` (`reset`) on hover; hover row `bg_hover`; section headers are `group_header` bands with a collapse chevron; narrow panels stack label above value (collapse rule 5).

**Inspector field parts** (added 2026-12-18, [studio-ux](studio-ux.md) section 15; tokens only, no new colour).
- **Override marker**: the 2 px `accent` bar means only "differs from its prefab" (studio-ux 15.6). A value that differs from its default shows the reset `button_icon` on hover and no bar.
- **Dimmed field** (a false `show_if` in Complete): label and value text in `text_disabled`; the field keeps its box, focus ring and editing.
- **Group band inside a component**: 24 px, no fill, a `border` hairline above, label caption 500 in `text_muted` with 8 px indent and a 12 px chevron at the left (rotates in 80 ms); rows under it keep the row indent.
- **List item handle**: the `grip` icon at 12 px in `text_tertiary` at the item's left, shown on hover and focus; the drop place is the 2 px `accent` drop marker of the hierarchy.
- **Layer grid**: 32 cells in two rows of 16, each 10 by 10 px with 2 px gaps and radius 2; off is `bg_input` with a `border_control` edge, on is filled `text_muted`, hover `bg_hover`, focus the 2 px ring; below 190 px of value column the grid wraps to four rows of 8. The value text before it is caption `text_muted`.
- **Curve and gradient field**: a 24 px box (`bg_input`, `border_control` edge, radius 4). A curve is a 1.5 px line in `text_muted`; a gradient fills the box, its alpha over a 6 px checker of `bg_raised` and `bg_hover`. The editor is an `Overlay` surface like the colour picker (radius `xl`, `menu` elevation, 8 px padding) with a 280 by 160 graph: keys are 6 px squares in `text`, the selected key `accent`; tangent handles are 1 px `text_tertiary` lines ending in 4 px circles. Gradient stops are 8 by 10 px tags under the strip, filled with their colour and edged `border_strong`; the selected stop is edged `accent`.
- **Instance bar**: 28 px `bg_band` under the inspector header, 12 px padding; the 16 px prefab icon in `text_muted`, the prefab's name in `text` 500, the override count in `text_tertiary` tabular, then `button_ghost` Overrides, Open and Revert All, and `button_secondary` Apply All.
- **Added and removed components**: an added component has a 12 px `plus` icon in `text_tertiary` before its name; a removed one is a 24 px row with a 12 px `minus` icon and its name in `text_disabled`.
- **Key button** (animation, studio-ux 15.9): a 12 px diamond at the row's right; outline `text_tertiary` on hover, filled `text` when a key sits at the playhead.
- **Override tick** (volumes, presets): the checkbox at the row's left, 16 px, before the label.

**Colour picker** (`color_picker`, added 2026-11-29, package studio-edit; the owner's approved canvas has a swatch and its hex, the picker's values are these). An `Overlay` surface (`bg_overlay`, radius `xl`, `menu` elevation) under the swatch, or above it when it does not fit, 8 px padding and 8 px between its parts; a saturation and value square 200 by 120 (saturation across, value down) painted in 20 by 12 flat cells; a hue strip 200 by 12 in 30 cells; for a colour with four channels an alpha strip 200 by 12 in 10 cells of the colour at 10 to 100 percent opacity. The marks are in `text`: a 6 px square knob on the square and a 2 px line on each strip. No labels and no numbers inside it: the row's hex field next to the swatch stays the typed entry (interface rule).

**Drop marker** (hierarchy reparent, added 2026-11-29). In `accent`, 2 px: onto a row, an outline of the row; between rows, a line at the top or bottom of the row from its indent to the right edge. A refused place shows nothing.

**Tree view** (`tree_row`). 24 px rows, 16 px indent per level, a 12 px chevron (rotates on expand, 80 ms), a 16 px type icon in `text_muted`, the name in `text` (400), visibility and lock icons at the right appearing on hover (always shown when set, in `text_muted`); selection `bg_selected` for the whole width, multi-selection in the same fill; the **drop indicator** is a 2 px accent line; renaming turns the name into a `text_field` inline.

**Status bar** (`status_bar`). 24 px on `bg_app`, one top `border`, caption mono-tabular text in `text_tertiary`; left: the project, the file of the open scene and its save mark (saving, unsaved, the time of the last save for 3 s; no mark means it is saved), selection count, mode; right: frame time in ms ("2.9 ms"), memory ("412 MB"), task progress with a 4 px bar and a spinner ring; clickable items are ghost buttons with a hover fill. Errors show as an inline `error` icon and count with `text_danger`.

**Toasts** (`toast`). 320 px wide, radius 8, `bg_overlay`, 1 px `border`, shadow `toast`, bottom-right, 12 px from the edges, stacked at 8 px; a 16 px status glyph, a 13 px title (500) and an optional `text_muted` line, an action link in `accent` and a close icon; auto-dismiss after 5 s except errors (which wait for the user); each toast is also a row in the task centre history.

**Tooltips** (`tooltip`). Radius 6, `bg_overlay`, 1 px `border`, 6 px by 8 px padding, 12 px text in `text`, optional keycap chips at the right (the shortcut); 400 ms delay, 0 ms when moving between neighbours, fade `fast`, never covers its target, `Esc` dismisses.

**Dialogs** (`dialog`). Width 480 (small) to 720 (settings), radius 10, `bg_overlay`, 1 px `border`, shadow `dialog`, scrim over the window. Title 16 px 500; body 13 px; the footer is a right-aligned row of buttons (secondary then primary) separated from the body by a hairline; focus starts on the primary action, or the first field; `Esc` cancels, `Enter` confirms; destructive confirmations use the `button_danger` and name the object ("Delete 3 assets?").

**Empty states** (`empty_state`, rewritten 2026-11-28, audit AU-14). An empty panel with nothing to offer is **blank**: no sentence, no shape, no dot. When an action exists, the panel shows that one action, left-aligned with 24 px padding: one `button_secondary` with its label and its keycap hint (for example the hierarchy's "Create" with Ctrl+N). No illustration, no icon, no centring, no explanatory sentence; what the panel is and why it is empty is F1 help. The search results of the palette keep their single "No results" line (a result, not an empty state).

**Dock and tab chrome** (`dock_tab`, `splitter`, `panel`). Panels are `bg_panel` blocks on a `bg_app` frame divided by 1 px gaps that are the strip itself (4 px splitter hit area, widening to the accent colour on hover and drag); each dock group has a 28 px tab strip; a panel header (when a panel has no tabs) is a `group_header` band with the panel's title (500), a "..." menu, and a close or maximise `button_icon` at the right; drop zones while dragging are a 2 px accent outline with no fill; floating windows get the `menu` shadow and a 1 px `border`, radius 8.

**Viewport overlays**. Drawn over the 3D view in the only coloured area, so they stay neutral: a **gizmo toolbar** top-left (`toolbar` as a floating strip: `bg_overlay` at 90 percent is not allowed, so it is opaque `bg_overlay`, radius 8, `menu` shadow), **stats** top-right in mono caption on a `bg_overlay` plate, a **view cube or axis gizmo** drawn in the three axis colours (these are the only decorative-looking colours in Studio and they are meaning: X, Y and Z), selection outlines in `viewport.selection` (section 5.5; the first draft said `accent`), hovered handles in `viewport.hover`, and error markers in `danger`. Text over the viewport always sits on a `bg_overlay` plate, never on the raw image. The **name of an entity behind something** (UNS-2, 2026-12-24): its plate and edge at the 78 percent of the view buttons' plates, its text whole and in `text`, 4.5:1 over any picture (measured 6.3 on the Studio theme, 10.2 on light); a fade never goes on the text.

**Menus** (`menu_bar`, `context_menu`, `menu_item`). Radius 8, `bg_overlay`, 4 px inner padding, items 24 px, radius 4, 8 px side padding; hover `bg_hover`; the shortcut is shown as keycap-less mono `text_tertiary` text right-aligned ("Ctrl+D"); separators are `border` hairlines with 4 px margin; submenu arrows `chevron_right`.

## 12. Layout sketches (annotated)

Widths are logical pixels at compact density. `[ ]` is a button, `( )` a chip, `<K>` a keycap, `o` a status ring, `|` a divider.

### 12.1 Hierarchy and inspector

```
+--------------------------------+-------------------------------------+
| Hierarchy                  ... |  Inspector - Crane                 |  <- group bands (28)
| [search........ /]  ( + Filter)|  Transform                          |
+--------------------------------+                                     |
| v Layer: Gameplay          12  |  Position   [ 0.00 ][ 1.80 ][-4.25] m|
|   * Crane                 .   |  Rotation   [ 0.0  ][ 90.0 ][ 0.0 ] deg
|   * Camera rig                 |  Scale      [ 1.00 ][ 1.00 ][ 1.00 ] |
| > Layer: Lighting           4  |  CharacterBody                  [reset]
| v Layer: Props             37  |  | Mass          72.0 kg             |
|   . crate_wood_01          x3  |  | Step height    0.35 m             |
|   . barrel_steel           x2  |  | Layers        Mixed               |
+--------------------------------+  Components            [ + Add ]     |
```

Notes: left column 280 px (compact breakpoint), tree rows 24 px, group counts in `text_tertiary` tabular; the vertical `|` at the left of "CharacterBody" values is the override marker (2 px accent bar); axis fields share one 24 px row; units are caption `text_tertiary`; "Mixed" appears for multi-selection; the inspector header is a band, not a card.

### 12.2 Asset browser

```
+------------------------------------------------------------------+
| Assets  /  textures  /  props                      [search...] <K>|  <- breadcrumb + search
+-----------------+------------------------------------------------+
| v Project       |  Name                    Type      Size   Import|  <- header band, caption
|   v textures    |  ------------------------------------------------
|     props       |  o crate_wood_01.png     Texture   1.2 MB   ok  |
|     terrain     |  o crate_wood_01_n.png   Texture   1.2 MB   ok  |
|   meshes        |  o barrel_steel.glb      Mesh      812 KB   ok  |
|   audio         |  o ground_sand.png       Texture   4.0 MB  3.2 s|  <- running ring
|   scripts       |  ! lamp_flicker.wav      Audio      96 KB ATL-ASSET-0007
+-----------------+------------------------------------------------+
| 412 assets | 1 import running | 1 error                    2.9 ms |  <- status bar
```

Notes: grouped by folder in the tree (left), table at the right with 24 px rows and mono ids; the import column shows a status ring then seconds or an error code in mono `text_danger`; thumbnails are a view option (grid view), never the default; the breadcrumb collapses its middle into an ellipsis menu when narrow.

### 12.3 Console with filters

```
+------------------------------------------------------------------+
| Console   ( + Filter )( level: warning+ x )( source: renderer x )  |
| [search................................]              [clear][...]|
+------------------------------------------------------------------+
| 12:04:31.204  ! renderer   Shadow cascade 3 clipped      0.4 ms  |
| 12:04:31.390  o assets     Imported crate_wood_01.png    38 ms   |
| 12:04:32.011  x physics    ATL-PHYS-0012 body 2f9a has NaN position|
|                 at Crane/CharacterBody                    [Go to]|
| 12:04:32.500  o script     tick budget 0.8 ms of 2.0 ms          |
+------------------------------------------------------------------+
```

Notes: rows 20 to 24 px, mono text for the whole console, timestamp in `text_tertiary`, a status glyph (not a coloured row) for the level, the source in `text_muted`, the message in `text`; an error row is expanded and shows the entity path and a "Go to" ghost button; the filter chips are the dashed add chip plus applied chips; the list is virtualised and sticks to the bottom until the user scrolls up (a "Jump to latest" chip appears).

### 12.4 Command palette

```
                +----------------------------------------------+
                |  (search) Search commands, entities, assets   Ask <Tab> |
                |----------------------------------------------|
                |  Suggestions                                  |
                |  [o] Open Scene...   Project          Command |  <- selected row
                |  [o] Crane          Gameplay          Entity |
                |  [o] crate_wood_01   Texture            Asset |
                |  Commands                                     |
                |  [o] Toggle Wireframe  Viewport     <W> <Z>   |
                |----------------------------------------------|
                |  Studio                 Open <Enter> | Actions <Ctrl><K>|
                +----------------------------------------------+
```

Notes: 640 px, radius 10, 15 percent from the top; the selected row is a `bg_selected` rounded rectangle (radius 6); icon tiles are 20 px; the right column is a type label or the shortcut chips; the footer follows the selected row; everything uses roles, so the panel is identical in dark and light.

### 12.5 Project hub

Moved: [hub](hub.md) holds the start screen and the Hub app (layout, sizes, states, and in its section 9 the values built today). Its section 3.1 revises the old rule of this section, "a list, not a card grid, no illustration" (proposed 2026-12-02, the owner chooses).

### 12.6 Task centre

```
+------------------------------------------------------------------+
| Tasks    3 running   1 failed                          [Clear done]|
+------------------------------------------------------------------+
| (/) Running                                                    3  |  <- group band
|  ATL-T-0231  (/) Import textures/props      14 of 37 files  00:08 |
|  ATL-T-0232  (/) Bake lightmap Harbor        62 percent     01:41 |
|  ATL-T-0233  (/) Compile shaders             queued                |
| (x) Failed                                                     1  |
|  ATL-T-0228  (x) Export win-x64   ATL-EXPORT-0003 missing icon    |
|                                          [Retry] [Show in console]|
| (v) Done (last hour)                                          14  |
```

Notes: grouped by status with the same band as every list; mono ids, status rings, tabular time and counts; a failure row carries its cause code and two ghost actions; progress is the ring and the text, with a thin 2 px bar only on the focused task; the same list backs the status-bar popover.

## 13. Implementation map (what changed in `atlas-ui-style`)

| Area | Before | Now |
|---|---|---|
| colour roles | 28 | **32**: added `bg_band`, `bg_keycap`, `border_strong`, `text_tertiary`; every tone retuned (section 5.3); the selected fill is neutral; the accent hue moved to cyan-blue (235) |
| minimums | text, ui, disabled | + `divider` 1.15, `soft` 1.3, `fill` 1.15 (high contrast 3.0, 4.5, 1.3) |
| audit pairs | 75 fixed pairs | **128**, plus components: tertiary text on all surfaces and states, selected row, keycap, divider, soft edge, status colours on hover and selected rows; new `Boundary::Soft` |
| density | rows 22, 28, 44; body 12 and 13 and 14 | rows 24, 32, 44; body 13 in compact and comfortable; new `list_row`, `group_header`, `nav_item`, `palette_input` heights |
| type | 6 steps, weights 400 and 600 | same steps retuned (13 px body), `Weight` (400, 500, 600), `FontFamily` with system stacks, letter spacing, tabular flag |
| radius | 2, 3, 4 | 3, 4, 6, 8, 10 (`Sm` to `X2l`) |
| elevation | a 1 px shadow on raised, 12 px blur on dialogs | no shadow on raised; menus 16 px, dialogs 32 px blur |
| motion | 80, 140, 220 ms | 60 (hover), 80, 120, 180 ms |
| components | 46 | **55**: `keycap`, `filter_chip`, `group_header`, `list_row`, `palette_row`, `palette_input`, `command_palette`, `sidebar_item`, `section_label`; the badge is neutral; the table header is a band; the tab marks the current one with an accent underline |
| new modules | | `icons` (52 line icons on the 16 px grid), `status` (six status rings) |

Theme documents keep working: a document written before this change lists only the 28 old roles and inherits the four new ones from its `base`; saving writes all 32. Error codes (`ATL-UIS-*`) are unchanged.

## 14. Verification

- **Contrast audit** over 128 role pairs and 55 components in 8 states in 3 themes (tests `audit_tests`, `component_tests`); the new minimums are restated independently in a test so a threshold cannot drift.
- **Golden values** for the new tokens, the density table, radii, weights, letter spacing, elevation and motion.
- **Shape rules as tests**: no control radius above 6 px, no floating radius above 10 px, no shadow on a non-floating component, neutral roles have chroma at most 0.02, the accent family has one hue, only the filter chip is dashed, only the scrim is translucent.
- **Icons**: every path stays in the 16 px grid and in the 1.5 to 14.5 safe area; names unique; every icon of the ten-window list exists.
- **Gallery freshness**: `docs/reference/ui-gallery.html` is regenerated by the example and compared in a test.
- **Not yet** (needs the renderer): visual regression of real panels; a colour-vision simulation of the status rings; text-scale runs at 200 percent.

## 15. Decisions and open questions

### Decisions (delegated to the lead engineer, 2026-10-17)
- **VL-1 Direction.** Decided: functional minimalism as in section 1, from the two references. Why: the owner chose it. Revisit if: the owner supplies new references.
- **VL-2 One accent, cyan-blue (hue 235 to 240).** Decided. Why: it is the colour of instrument displays, reads as "selection and focus" on grey, does not collide with green (success), amber (warning) or red (danger), and avoids the indigo and purple of generated interfaces. Revisit if: the owner wants another hue (a token change; the audit re-checks it).
- **VL-3 Selection is neutral, the accent marks focus, the current tab and primary actions.** Decided. Why: both references select with a lighter rectangle, and it keeps the viewport the only colourful area.
- **VL-4 13 px body in compact and comfortable.** Decided. Why: precise type at one size; density is room, not letter size. Revisit if: user tests show 12 px compact is wanted (one number).
- **VL-5 Dividers and soft edges have their own audited minimums** (1.15:1 and 1.3:1), fields keep the 3:1 edge. Decided. Why: quiet structure with a measured floor; WCAG's 3:1 applies to the edge that identifies a control, and a labelled button or chip is identified by its label.
- **VL-6 Own icon set on a 16 px grid, 1.5 px stroke** (UI-1 confirmed). Decided; licence of any future adopted set needs-human NH-20.
- **VL-7 System fonts until NH-20 closes**, Inter and JetBrains Mono recommended. Decided; the family choice and licence reading is needs-human NH-20.
- **VL-8 No shadow except on floating layers; a 1 px border on them too.** Decided.

### Decisions (lead, 2026-11-17, written here 2026-11-28 from audit 2026-11-16)
- **VL-9 This page is the one home of every visual value of the Studio** (audit AU-22). [studio-ux](studio-ux.md) section 2 links here and keeps only rules with no value; the [mockup](../../archive/design/studio-mockup.html) is a flow guide whose palette and sizes are superseded. Tabs: the current tab has a 2 px accent underline (section 11), as written here, not "no bright underlines" as studio-ux said. Rows: 24 px compact (audit AU-06), not 22.
- **VL-10 Selection in the 3D view is orange, as a viewport token** (section 5.5; audit AU-23, studio question Q1). Why: what engine users expect, and the token keeps it out of the UI chrome.
- **VL-11 Empty states are blank unless there is an action** (section 11; audit AU-14, studio question Q4). Why: the interface rule forbids explanatory text; a dot or a square is noise, not a state.
- **VL-12 Default viewport camera** (studio question Q2): middle drag orbits, right button looks and flies while held, Alt and left drag orbits; the full scheme is in [studio-ux](studio-ux.md) section 8.
- **VL-14 The interface of 2026-12-26** (owner): section 5.7; no high contrast theme in the Studio until the owner asks. It changes VL-11 (an empty Inspector shows the scene) and the canvas of VL-13 where the table says so.
- **VL-13 The Studio takes the approved canvas** (owner, 2026-11-29; package studio-visual). The Studio's palette, type and sizes are section 5.6, its icons section 9.4; the 13 px body, the cyan-blue accent and the neutral selected row of VL-2, VL-3 and VL-4 stay the values of the in-game and gallery themes. Why: the owner found the text too small, the icons hard to see and the organisation hard, and approved the canvas that answers it.

### Open
- **O1 (needs-human NH-20)** the bundled families and their licence texts (OFL 1.1 and the subsetting rule), and any adopted icon set.
- **O2** Mono-versus-proportional for the console message text: the console is mono (long lines, alignment), the rest is proportional. Revisit after the first real log.
- **O3** The three axis ticks in vector fields (X, Y, Z in three hues) are the only colour in the inspector. They carry meaning (axes) and match the viewport gizmo; if they feel loud in use, drop them to a tertiary tone and keep only the gizmo colours.
- **O4** Whether the command palette uses an icon tile (as drawn) or a bare icon at compact density: a one-flag change; decide with the first real command list.
- **O5** A colour-vision simulation test for status colours (accessibility D5) once the renderer exists.
