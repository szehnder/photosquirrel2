# GPUI / gpui-kit notes

Lessons learned while building with gpui-kit 0.7.x (`gpui-pre` 0.3.x). Add to this file whenever an API surprises you.

## Basics
- `use gpui_kit::*;` brings in GPUI. Components are under `gpui_kit::component::*` and unstyled behaviour under `gpui_kit::base::*`.
- Entry point: `gpui_kit::application().run(|cx| { gpui_kit::init(cx); gpui_kit::open_window(opts, cx, |window, cx| cx.new(|cx| View::new(window, cx))) })`.
- Headless UI tests: add `gpui-kit = { features = ["test-support"] }` under dev-dependencies and use `#[gpui_kit::test]`. See gpui-kit's `TESTING.md`.

## Painting many primitives (graph canvas spike)
- **Always paint large batches inside `window.paint_layer(bounds, |window| …)`.** Outside a layer every
  `paint_quad`/sprite is inserted into the scene's bounds tree to compute a draw order: ~1.5–2 µs each when
  primitives overlap. Inside a layer they share one order and cost ~90 ns.
- Primitives in the same layer draw in insertion order. Use separate layers for things that must stack (edges, then nodes).
- `Path` (`push_triangle` is public) is rasterised through a full-window MSAA intermediate pass, and vertices
  are copied several times. It's fine for a few shapes, slow for tens of thousands of triangles.
- `window.paint_svg(bounds, key, Some(svg_bytes), TransformationMatrix, color, cx)` draws an instanced
  monochrome sprite with an arbitrary 2×2 transform plus translation (applied in device pixels, around the
  window origin). Culling uses the *untransformed* bounds, so request the tile inside the content mask and
  move it with the transform. Good for rotated lines and arrows.
- `window.paint_image(bounds, image_bounds, …, Arc<RenderImage>, 0, false)` draws a straight-alpha **BGRA**
  image scaled to `image_bounds` and clipped to `bounds`. Every new `RenderImage` is uploaded to the atlas.
  Call `window.drop_image(old)` when replacing one.
- `window.request_animation_frame()` re-notifies the current view next frame. On Wayland no frames arrive
  while the window is hidden or occluded, and unfocused windows are throttled to 30 fps (`inactive_frame_interval`).
- GPUI logs through the `log` crate; the app installs `env_logger` (`RUST_LOG=gpui_wgpu=info` shows the
  selected GPU). `ZED_DEVICE_ID=0x<pci-device-id>` forces an adapter.
- Headless tests: `cx.add_window_view(|_, cx| View::new(cx))`, then `cx.run_until_parked()` to lay out and
  paint, then `cx.simulate_mouse_down/move/up(...)`; read state with `view.read_with(cx, …)`.

## App shell (dock, themes, palette, tests)
- **`#[gpui_kit::test]` + `use gpui_kit::*` in a test module recurses.** With `test-support`, the glob
  exports GPUI's `test` macro, which shadows the built-in `#[test]` that `#[gpui_kit::test]` expands to.
  In unit-test modules that glob-import (directly or via `use super::*`), add
  `use ::core::prelude::v1::test;`, or import Kit items explicitly.
- **Asset sources:** `gpui_kit::assets::Assets::load` returns `Err` (not `Ok(None)`) for paths it does not
  ship, so chain it **last** after any `icon_assets!` extras (`ui_workspace::assets::AppAssets`). Register
  the source with `application().with_assets(..)` or every `Icon` renders blank.
- **Dock:** build with `DockSkin::dock_area(id, Some(version), window, cx)`; add panels through
  `panel_handle(entity)` (`DockLayout::tabs().panel_view(..)`, `add_panel_view`), otherwise the skin
  cannot read titles. `DockArea::dump()/load()` round-trip `DockAreaState` (serde). Restoring needs every
  panel registered with `register_panel(cx, name, builder)` first. Dock resize maps the pointer position
  to the dock edge (no grab offset), so a drag that starts inside the 1 px handle lands within ~2 px.
- **Dialogs** live in gpui-kit's `Root` overlay, outside the app view: actions dispatched from inside a
  dialog do not bubble to the workspace. The palette closes, then focuses the workspace and dispatches
  (`window.defer`). Open dialogs focus themselves; focus an input inside one via a deferred
  `state.focus(window, cx)`. Headless tests must open windows with `gpui_kit::open_window` (wraps `Root`)
  and `VisualTestContext::from_window`, not `add_window_view`, or `open_dialog` has nowhere to render.
- **Actions route through the rendered dispatch tree.** `window.dispatch_action` before the first frame
  is lost; do startup dispatches inside `window.on_next_frame`.
- **Key hints:** `Kbd::binding_for_action` shows the *last* binding registered for an action, and only the
  first keystroke of a chord. Register the primary binding last; avoid chords for commands you advertise.
- **Theme:** load a gpui-kit `ThemeSet` JSON with `ThemeRegistry::load_themes_from_str`, assign
  `Theme::light_theme/dark_theme`, then `Theme::change(mode)`. Changing mode reloads the theme file and
  resets font sizes, so set `font_size`/`mono_font_size` afterwards via `Theme::update`. `Theme::font_size`
  is the window rem size (gpui-kit `Root` applies it), so it scales every component: that is our zoom.
  `Theme::default().apply_config(&Rc::new(config))` resolves a theme without an `App` (contrast tests).
- **Fonts:** `cx.text_system().add_fonts(vec![Cow::Borrowed(bytes)])`. The test platform's text system is
  a no-op; to test real font loading use `gpui_kit::platform::current_platform(true).text_system()`.
- **Test ids:** only elements with `.id(..).test_support()` are visible to `window.find/try_find/click`.
- **No public way to fake an OS appearance change** in tests (`TestWindow::simulate_appearance_change` is
  reachable only inside gpui). Keep the observer thin and test the handler it calls.
- **`--command <action>`** (e.g. `workspace::OpenCommandPalette`) dispatches any registered action after
  the first frame; combine with `cargo xtask screenshot` to capture a specific UI state.

## Screenshots on the dev machine (KDE Wayland)
- Windows launched by `cargo xtask screenshot` from an agent's shell receive one or two frames and then no
  more Wayland frame callbacks (even `--perf-hud`, which requests every frame, records a single interval),
  although spectacle captures them as the active window. Background results that arrive later (a
  connection finishing, a query completing) are therefore not visible in the PNG. Capture states that exist
  by the second frame (`--command` dispatches right after the first) and verify asynchronous behaviour with
  headless tests and logs (`RUST_LOG=ui_workspace=info` logs connection status changes). Interactive
  launches by the user are not affected in the same way; see `docs/benchmarks/graph-canvas-spike.md` for the
  frame-pacing notes from the render gate.

## Code editor (query-editor)
- `EditorState::new(window, cx).language("gremlin").default_value(..)` + `Editor::new(&state)`. Register a
  tree-sitter language with `component::highlighter::LanguageRegistry::singleton().register(name,
  &LanguageConfig::new(name, language, vec![], highlights, "", ""))` (gpui-kit feature `tree-sitter`). The
  grammar must use the same `tree-sitter` crate version as gpui-kit (0.26).
- **Highlight queries:** only gpui-kit's capture names are themed (`function`, `variable.special`, `type`,
  `constant`, `string`, ...; dotted names fall back to their prefix), and **the first matching pattern
  wins** for a node, so put specific patterns before general ones. Editor colours come from the theme's
  `highlight` section (`editor.background`, `syntax.*`); without one a dark theme gets a white editor.
- `set_value` does not emit `InputEvent::Change` (no events while setting); mirror programmatic changes
  yourself (`QueryEditor::set_text`). `replace_all` is one undoable edit (use it for formatting);
  `replace` replaces the selection.
- Diagnostics: `state.diagnostics_mut()` → `reset(&rope)` + `push(Diagnostic::new(start..end, msg)
  .with_severity(..))` with LSP `Position`s (`rope.offset_to_position`), then `cx.notify()`.
- Hover: set `state.lsp_mut().hover_provider = Some(Rc::new(impl HoverProvider))`; return markdown `Hover`.
- Range decorations (`create_range_decorations_collection`, `RangeDecorationStyle::Fill`) track edits on
  their own; good for the "statement that will run" highlight.
- The editor binds `secondary-enter` (inserts a newline and emits `PressEnter`). To make Ctrl+Enter run a
  query instead, bind your action in a more specific context: `Some("QueryEditor > Input")`.
- Typing `(` auto-inserts `)`: tests that need exact text should set it rather than type it.
- Multi-tab bars render `Panel::tab_name()` instead of `title()` when it is `Some`; leave it `None` to show
  rich titles (badges). `DockSkin::set_close_button_visible(true)` enables tab close buttons (panels opt out
  with `closable() -> false`).
- In headless tests `background_spawn` work runs on the test dispatcher's thread, so latency measurements
  include "background" work; real builds are faster.

## Query execution and results
- From async contexts (`cx.spawn`, `cx.spawn_in`), `entity.read_with(cx, ..)` and `entity.update(cx, ..)`
  return the value directly in this GPUI version (no `Result`); `WeakEntity::update` still returns a
  `Result`. `Task<T>` returned by an entity method can be awaited directly.
- Bridging a tokio stream to the UI: run the stream on the I/O runtime (`spawn_io`), send messages over a
  `futures::channel::mpsc` channel, and drain it in a `cx.spawn` task that updates the entity. Stop with a
  `oneshot` the I/O loop `tokio::select!`s on.
- **Don't rebuild views per batch.** A results view that clones all items and rebuilds its table model on
  every batch went quadratic (609 rebuilds, 115 s for 57k edges). Read items in place (move them out of
  the entity and back: `mem::take`), and throttle rebuilds adaptively: interval = max(100 ms, 4 × last
  rebuild cost).
- Key contexts can carry state: `KeyContext::new_with_defaults()` + `add("QueryRunning")` on the root while
  a query runs, and bind Esc in `"QueryRunning > Input"` (`>` means any ancestor), so Esc cancels only then.
- gpui-kit `TableDelegate::render_th` can replace the header cell entirely; we render our own sort headers
  (ascending → descending → off) because the built-in cycle starts descending. `uniform_list` (gpui)
  virtualises fixed-height rows: the JSON tree and console use it.
- Test-dispatcher timers use a fake clock: a `background_executor().timer()` never fires in a test unless the
  clock is advanced, so throttled work must also run on the final update.
- Gremlin Server 3.7 keeps evaluating a script after the client stops reading (no protocol-level cancel
  for sessionless `eval`); Cancel stops delivery, and the server stops at its evaluation timeout.

## Graph view
- gpui-kit `ContextMenuExt::context_menu` builds its menu in a deferred call on the next frame, so a child's
  own right-button `on_mouse_down` runs first: the canvas records the node under the pointer there, and the
  menu builder reads it. `PopupMenu::action_context(focus)` routes `.menu(label, action)` items to that
  focus handle (and shows their key hints); closures go in `PopupMenuItem::new(..).on_click(..)`.
- Bind keys like Delete to a context set on a wrapper around the canvas only (`"GraphCanvas"`), not on the
  whole view, or they fire while typing in the view's search box.
- `window.is_action_available(&action, cx)` tells whether the focused element's dispatch path handles an
  action; the palette uses it to offer graph commands only while the graph is focused.
- `VisualTestContext::simulate_event(MouseDownEvent { click_count: 2, .. })` simulates a double click
  (`simulate_mouse_down` always sends `click_count: 1`).
- Camera tweens in the canvas use real `Instant`s, not the test clock: tests sleep for the tween and then
  `render_frame`.
- Gremlin Server returns `path()` (and `select()`) vertices without properties; the graph marks such
  vertices as placeholders and fetches them with `g.V(ids)` so captions appear.
- Toolbar dropdowns: `use gpui_kit::component::menu::DropdownMenu as _;` then
  `Button::new(..).dropdown_menu(|menu, window, cx| menu.item(PopupMenuItem::new("x").checked(on).on_click(..)))`.
- A background thread (the layout worker) cannot wake GPUI directly; the canvas polls its latest-wins frame
  slot in `paint` and keeps calling `window.request_animation_frame()` while a layout runs.
- `window.paint_svg` caches one atlas tile per (path, size): drawing sprites at their final size thrashes
  the atlas as nodes resize with zoom. Request a fixed-size tile at the canvas origin and scale it into
  place with a `TransformationMatrix` (device pixels), as the canvas does for edges, shapes and icons.
  Inline SVG bytes (`Some(data)`) need no asset; `None` loads the path (e.g. `icons/plane.svg`) from the
  app's asset source.
- An entity created inside another entity's update must not read that entity in its constructor
  ("cannot read X while it is already being updated"); defer with `cx.defer_in(window, ..)`.
- The design-token check matches substrings such as `rgb(` and `hsla(` anywhere on a line, including in
  function names; keep colour helpers in a `theme.rs` module and name them without those substrings.

## Actions that carry data

`actions!` only declares unit actions. For data (e.g. a connection id plus a query), derive it:
`#[derive(Clone, PartialEq, Debug, gpui_kit::Action)] #[action(namespace = workspace, no_json)]`.
`no_json` drops the `Deserialize`/`JsonSchema` requirement, so such actions cannot be bound in keymap JSON. A
palette entry needs `Default`. Panels dispatch them with `window.dispatch_action(Box::new(..), cx)`, and the
workspace handles them in `on_action`.

## Finding an open panel of a given type

`dock.read(cx).layout(DockPlacement::Center)?.panels()` yields `PanelId`s. Then
`dock.read(cx).panel(id)?.view().downcast::<MyPanel>()` returns the `Entity` to inspect, for example to reuse
a tab, and `dock.select_panel(id, window, cx)` focuses it.

## Editor completion, code actions and auto-pairs (gpui-kit 0.7)

- `state.lsp_mut().completion_provider = Some(Rc::new(..))`. The provider filters and ranks itself, and the
  menu shows items in the order given. Return `text_edit` ranges, built with
  `rope.offset_to_position(byte)`, so the typed prefix is replaced. `is_completion_trigger` runs per edit
  on the main thread. `completion_menu_state()` (doc-hidden) exposes `open` and `items` for tests.
- There are no snippet tab stops and no signature-help popover, so we place the cursor and render the
  signature strip ourselves.
- The editor auto-closes `(` and quotes when typing, but not text inserted by a completion.
- `code_action_providers` is a list of `CodeActionProvider`s, opened with Ctrl+. (built in).
  `perform_code_action` is called inside the editor state's update, so edit the state in
  `window.defer(cx, ..)` or it panics with "already being updated".

## Dialogs animate in

`open_dialog` and alert dialogs slide and fade in over real time. In headless tests, wait for the
target's bounds to stop changing before `window.click` (see `crates/ui-workspace/tests/support`).

## Reaching the workspace from a panel; actions from clicks

- `Workspace::for_window(window, cx)` reads the window's `Root` (`gpui_kit::component::Root`) and
  downcasts its `view()` to `Workspace`.
- A panel that needs a workspace method calls it inside `window.defer(cx, …)`. `cx.defer_in` would run
  while the panel itself is still being updated.
- `window.dispatch_action` from a button click may not reach handlers on ancestors when nothing focused
  is on that path.

## Edits then actions on the editor

`QueryEditor` analyses text in its `InputEvent::Change` subscription, which is a deferred effect.
Programmatic edits followed by `run()` in the same update see the old document, so defer the `run`
(`cx.defer_in`).

## Flex rows with long text

A `flex_1` text child without `min_w_0()` will not shrink, so it pushes siblings (buttons) beyond the
panel, where clicks land on whatever is drawn there.

A plain text `div` beside a fixed-width column (a right-aligned count, an icon) has the same problem even
without `flex_1`: it keeps its unwrapped width and runs past the panel's border. Give the text
`flex_1().min_w_0()` so it wraps, and the row `items_start()` so the column stays level with the first line
(the Duplicates view's "In this group" lines, `review-progress-anchor`).

## Headless tests: what you can and cannot inspect

`TestWindowExt` (`find`, `try_find`, `within`, `click`, `input`, ...) sees element ids, not rendered
text. To check a message, give its element an id, or assert on the model behind it. A component that
only shows inside a dock panel after app state changes (the results panel waits for a run) is easier to
test in its own window: `gpui_kit::open_window(.., |_, cx| cx.new(|_| View::new()))`, then
`VisualTestContext::from_window`.

Typing with `window.input(c)` inserts at the cursor. A field with a default value (the host field's
`localhost`) needs `set_value("")` first, or the typed text is prepended to it.

## Editor: no inline annotations

The gpui-kit code editor supports range decorations (`create_range_decorations_collection`, with Fill or
Frame and an optional colour), diagnostics and completion. It has no inlay hints and no virtual text, so
per-step annotations (the debugger's counts) have to live outside the text. `InputBaseState::set_disabled`
makes the editor read-only.

`ElementSnapshot::disabled()` is `None` for gpui-kit `Button`s: they don't expose the flag. Test a disabled
button by clicking it and asserting that nothing happened.

## Dialogs: Enter means "confirm"

gpui-kit dialogs bind Enter to `Confirm`, which, without an `on_ok` handler, **closes the dialog**,
even while focus is in a text field. A form in a dialog needs `.on_ok(|_, window, cx| { submit; false })`
(return `false` to stay open until the submit succeeds). Enter on a focused button reaches both the button
and the dialog, so make the submit idempotent while it runs.

## Accessibility: names and the snapshot API

`Button` derives its accessible name from `.label()` or `.accessibility_label()` only, **not** from
`.tooltip()`. Icon-only buttons use `ui_theme::ButtonTip::tip(text)`, which sets both. Inputs fall back to
the placeholder; the code `Editor` needs `.aria_label()`. A plain `div` takes `.role(Role::..)` and
`.aria_label(..)`.

`gpui_kit::base::test_support::snapshots(window)` returns every element registered for observation
(gpui-kit's own buttons, inputs and tabs register themselves), each with `role()`, `label()`, `visible()`
and `focused()`. The dock's tab strip (tabs, the "…" menu, close and dock-toggle buttons) has no names and
no hook to add them.

## Focus and keyboard

`Root` binds Tab and Shift+Tab to `focus_next` and `focus_prev`. Buttons are tab stops and draw a focus ring.
A clickable `div` is not a tab stop: give it a `cx.focus_handle().tab_stop(true)`, `.track_focus(&handle)`,
an `on_key_down` for Enter, and `.when(handle.is_focused(window), |d| d.focus_ring_style(window, cx))`
(`ThemeStyled`). Hover-only actions that are tab stops must also show while focus is inside
(`handle.contains_focused(window, cx)`), or Tab lands on invisible buttons.

## Reduce motion

`App::reduce_motion()` / `set_reduce_motion()` exist and gpui's `with_animation` and gpui-kit's components
honour them, but GPUI does not read the OS setting. `ui_workspace::motion` does, and the Motion setting
decides. Custom animations (the graph camera) check `cx.reduce_motion()` themselves.

## Tests: waiting on GPUI tasks

`futures::executor::block_on(task)` on a GPUI `Task` in a test deadlocks: the task needs the test executor to
run. Use `cx.foreground_executor().block_test(task)`.

## Building actions by name

`cx.build_action(name, None)` fails with "cannot be built from JSON" for actions declared with
`#[action(no_json)]` (structs with fields such as `OpenSchemaGraph { connection }`). The app's `--command`
falls back to the command palette's registry (`palette::CommandRegistry`), which holds a default instance of
every registered command; reuse that instead of adding JSON support.

## Scripted UI states need time

`--run`, `--ask` and `--command` fire on the first frame, before a connection is up, the schema is loaded or
focus has settled in a new tab. States that depend on those (debug sessions, the schema graph, a schema-checked
assistant card) need `--command-delay SECONDS`. On KDE, `cargo xtask screenshot` activates the Gremliner window
through a KWin script before `spectacle -a`, but check that the PNG is the app's size (1570×1058 at the default
window size) when the delay is long; focus can still move.

## gpui-kit 0.7.3 differences (app-shell)

- **`test-support` pulls `gpui-fast` into Cargo.lock.** gpui-kit 0.7.3's `test-support` feature lists weak
  features (`gpui-fast?/test-support`); Cargo still resolves the optional dependency for the lockfile
  (rust-lang/cargo#10801). `gpui-fast` pins exact versions that conflicted with our lock (`cocoa =0.26.0`,
  `unicode-properties`). Fix: lock `cocoa` 0.26.0 and `unicode-properties` 0.1.3 (what a fresh resolve picks).
  `cargo update -p X --precise` fails one package at a time here because every attempt re-resolves the rest.
- **`.test_support()` changes the element type** when `test-support` is on: it returns `Observed<Stateful<Div>>`,
  not `Stateful<Div>`. Helpers that return a styled element must return `AnyElement` (or `impl IntoElement`
  with explicit `use<..>` captures), never a concrete `Stateful<Div>`.
- `FluentBuilder` (`.when`, `.when_some`) is not in `gpui_kit::*`: `use gpui_kit::prelude::FluentBuilder as _;`.
  gpui-kit's `Input` does not implement it; branch on the builder by hand.
- **The test scheduler rejects wake-ups from foreign threads** ("Detected activity on thread ... Your test is
  not deterministic"). A foreground task awaiting a `futures::oneshot` filled by a real OS thread (our
  `ps-service` thread) fails the test. `ui_workspace::service::Reply` is polled on GPUI timers instead
  (1 ms backing off to 8 ms, only while a call is pending); tests advance the fake clock
  (`cx.executor().advance_clock(..)`) while waiting.
- **Resizable splitters without the dock:** `div().on_drag(Marker(side), |m, _, _, cx| cx.new(|_| *m))` on the
  grip and `.on_drag_move::<Marker>(cx.listener(..))` on the root; `DragMoveEvent::bounds` is the root's bounds,
  so a panel width is `pos.x - bounds.left()` (or `bounds.right() - pos.x`). `window.drag(from, to, cx)`
  (TestWindowExt) drives it in tests.
- **Single-letter shortcuts** bind in `"Shell && !Input"`: `!Input` is evaluated over the whole context path,
  so they never fire while any text field has focus.
- **First-frame-only screenshots:** on KDE Wayland agent-launched windows often get just one frame, so state
  set after it (an async query result, a `--command` dispatched in `on_next_frame`) never reaches the PNG. The
  shell waits up to 3 ms for an instant catalog answer before its first frame (`Reply::wait_briefly`), and
  `--command shell::OpenSettings` / `OpenCommandPalette` / view commands are applied while the window is built
  (`Shell::apply_startup_command`). `img()` with an asset PNG also loads asynchronously (blank in frame one);
  the brand mark is a tinted vector icon instead.
- `Hsla::opacity(f)` multiplies alpha; `Rems * f32` works for proportional sizes.

## Gallery grid (gallery change)
- **Fade-in without element opacity.** `Window::with_element_opacity` is `pub(crate)`, so a custom element
  cannot fade a `paint_image`. Paint the image, then a cover quad of the placeholder colour with alpha
  `1 - t` in a *later* `paint_layer` (inside one layer quads draw before polychrome sprites whatever the
  insertion order, so the cover must be in its own layer).
- `RenderImage::new(vec![image::Frame::new(RgbaImage)])` builds a texture (the buffer is read as BGRA;
  zune-jpeg 0.5 decodes straight to `ColorSpace::BGRA`). A `Vec<Frame>` converts into the `SmallVec` it
  wants. The atlas upload happens on the first `paint_image` of that id, so cap first paints per frame to
  bound upload spikes; `drop_image` needs a `Window`, so evicted images are queued and released at the next
  paint.
- **f32 is not enough for a million rows.** 1M items at 96 px is ~7 M px of content; keep the scroll offset
  and row tops in `f64` and convert to viewport-relative `Pixels` per cell.
- A `canvas(prepaint, paint)` inside a `div` with `on_mouse_down`/`on_scroll_wheel`/`on_action` listeners is
  enough for a virtualized grid; paint inside `entity.update(cx, |this, cx| this.paint(bounds, window, cx))`
  and never `cx.notify()` from paint (it repaints forever); use `window.request_animation_frame()` while
  animating.
- Background results (decodes, pages) must be cached negatively too: a thumbnail that is absent must not be
  re-requested every frame, or paint -> request -> notify -> paint never parks (headless tests hang).
- `simulate_click` at a point outside the window's viewport silently hits nothing; `layout` math may still
  map it to an item. Make test cells small enough that both endpoints are on screen.
- `ScrollDelta::pixel_delta(line_height)`: GPUI's own scroll containers add `delta.y` to a negative
  offset, so a downward scroll is a negative `delta.y`.
- gpui-kit 0.7.3 `InputState::value()` takes no `cx`; `Input::small()` needs `use gpui_kit::component::Sizable`.
  `uniform_list(..).track_scroll(&handle)` takes a reference.
- **Start-up grace instead of a loading flash** (`ui_workspace::startup`): with an existing library the first
  frame waits (at most 1.2 s, only before frame one) for the warmed catalog summary, the ID list, page 0 and
  the visible thumbnails, so frame one already is the gallery. This is also what makes scripted screenshots
  possible on KDE Wayland, where agent-launched windows get only one or two frames. Primed textures are
  marked as already shown, or the fade-in cover would be frozen into the screenshot.
- SQLite `mmap_size` makes touched catalog pages count in `VmRSS` (as `RssShmem` when the catalog is on
  tmpfs), once per connection that touched them: a 1M catalog showed ~2 GB resident with a 4 GiB map and
  ~440 MB with 256 MiB per reader, although the process allocates ~110 MB. Read-only connections therefore use
  no map and a 2 MiB page cache (`ps_catalog::db::open_reader`); idle RSS on 1M items is ~213 MB. Find such
  costs with `/proc/<pid>/smaps` summed by mapping (the catalog file shows up by name).

## Review views (duplicate-review, ai-insights)
- **Focus handover between views.** A view that takes focus for its own key context (Duplicates binds J/K/1-9/S
  in `"Duplicates && !Input"`) leaves the window focused on an element that is no longer rendered once the shell
  switches views; key dispatch then falls back to the root and every `Shell` binding stops working.
  `Shell::show_view` now refocuses the shell first; views take focus back when shown (deferred `window.focus`).
- `img(Arc<RenderImage>)` (`ImageSource::Render`) paints in the first frame, unlike asset paths; use it for
  decoded thumbnails in ordinary layouts. Wrap it in an `overflow_hidden()` box with a fixed height, or an
  `ObjectFit::Contain` image can spill below its slot.
- `cx.processor(|this, range, window, cx| ..)` gives `uniform_list` item closures `&mut Context<View>`, so rows
  can use `cx.listener` and per-view caches.
- Scripted screenshots of states that are not reachable by a shell `--command` in frame one use dev-only env
  hooks: `PHOTOSQUIRREL_REVIEW_TAB=suggestions` (Duplicates opens on similar shots) and
  `PHOTOSQUIRREL_SETTINGS_SECTION=ai` (settings opens on a section), `PHOTOSQUIRREL_SETTINGS_CONFIRM_BETA=1` (the
  Update channel row shows the beta question), `PHOTOSQUIRREL_REPORTS_SCROLL=cleanup`
  (Reports opens scrolled to the Cleanup panel). `photosquirrel --demo-ai-insights N`
  (hidden) stores recorded demo insights, shown with a "Demo data" chip.
- `Role::CheckBox` (capital B); `InputState::masked(true)` hides a key while `value()` still returns it.

## Scan dashboard, Export and Reports (scan-dashboard, export)
- **Waking a model from `render` must be idempotent.** The status bar wakes the scan monitor on every render
  (to pick up runs started elsewhere). If the monitor's sampling step calls `cx.notify()` even when nothing
  changed (no run: `None` again), render -> wake -> notify -> render never parks: headless tests hang in
  `run_until_parked` and the app spins a core. Notify only on change, and do end-of-run work once per run.
- Headless `window.try_find` only sees elements that were painted: rows below the fold of the test window
  (the third lane of the dashboard) are not found. Assert on the model behind them, or on visible rows.
- A real `ps-service` engine in a headless test is fine as long as GPUI only polls it (timers plus a blocking
  `snapshot()` on `background_spawn`); pump real time and the fake clock together (`scan_real.rs`).
- Scripted screenshots of the scan views: `photosquirrel --demo-scan running|paused|interrupted|complete`
  (hidden) drives Sources, Export and Reports from `DemoBackend::screenshot` over `FakeScanService`, installed
  with `views::scan::install_primed`, which loads sources, the first snapshot, the recent-finds thumbnails
  (`ThumbStrip::prime_blocking`, real thumbnails of the `--data-dir` catalog) and the Export plan and Reports
  data before frame one. `cargo xtask screenshot` now finds the binaries under `CARGO_TARGET_DIR`.

## Gallery filter bar and inspector AI section (ai-insights, export)
- `Button::selected(..)` comes from the `Selectable` trait, which gpui-kit 0.7.3 does not re-export under an
  obvious path (`gpui_base::Selectable` through `gpui_component`'s private `component_traits`). The Library's
  AI and export-status menus show their state in the label ("AI insight (2)", "Pending") and in a removable
  chip row under the toolbar instead.
- Headless clicks on an inspector row must wait until the row is *entirely* inside the scroll container:
  `ElementSnapshot::visible()` is true for a partly clipped element, and `window.click` aims at its centre,
  which can lie outside the clip and hit nothing (`reveal_in_inspector` in `tests/gallery.rs` checks the
  bounds against `inspector-scroll`).
- Scripted screenshots of a filtered Library: `photosquirrel --gallery-filter children,pending` (hidden) sets
  the start-up filters before the warm-up, so the filtered list is ready in frame one.

## Start-up loads and scripted screenshots (M2 gate fixes)
- Views that load data before frame one (Duplicates, AI Review) go through `StartupGrace::within(deadline, job)`:
  the job runs on a helper thread and the UI thread waits at most until the grace deadline, then falls back to
  the asynchronous path. Never run catalog queries on the UI thread "just during the grace" without a deadline.
- A scripted screenshot on a reused `--data-dir` restores the last session's `ui-state.json` (active view,
  inspector state). Delete it before each capture, or pass the view's `--command`, or the PNG shows whatever
  view the previous capture left open.
- First launch answers the catalog summary without opening (creating) a catalog, so frame one is the welcome
  view; anything that makes the summary slow again brings back an "Opening your catalog…" first frame.

## Toolbars and tooltips (second M2 gate fixes)
- A toolbar row of `flex_none` children overflows when narrow (inspector open) and the last child is clipped
  by the panel edge. Put the optional controls (filter chips) in a `flex_1().min_w_0().flex_wrap()` group, keep
  the must-see ones (count, sort) `flex_shrink_0` outside it, and give the row `min_h` instead of `h` so a
  wrapped second line has room. Chips need `whitespace_nowrap` or their labels wrap inside the chip.
- A plain text cell gets a hover tooltip with `.id(..)` (it must be stateful) and
  `.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx))`;
  use it where `text_ellipsis` cuts a value (the Excluded reasons column).
- `review_kit::chip(id, text, ..)` and `icon_chip(id, ..)` carry that tooltip themselves (release-hygiene gate
  fixes): a tooltip needs a stateful element, so every chip takes an id, unique among its siblings (a repeated id
  shares hover state and the tooltips fight). The tooltip is `Tooltip::element(..)` around a `div` with the id
  `{id}-tip` and `test_support()`, so a headless test can hover it: `simulate_mouse_move(bounds.center(), None,
  Modifiers::none())`, `advance_clock` past the 500 ms show delay, `run_until_parked`, then look the `-tip` id up.
- `max_h(window.viewport_size().height * 0.8)` caps an overlay sized in rems (the settings window) so it still
  fits the minimum window size; its body scrolls.

## One consistent demo library for screenshots (M3/M4 gate fixes)
- `photosquirrel-cli --data-dir D demo` seeds the library every screenshot uses: the small corpus as three
  sources ("Laptop", "Backup Drive", "Family NAS"); the first two are scanned and exported to
  `D/PhotoSquirrel Library`, the third is scanned afterwards. So the navigator, status bar, Export plan, Reports
  and (with `--demo-scan`, whose simulated run now mirrors the catalog's own sources) the Sources view show the
  same counts.
- Export and Reports load their plan and report inside the start-up grace (`StartupGrace::within`) when shown by
  `--command`, so frame one is not a loading card on the real backend either.
- `PHOTOSQUIRREL_DISPLAY_HOME=D` (dev only; `cargo xtask screenshot` sets it for seeded surfaces) makes
  `kit::display_path` show paths under the scratch data folder as `~/...`, so captures carry no real home path.

## Idle Sources screenshots and demo insights (second M3 gate fixes)
- The Sources view on the real backend loaded its rows asynchronously, so a scripted capture without
  `--demo-scan` was often "Reading sources…". `ScanMonitor::prime_within_startup_grace` now loads the sources and
  the last run inside the start-up grace when the view is shown by `--command shell::ShowSources`.
- `--demo-ai-insights N` on a `photosquirrel-cli demo` data folder describes each image from the scene it was
  rendered from (`<data-dir>/demo-corpus/truth.json` -> `ps_fixtures::plan::scenes_by_content`), so the captions
  in AI Review and the inspector match the thumbnails.

## Chips, wrapping toolbars and timing tests (release-hygiene)
- **A `v_flex` column stretches its children to its width** (`align-items: stretch`), so a `flex_none` chip in a
  card column always has a box exactly as wide as the card: a too-long label spills out of that box and the card's
  `overflow_hidden` cuts it at the border. Test the *label's* bounds, not the chip's (`chip_label` in
  `review_kit.rs` takes an id), and give the label `min_w_0().whitespace_nowrap().overflow_hidden()
  .text_ellipsis()` inside a `max_w_full().min_w_0().overflow_hidden()` chip.
- The headless text system (`NoopTextSystem`) lays out every character 0.6 em wide, wider than real proportional
  fonts, so width tests are on the safe side; `Tokens` sizes are rems, so card and text scale together with the
  UI font size.
- Separators between wrapping toolbar groups: use a wider `gap_x` between `flex_none` cluster `div`s instead of
  divider elements, which a wrap can leave alone at a line end. Give clusters `max_w_full().flex_wrap()` too, or
  one wider than the narrowest centre (960 px, inspector open) overflows.
- Timing tests on a loaded machine: `clock_gettime(ThreadCPUTime)` (rustix `time`) gives the render thread's CPU
  time, but in the dashboard frame test wall and CPU time were equal within 1% even at load 23 on 16 threads:
  what moved the p95 was a slow period hitting one series' block of frames. Alternate the compared rigs frame by
  frame (ABAB, flipping which goes first) instead of in rounds.
- Background work in headless tests runs on the test thread: a control that blocks its background task (the
  cancel's `wait_stopped`) blocks `run_until_parked` for that long in real time, which is fine for the real
  engine (its threads keep running) and must not wait on the GPUI fake clock (it would never advance).

## Cleanup selection tree (cleanup-selection)
- `ScrollHandle::scroll_to_item` / `scroll_to_top_of_item` only record a request; it is applied in a later
  prepaint from the children's bounds of the *previous* layout, so a request made in the first `render` does
  nothing until a second frame. A dev hook that must scroll in a screenshot keeps re-requesting for a few
  frames and calls `window.request_animation_frame()` (`ReportsView`, `PHOTOSQUIRREL_REPORTS_SCROLL`).
- A `uniform_list` inside a page that scrolls as a whole needs a definite height: the tree gives it
  `rows.min(12) * row height` (`Tokens::size`), so it scrolls inside the card and builds only the rows on
  screen (a headless test on 20,000 folders counts the built rows). Clickable check boxes and chevrons are
  siblings in a row, never nested in a clickable row, so one click is one action.
- Disabled `kit::button`s report their label as `"<label> (unavailable)"` to headless `label()` lookups.

## Decoder detection and its notices (heic-system-decoders)
- Work that runs on a plain OS thread (decoder detection in `ps_service::decoders::DecoderHub`) must not wake the UI:
  `ui_workspace::decoder_status` polls `DecoderHub::try_get` on GPUI timers (25 ms backing off to 400 ms) and sets a
  global, so headless tests stay deterministic and the first frame never waits for detection.
- `AsyncApp::update` returns `()` in this GPUI version for a closure returning `()`; `let _ = cx.update(..)` trips
  clippy's `let_unit_value`.
- Ids built from a tuple (`.id(("plan-better-copy", i))`) are `ElementId::NamedInteger`, which `window.try_find`
  does not match by the string `plan-better-copy-0`; use `SharedString::from(format!(..))` for ids tests look up.
- Dev-only hooks for scripted screenshots: `PHOTOSQUIRREL_DECODER_FIX=open` (the run summary's "How to enable
  HEIC previews" open in frame one) and `PHOTOSQUIRREL_BETTER_COPIES=open` (the Export view's better-copies list
  open). `PHOTOSQUIRREL_HEIF_DECODER=none` or `PHOTOSQUIRREL_LIBHEIF=/nonexistent/libheif.so.1` make the app
  behave as if no HEIC decoder were installed.

- **`#[test]` inside a view module of `ui-workspace`:** a `mod tests { use super::*; ... }` imports the view's
  `gpui_kit` glob (`use gpui_kit::*` brings in `gpui_kit::test`), so plain `#[test]` expands to the gpui test macro
  and fails with "recursion limit reached while expanding `#[test]`". Import the items the test needs by name
  instead of `super::*` (as `views/reports.rs`'s `alert_tests` does), or use `#[gpui_kit::test]` deliberately.

## Scripted captures draw only the start-up frames

A window launched by `cargo xtask screenshot` (no input arriving) presented two frames and then nothing more on
KDE Wayland: an entity notified later (a detail loaded on a background task) was not drawn, even after KWin
activated the window. Whatever a capture must show has to be ready inside the start-up grace
(`ui_workspace::startup::StartupGrace`): state the first frame reads must be set synchronously, not from an event
delivered after the update (the Excluded view sets its inspected file when it installs its list, so the inspector
loads the details within the grace). Headless tests call `window.render_frame` themselves and do not show this.


## Placeholder tiles and their dialog (preview-placeholders)
- The grid draws placeholder tiles in five extra layers per frame (surfaces, hatch and glyph sprites, chips, text,
  mark icons), batched over every visible cell (`ui_gallery::placeholder::Layers`), never per cell. The hatch is an
  inline SVG (`paint_svg(.., Some(bytes), ..)`) stretched over the surface with `preserveAspectRatio="none"`; one
  atlas tile per cell size.
- I already toggles the inspector in `Shell && !Input`; a deeper context (`GalleryGrid`) binding the same key would
  win while the grid is focused and break the inspector toggle, so the placeholder shortcut is Shift+I everywhere.
- Scripted screenshots: `--gallery-select N --command shell::ShowPreviewHelp` opens "Why no preview?" for item N in
  frame one (its content is read inside the start-up grace); `PHOTOSQUIRREL_GRID_CELL=96` starts the Library
  grid at another tile size (a harmless screenshot hook, in release builds too, which `cargo xtask screenshot`
  runs: the user can zoom the same way); `--gallery-filter no-preview[=<reason>[:<format>]]` starts it filtered.

## Folder pickers and one-task steps in tests (responsive-add-source)
- `cx.prompt_for_paths(..)` on the test platform queues the prompt; answer it with
  `TestAppContext::simulate_path_prompt_response(|options| Some(vec![path]))` (`did_prompt_for_paths()` tells whether
  one is open). Dropping the answer (`None`) is a cancelled picker.
- `run_until_parked` runs the foreground continuation *and* the background work it spawns, so a state that lives only
  between them (an "Adding…" row before the add answers) is never observable that way. `cx.executor().tick()` runs a
  single task: step until the state exists, then `render_frame`.
- A blocking delay inside a backend method called from `background_spawn` blocks the test thread (background tasks
  run there): use it only to prove the state was set before the work ran, not to wait in parallel.


## App time, the quit hook and the first frame (auto-updates)
- `cx.background_executor().now()` is the test executor's clock under `#[gpui_kit::test]` (real `Instant` otherwise),
  and `advance_clock` fires each due timer once. A loop of `timer(TICK).await` plus that clock lets a headless test
  idle for 48 hours of app time in a few seconds; `updates_ui::UpdateModel::now` takes the later of it and the wall
  clock, so a real laptop that slept still counts the time.
- `cx.on_app_quit(|cx| async {})` runs when the app quits, from `cx.quit()` and the last window closing alike. It
  cannot cancel the quit, and its future gets at most `SHUTDOWN_TIMEOUT` (200 ms). Start detached work in the
  callback itself (the update helper waits for this process's pid), never anything slow. It also fires after
  "Restart now" already started the helper, so the service ignores the second hand-off.
- `.test_support()` turns a `Stateful<Div>` into `Observed<..>`, which does not chain as a `Div` any more: call it
  last, or build the children first and return `AnyElement`.
- The first-frame hook (`window.on_next_frame`) is where a trial start of a new version is recorded; the catalog
  (`Library::defer_open`) opens on a plain thread after it, so a version that cannot draw never migrates the catalog.
- Window activation: `cx.observe_window_activation(window, |this, window, cx| ..)` (on the shell's `Context`) runs on
  every activation change, active or not, so test `window.is_window_active()` inside it; it is not called when the
  subscription is made. The shell uses it for the focus re-check of offline sources (ADR-0136). Headless: the test
  platform fires it when the active window changes, so `cx.deactivate_window()` then `window.activate_window()`
  gives one inactive and one active event; activating the already active window fires nothing. Debounce with
  `cx.background_executor().now()` so `advance_clock` moves it in tests.
- `cargo xtask screenshot` cannot show a re-check finishing (see "Screenshots on the dev machine"):
  `RUST_LOG=ui_workspace=info` logs `re-checking the sources (Asked)` or `(Focus)` when one starts. A KWin
  script that activates the app window sends no `wl_keyboard.enter`, so GPUI reports no activation change there;
  test the focus rule headlessly.

## Reports UI and its dev-only screenshot switches (update-telemetry)
- `telemetry_ui::TelemetryModel` mirrors `UpdateModel`: a snapshot read on the background executor, ticks on the
  executor clock (so headless tests idle for 48 hours of app time), nothing on the UI thread touches a file. The
  card, the Privacy group and the dialog read the snapshot; `TelemetryService::availability()` is pure (no I/O) and is
  the only thing `render` asks the service.
- The health question's card is only shown when `availability() == Ready`, which no shipped build is (the endpoint
  constant is empty). So a screenshot of it needs a developer build with `PHOTOSQUIRREL_TELEMETRY_SERVER=http://127.0.0.1:9`
  (loopback, nothing listens; the override is accepted in any build and gives a developer build a system value of
  `archive`). Also needed: the update question answered (settings `[updates] mode = "automatic"` in `--config-dir`)
  and a seeded library (`photosquirrel-cli --data-dir D demo`), or the card waits for the next start by design.
- `--command shell::OpenSentDialog` opens "See exactly what is sent" before the first frame. The Privacy group is the
  last block of Settings > General, below the fold at frame one: `PHOTOSQUIRREL_SETTINGS_PRIVACY_FIRST=1` draws it
  first (dev only). A narrow capture needs `ui-state.json` in the data dir with a small `window`.
- A settings window left open while a headless test idles for days of app time re-renders on every tick and is very
  slow (minutes): open it after the idle loop, as `scenario_settings_reports_cannot_be_sent_yet` does.
- Rows in the settings body below the fold are not `visible()` to `exists(..)`: assert through
  `SettingsWindow::visible_keys` or open the dialog through `Shell::open_sent_dialog` directly.
