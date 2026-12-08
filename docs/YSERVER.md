# Steam's X server: yserver, rootless on hyprix

Version 1, a draft written on 2026-09-28 for the customer, who decides §8.
The customer chose the server on 2026-09-27 (`docs/BACKLOG.md` Decisions):
[yserver](https://github.com/joske/yserver), Rust and MIT, with a rootless
Wayland backend that Ferrix adds. This document is the design that decision
asked for, written after the feasibility pass (§2), and before anything is
built.

## 1. What this is, and what it is not

The Steam client is an X11 program, and hyprix speaks only Wayland. This
document says how yserver becomes the X server between them:

* **how it is built and carried**: a pinned release, Ferrix's patches, and
  a data volume (§3);
* **the backend**: every top-level X window becomes a window on hyprix, and
  hyprix's input goes back into X (§4);
* **what hyprix needs**: nothing new to start with (§5);
* **the tests**, which follow `test-foot` (§6);
* **the slices and their points** (§7).

It is not GPU acceleration for X clients. yserver hands hyprix its frames
as `wl_shm` copies -- hyprix has had `zwp_linux_dmabuf_v1` since 2026-10-07
(`docs/GPU.md` §3.13), which yserver does not use yet -- and draws on the
CPU through lavapipe. That is enough to show and use a window.
It is not fast. §4.3 says where the dmabuf path attaches later.

It is not a window manager either. yserver keeps no decorations and does no
tiling, because hyprix does both. It is also not Xwayland's `xwayland_shell_v1`
protocol, which is for a server whose surfaces the compositor has to match up
with X windows itself. Here the X server is the Wayland client, so it knows
which window is which.

**Exit of this design:** on x86-64 under KVM, `run-compositor --everything`
starts yserver as `:0`. An X client started from the terminal opens a window
that hyprix shows and tiles, takes keys and clicks, opens a menu where X puts
it, and closes when hyprix's close key is pressed. After that comes Steam's
bootstrapper (I5b of `docs/I386.md`).

## 2. What the feasibility pass found (2026-09-28)

`cargo xtask test-yserver` boots Ferrix with a volume holding Debian 13's
x86-64 libraries, Mesa's lavapipe, `x11-utils`, and yserver 1.6.0 (`0d00e81`)
built against them. yserver starts on `:1` with no DRM card and no input
device, renders through Vulkan on the CPU, and answers `xdpyinfo` about one
second after the boot's shell starts. It lists 21 extensions, among them
GLX, Present, RENDER, RANDR, MIT-SHM, Composite, XInputExtension, XKEYBOARD
and XTEST. Ferrix changed nothing for it.

Ferrix gets three things wrong, and none of them matters to this design:

* a `NETLINK_KOBJECT_UEVENT` socket opens but never hears an event (it was
  `EPROTONOSUPPORT` until 2026-09-30), so yserver's udev monitor and
  libinput's seat see no devices come or go. The Wayland backend uses neither;
* `KDGKBMODE` on the console is `ENOTTY`, so yserver does not take the
  console over, which a rootless server must not do anyway;
* with no outputs, the root window is 0×0. The backend has to give it a
  size (§4.2).

It took two changes to yserver: `YSERVER_ALLOW_NO_INPUT`, a patch of ours
that lets it start without an input device, and the shader compiler named
through `GLSLC` at build time.

## 3. The build and the volume

yserver's own binary links libdrm, gbm, libinput, udev, xkbcommon, freetype
and fontconfig, so it is built as Chrome is carried: an x86-64 glibc program
against Debian 13's `-dev` packages, running on those packages' libraries
from the data volume. It is not built on ferrousli. That port is a question
for after Steam runs.

* **The source** is a fork of yserver under the customer's GitHub account
  (decision 1, §8), branched from the 1.6.0 tag (`0d00e81`) and pinned by
  commit; upstream's `master` was merged into it on 2026-10-03 (`3875be0`,
  86 commits past 1.6.0). Ferrix's changes are commits on the fork, starting with
  `YSERVER_ALLOW_NO_INPUT`, and the Wayland backend is added there.
  `tools/common/fetch/fetch-yserver.sh` fetches the pinned commit and builds it,
  and writes the commit beside the volume's image. `cargo xtask` refuses an
  image made from any other commit: one made before the pin moved still
  starts and answers `xdpyinfo`, but takes no input from hyprix.
* **The Wayland client** is Ferrix's own client runtime,
  `compositor-toolkit`, over `compositor-wire`, `compositor-protocol` and
  `compositor-shm` (decision 2, §8). The fork takes it as a git dependency
  on this repository at a pinned commit. It is MIT, uses only std and
  `libc`, and has already been tested against hyprix. The toolkit waits in
  its own `dispatch`, so it hands its socket to yserver's core loop
  (`Client::as_raw_fd`) and is dispatched with a zero timeout when the
  socket is readable, which reads without blocking.
* **The volume** carries the packages listed in the fetch script, each
  pinned by SHA-256 as `fetch-chrome.sh` pins them, plus yserver, stripped. `run-compositor --everything` merges it into its volume, as it
  already merges steamcmd's. A pinned package the mirror has since dropped
  (trixie-security keeps only a package's latest update) is fetched from
  snapshot.debian.org as the archive was on the day the pins were taken,
  and checked against the same SHA-256; `FERRIX_YSERVER_POOL` names the
  directory the downloads are kept in, an empty one to fetch as a new
  machine does.

## 4. The backend

### 4.1 Shape

`WaylandBackend` wraps the existing `KmsBackend`, running headless, and
passes its roughly 200 drawing, RENDER, DRI3, Present and GLX methods
through unchanged. The survey counted about 215 methods on the trait
(`yserver-core/src/backend/trait_def.rs`), 94 of them required. Writing them
again would mean writing an X renderer. What is new sits around the renderer:

* **the connection.** A Unix socket to `$WAYLAND_DISPLAY` binds
  `wl_compositor`, `wl_shm`, `xdg_wm_base`, `wl_seat`, `wl_output`,
  `zxdg_decoration_manager_v1` and, later, `ext_data_control`. Its fd is a new
  `BackendFdKind::Wayland`, and its dispatch arm receives `&mut ServerState`.
  That is one arm in `core_loop/run.rs`. The alternative is to disguise the fd
  as `Libinput`, which would save a core change and cost a lie.
* **a top-level map** from X window to Wayland objects, driven by the hooks
  the core already calls: `register_top_level`, `map_subwindow`,
  `unmap_subwindow`, `configure_subwindow` and `sync_top_level_order`. The
  hooks without state look the window up in `ServerState.resources` at their
  next state-bearing call.
* **selection at startup.** The backend is chosen when `WAYLAND_DISPLAY` is
  set and `YSERVER_BACKEND=wayland` asks for it, so a KMS boot never takes it
  by accident.

### 4.2 Windows

* **Screen.** One RandR output, named `WAYLAND-1`, the size of hyprix's first
  `wl_output`, gives the root its size. `HostX11Backend`'s synthetic
  `ynest-0` output is the template. A second screen is later work.
* **Contents.** Every child of the root is redirected inside the server,
  through the COMPOSITE redirect backing that `KmsBackend` already supports
  (`supports_redirect_activation`). One backing then holds a top-level's
  whole subtree, which is the image the compositor needs. As built in Y3,
  a core helper, `redirect_subwindows_for_server`, makes the record that a
  client's `RedirectSubwindows(root, Manual)` would make, owned by the
  server (`SERVER_OWNER`), as Xwayland does for its `serverClient`. The
  backend calls it on every loop iteration, which also puts it back after
  a server reset. A client that asks for the same redirect afterwards gets
  `BadAccess`, as it would under Xwayland. So no X compositing manager runs
  under this server, and Steam does not need one.
* **Mapping.** Each window is classified when it maps:
  * a normal window becomes an `xdg_toplevel`. It gets a title from
    `_NET_WM_NAME` or `WM_NAME` and an app id from `WM_CLASS`'s class, and
    each is updated through `on_window_property_changed`.
    `WM_TRANSIENT_FOR` becomes `set_parent`. `_MOTIF_WM_HINTS` without
    decorations asks for client-side decoration, which is what Steam's
    frameless windows want.
  * an override-redirect window (menus, tooltips, drop-downs) becomes an
    `xdg_popup` on the top-level that last had the pointer or the keyboard. Its
    positioner uses a 1×1 anchor rectangle at the window's X position,
    relative to that parent, with gravity bottom-right and no constraint
    adjustment. hyprix places a menu exactly there (`test-xwindow`'s menu case
    checks it).
    Subsurfaces are not an option, because hyprix does not draw them.
* **Coordinates.** Each top-level keeps the position X gave it in root
  coordinates, wherever hyprix actually tiles it. Pointer input is
  translated as the window's X position plus the surface-local position, so
  X hit-testing and popup placement agree with each other. Wayland does not
  let yserver learn where hyprix put a window, and a program that reads its
  own root position gets X's answer, as it would under Xwayland.
* **Size from the compositor.** An `xdg_toplevel.configure` with a size
  becomes a `ConfigureWindow` of the X window, and `close` becomes
  `WM_DELETE_WINDOW`, or `KillClient` for a window without that protocol.
  The core has no call that lets a backend start either, so two small core
  helpers are added. As built in Y5a, they are `configure_window_for_server`
  and `close_window_for_server`, each driving the request's own handler as
  a window manager's request would. A window is shown at its own size
  rather than the configured one, as Xwayland does, so until the X client
  has taken the size it shows at the size it has; hyprix stretches it to
  the tile meanwhile. `WM_TRANSIENT_FOR` naming a shown window makes the
  new window a dialog of it (`xdg_toplevel.set_parent`, sent before the
  first commit).
* **Drags by a window's own title bar.** A window that draws its own title
  bar, as Steam's sign-in window does, sends the root `_NET_WM_MOVERESIZE`
  when it is pressed there. The server lists the hint in `_NET_SUPPORTED`
  and, as the announced window manager, queues the request
  (`ServerState::server_wm_requests`) for the backend. The backend turns a
  move or a pointer resize into `xdg_toplevel.move` or `resize` with the
  press's serial (the toolkit's `drag_window`). hyprix then drags a floating
  window until the button comes up, and passes the release on to the client.
  It leaves a tiled one where it is. Added 2026-10-03 (fork `54aa541b`);
  `test-xwindow`'s drag case presses the floating dialog through QEMU and
  sends the request with `xmoveresize`.

### 4.3 Frames

After each loop iteration, the backend takes each top-level whose backing
changed and whose last frame callback has come. It reads the window back
through the engine's `get_image` into that window's `wl_shm` buffers, then
attaches, damages, commits and asks for the next frame callback. On lavapipe
this is one extra copy of memory the CPU already drew into.

As built in Y3, "changed" is the backing's `content_version`, which every
drawing into it bumps. The whole window is read back and damaged, not the
damaged rectangles: an idle window costs nothing, and a busy one is read
once per frame of hyprix's. Reading only the damaged rectangles is the next
step if a large window turns out to be slow. The headless renderer's own
composition of the root is left as it was. Under a Manual redirect the
windows take no part in it.

Now that hyprix has `zwp_linux_dmabuf_v1` (version 3, `docs/GPU.md` §3.13), the backing's
existing dmabuf export (`kms/vk/dri3.rs`) can replace the readback, and a GPU
render node replaces lavapipe. Neither changes the backend's shape.

### 4.4 Input and the cursor

* `wl_keyboard.key` becomes a `HostInputEvent::Key` with evdev + 8, and then
  goes through yserver's own XKB state (`cook_host_key`). The keymap hyprix
  sends is not used. yserver is started with `XKB_DEFAULT_LAYOUT` and
  `XKB_DEFAULT_VARIANT` from hyprix's `input:kb_layout`, so both agree.
  Keyboard enter and leave become X input focus on the window.
* `wl_pointer` motion becomes `PointerMotion` in root coordinates (§4.2).
  Buttons pass through. Wheel `value120` becomes the synthetic scroll buttons
  that yserver's libinput thread already makes.
* The cursor comes from `get_active_cursor_image`. It is copied into an shm
  buffer and set with `wl_pointer.set_cursor` on each enter and each cursor
  change.

As built in Y4, the seat is its own module on the fork,
`crates/yserver/src/wayland/input.rs`. Everything reaches X through
`handle_host_input`, as a KMS server's libinput thread's events do, so
yserver's grabs, key repeat, XKB and XI2 apply unchanged. It differs from
the plan above in three places:

* **The keymap.** yserver takes hyprix's layout when it connects: the
  toolkit reads the keymap hyprix sends, and the server compiles the same
  layout and variant by name. No `XKB_DEFAULT_LAYOUT` has to be passed.
  A layout hyprix changes later is not followed, because a new keymap
  would owe the X clients a MappingNotify.
* **Hit-testing.** X top-levels keep their root positions, so two of them
  that hyprix shows apart can overlap in root coordinates. A new core
  field, `ServerState::pointer_scope`, keeps the hit test to the top-level
  the pointer is on, as Xwayland's `xwl_xy_to_window` does. Off every X
  window the pointer is on the root, which sends the last window its
  `LeaveNotify`.
* **Focus.** Keyboard enter goes through a new core helper,
  `set_input_focus_for_server`, which does what a validated SetInputFocus
  does. Keyboard leave sets the focus to None and releases every key still
  down. The toolkit's own key repeat is dropped, because the X server
  repeats a held key itself.

The wheel takes hyprix's clicks where it counts them, else ten units of
`wl_pointer.axis` a click. The cursor goes through the toolkit's new
`Client::set_cursor_image` (Ferrix `e348bd13`). Two yserver bugs, found by
the test and fixed in the core for every backend, are the fork's `ed44c36`
and `e81b3a5` (§9).

**A game's pointer lock** (stage 24, `docs/GAME-PATH.md` §4.7; fork
a1d0dcb3, `crates/yserver/src/wayland/lock.rs`). A game that grabs the
pointer, hides the cursor and warps the pointer to its window's centre after
each motion cannot work on the plain path: X's warp moves X's pointer only,
hyprix's goes on, and the next `wl_pointer.motion` puts X's pointer where
hyprix's is. yserver binds `zwp_pointer_constraints_v1` and asks for a
persistent `zwp_locked_pointer_v1` on the window by Xwayland's rule
(`xwl_seat_maybe_lock_on_hidden_cursor`, `xwl_seat_emulate_pointer_warp`):
the cursor hidden (the None cursor, XFIXES `HideCursor`, or a cursor with
no opaque pixel, which is how SDL and most games hide it; Xwayland counts
only the first), hyprix's pointer and keyboard on the window, and a grab
confining the pointer to it or a `WarpPointer` landing in it. While hyprix
says `locked`, each `relative_motion` moves X's pointer by its distance from
where X has it, one core motion and one XI2 raw motion each, at the input's
stamped time; `wl_pointer` motion is not followed. It lets go when the
cursor is shown, the window loses hyprix's pointer or keyboard, the grab it
was taken under ends, or, for a lock taken by a warp alone, X's pointer
leaves the window. A hidden cursor is now hidden on hyprix too. A warp,
the game's or a confining grab's pull, sends no XI2 raw motion, as in Xorg
(`miPointerMove` with `POINTER_NORAW`; fork ac2485ea), so a game counting
raw events sees one a motion.
`YSERVER_POINTER_LOCK=0` turns it off. With the lock, hyprix's input thread
(I1) carries an X game's motion as it does a Wayland client's.

### 4.5 The clipboard

X selections are handled only inside yserver's core, which has no internal
client. The bridge adds core hooks for a selection that is owned or asked
for. The Wayland side is an `ext_data_control` client, as `vdagent` is, so no
focus serial is needed. It carries text only at first (`UTF8_STRING`,
`text/plain;charset=utf-8`), the same as the SPICE bridge.

As built in Y6, the bridge is the fork's `crates/yserver/src/wayland/clipboard.rs`,
for `CLIPBOARD` and `PRIMARY` both:

* **The core's pieces.** A window of the server's own,
  `selection_window_for_server` (an unmapped `InputOnly` child of the
  root, owned by `SERVER_OWNER`), owns X selections for the compositor and
  asks X clients for theirs. A `ConvertSelection` of a selection it owns,
  and a `SelectionNotify` sent to it, have no client to go to, so the core
  queues them in `ServerState::server_selection_events` for the backend.
  The backend's own requests are `set_selection_owner_for_server`,
  `convert_selection_for_server`, `change_property_for_server` and
  `send_selection_notify_for_server`, each driving the request's handler.
* **X to Wayland.** An X client that owns a selection gets a data source
  offering text set as the compositor's. A Wayland paste from it becomes
  the server's `ConvertSelection` for `UTF8_STRING`, then `STRING`, whose
  answer is read off the server's window into the paster's pipe.
* **Wayland to X.** A compositor selection offering text makes the
  server's window the X owner, unless it is the server's own source coming
  back, which carries a marker type. An X client's `ConvertSelection`
  becomes a `receive` on the compositor's offer, read from a pipe into the
  requestor's property. `TARGETS` is answered at once.
* **Transfers** move a little each loop iteration without blocking, the
  loop woken every 5 ms while one is under way, and give up after five
  seconds. `INCR` is not done: a selection larger than one property is
  refused both ways.
* **The toolkit** needed `Client::adopt_new_ids` (Ferrix `f1ced561`): an
  offer's types follow the `data_offer` that makes it in the same read,
  and an offer adopted after the event had lost them.

## 5. What hyprix needs

Nothing, for §7's first four slices. Every protocol above is already
advertised. Y5a made hyprix float a dialog, a window with a parent, as
Hyprland does: configured 0x0 at its first commit, it floats at the size of
its first buffer, centred over its parent. There are two defaults to add:

* **A window rule for tiling.** hyprix tiles every toplevel, as Hyprland
  tiles X windows by default. Steam's main window tiles well. Its small
  dialogs are better floated, which a `windowrule` matching Steam's class
  does in the desktop's configuration, not in code.
* **A `exec-once` line** for yserver in `--everything`'s configuration, with
  `DISPLAY=:0` in the environment of programs started from the terminal.

## 6. The tests

* **`test-yserver`** stays as it is now: headless, with `xdpyinfo`, on the
  volume `fetch-yserver.sh` makes (Y1). It runs on demand, because it
  attaches a volume, like `test-steamcmd`.
* **`test-xwindow`** follows `test-foot`. Since Y2 it boots the compositor
  with yserver as its client and requires `xdpyinfo`'s screen to be the
  compositor's screen, the size yserver says it took. From Y3 on it also
  runs `xev` from the volume, then:
  * requires the window on the screendump (Y3). The test looks for xev's
    subwindow, a white square in a 4-pixel black border, which reaches
    hyprix only through the top-level's backing. It also requires
    `hyprctl clients` to list the window with xev's title, `Event Tester`,
    and the class `Xev`. xev sets no `WM_CLASS`, so the script sets one
    with `xprop` once the window is up, which also tests a class that
    changes after the window is made;
  * injects keys and a click through QMP and requires `xev`'s KeyPress and
    ButtonPress lines (Y4). The pointer is put at (120, 120) in xev's
    window, then come a left click, a wheel click down and the keys `a` and
    `z`. xev must report its focus, the pointer's entry, the motion, the
    press and release of button 1, button 5 and the `a` key, each at
    (120, 120) give or take 2 pixels. Then `xwininfo` asks for a window to
    be picked, and the test clicks xev's window again. That window must be
    the one picked, and the server's log must show the cursor it gave hyprix
    changing when `xwininfo` grabbed the pointer;
  * after the input, maps a second `xev`, unmaps it with `xdotool`, gives
    it `WM_TRANSIENT_FOR` naming the first and its own 178×178 back, and
    maps it again: `hyprctl clients` must list it floating at 178×178
    (Y5a). The first xev's size in X must be the size hyprix tiled it at,
    and the screendump white out to the tile's far corner, where the grow
    exposed it. Then hyprix's `closewindow` on the first xev, which xev
    hears as `WM_DELETE_WINDOW`, must end it;
  * then opens `xfontsel`'s field menu, holding button 1 down on it
    through XTEST with `xdotool`, as a hand would (Y5b). The server must
    log a popup for it, and the screendump must show the menu's one-pixel
    black border where X put it, at xfontsel's tile plus the popup's place
    on xfontsel, while the button is down and not before. xfontsel's
    layout, and so its menu, comes from its app-defaults file, which the
    image links in from the volume's `/etc/X11`;
* last, the clipboard (Y6), for `CLIPBOARD` and `PRIMARY` each: `xclip`
  copies and hyprix's `clip` pastes, then `clip` copies and `xclip`
  pastes, and each must get the other's text. A server without the bridge
  fails it: `clip` finds nothing and `xclip` pastes its own copy.
* Each slice runs `cargo xtask check` before it lands. The tests are
  on-demand boots and do not join the item gate, because test time is the
  customer's first priority.

## 7. Slices and points

| Slice | What | Points |
|---|---|---|
| Y1 | `fetch-yserver.sh`: the fork at a pinned commit, pinned packages, the build, the volume; `test-yserver` on it. **Done 2026-09-28** | 3 |
| Y2 | `WaylandBackend` skeleton: connection, fd kind, `WAYLAND-1` output and root size; `xdpyinfo` shows hyprix's size (`test-xwindow`). **Done 2026-09-28** | 5 |
| Y3 | Top-levels: redirect, `xdg_toplevel`, shm readback, frame callbacks, title and app id; `test-xwindow` sees `xev`'s window. **Done 2026-09-28** | 8 |
| Y4 | Input and cursor: keys, pointer, wheel, focus, `set_cursor`; `xev` reports the injected events. **Done 2026-09-28** | 5 |
| Y5a | Transients, compositor resize and close; the core helpers. **Done 2026-09-28** | 5 |
| Y5b | Popups; the menu case. **Done 2026-09-28** | 3 |
| Y6 | Clipboard: core selection hooks, `ext_data_control` bridge, text. **Done 2026-09-29** | 5 |
| Y7 | yserver in `--everything`: `exec-once`, `DISPLAY`, window rules. **Done 2026-09-28** | 2 |

That is 36 points, against stage 19's 40-point first guess for an X server.
Y1 to Y4 are the smallest thing that shows a usable X window. After that,
I5b (the Steam bootstrapper) needs Y5 and Y7, and is sized separately once it
has run.

## 8. Decisions for the customer

Taken on 2026-09-28:

1. **Where the backend's code lives: a fork of yserver on the customer's
   GitHub account.** It was chosen over a patch series in this repository and
   over offering it upstream from the start. The fork is easier to offer
   upstream later.
2. **The Wayland client library: Ferrix's own** `compositor-wire`,
   `compositor-protocol` and `compositor-shm`. It was chosen over the
   `wayland-client` crate.
3. **The design is approved** for building, starting with Y1.

Still open:

4. **System V semaphores** (`docs/I386.md` I5). steamcmd carries on without
   them. Whether the Steam client does is found out at I5b, and the answer
   comes back as a decision then.

## 9. Where it stands

(since the newest entry below: `tools/common/fetch/fetch-yserver.sh` now pins `YSERVER_COMMIT=7fff741d` (88cc1a881, 2026-11-07), after 9984af8a (3ef4375f6, 2026-10-28) and the rebase onto upstream's rootless core 496bf8e6 (da9ef16cd, 2026-11-06); the pins named in the entries below are those of their dates, and the fork's file paths in this document are as of the pins they were written against.)

2026-10-24: **a frame-generation pair is shown half a period apart.**
`fetch-yserver.sh` pins the fork at c3fa8de2, past 5fc69322 (every present
reaches hyprix) and 182c8471. With Endfield's FSR3 frame generation the
game presents its generated and real frame 1 to 3 ms apart, then nothing
for about 55 ms; FSR3 would space them itself through
`VK_EXT_present_timing`, which Mesa's X11 swapchain lacks. The server now
holds the second of a steady pair until the first plus half the average
pair period, FSR3's own pacer's rule, and holds nothing else: a frame that
comes alone, the first of a pair, and every frame of a game without pairs
go at once, and a held frame a newer one would replace is queued, so none
is dropped (`kms/render/wl_direct.rs` in the fork;
`YSERVER_PAIR_PACING=0` turns it off). On the N150 in the world the frame
intervals went from about 17 and 42 ms in turn (sd 12) to 29 to 30 ms (sd
0.8 to 0.9) at the same 33 to 34 frames a second; with frame generation
off nothing is held. Every volume built over yserver's tree is made again
for the pin. The next pin, 5cd1bad4, ends a title at a NUL: a Zenity
window of ProtonFixes had one in `_NET_WM_NAME`, hyprix refused its
`set_title`, and the server made the window again on every pass of its
loop, 112 times in a minute, each leaving hyprix an empty tile. A window
the compositor refuses is now tried again once a second.

2026-10-22: **an Intel client's frame reaches hyprix without a copy.**
`fetch-yserver.sh` pins the fork at ab63f4b1. The card-less Wayland
server offers DRI3 (its Vulkan device's render node, or the machine's only
one), and a whole-window DRI3 present goes to hyprix as the client's own
buffer over `zwp_linux_dmabuf`, which hyprix offers beside an i915 node
(8ac90e973). On the N150 a game went from 12.4 to 14.5 fps. Present's
idle and complete go out without waiting for hyprix to release the
buffer: a game that reuses an image early can show a torn frame, the
exposure the mapped path already had. Every volume built over yserver's
tree is made again for the pin.

2026-10-15: **an X game's pointer lock** (§4.4). The fork's a1d0dcb3, on
I1's e13992e3, asks hyprix for a locked pointer when a client hides the
cursor and grabs or warps the pointer in its window, and moves X's pointer
by each relative motion while it holds. `test-xlatency` ends with a game's
grab and warps and fails a yserver that does not lock
(`YSERVER_POINTER_LOCK=0`, the control). The XI2 raw motion of no distance
it sent for each warp (243 raw for 121 motions and 122 warps), which Xorg
does not, is gone with ac2485ea (pinned): 121 raw for 121 motions, and the
gate fails a warp's raw motion. The same commit carries a motion's stamped
time into X's core and XI2 events on the KMS backend.

2026-10-15: **the Present clock keeps one refresh.**
`fetch-yserver.sh` pins the fork at d2bf56e2. The clock no longer takes a
frame callback's time as its MSC's: hyprix draws when the server's commit
comes, so a callback came after the MSC it was taken for by the server's
readback and hand-over, and while a client drew each MSC the clock ran at
15.7 ms rather than hyprix's 13.33. It is now a timer at the rate hyprix
reports, its period kept in nanoseconds, and hyprix's frames follow it
(`docs/GAME-PATH.md` §12 has the measurements, before and after).
`cargo xtask test-frames` now fails a clock whose longest MSC is more
than 1% of a refresh longer than its shortest. The fork's next commit,
f1d6cc18, adds a test of the clock and nothing else.

2026-10-14: **a new machine builds the volume again.** Pins of the
security archive had left it: `libpng-dev` and `libpng16-16t64`
`1.6.48-1+deb13u5` (its index lists only `deb13u6`) and `linux-libc-dev`
`6.12.101-1`, so `fetch-yserver.sh` built only where a pool kept them.
It now takes such a file from snapshot.debian.org at 2026-09-27, the day
of the pins, under the same SHA-256. Of the other fetch scripts, only
`fetch-chromium-arm64.sh` pinned files that have left (Chromium
`154.0.8037.57-1~deb13u1`), and it does the same at 2026-09-26.
`test-steam-window` and `--everything` now refuse a Steam window volume
whose `yserver/yserver.commit` is not the pin, as `test-yserver` and
`test-wine` refuse theirs; `--everything` makes it again with
`fetch-steam-window.sh` first.

2026-10-14: **a Present clock on the Wayland backend.** `fetch-yserver.sh`
pins the fork at 2966c377. The backend had no clock for the Present
extension: a client's `NotifyMSC` stayed at 0, and its first
`PresentPixmap` ended the server on lavapipe. The root's RandR output now
has a clock, as Xwayland's does (`fcc145c4`): its MSC and UST advance at
each frame hyprix sends and, between frames, once a refresh period of the
rate hyprix reports, about 75 Hz on Ferrix (74.992 Hz). yserver logs the
rate at startup ("the Present clock runs at"). On the way: on a Vulkan
device without `VK_KHR_external_semaphore_fd`, lavapipe's, a completion
polls its fence instead (`c56a5e57`), which is the crash; and a parked
`PresentPixmap` completes at its MSC, not early in a blackout flush, while
the Wayland link is attached (`2966c377`). Every volume built over
yserver's tree is made again for the pin.

2026-10-12: **what Wine's X driver needed** (stage 23, E1.5;
`docs/WINE.md` §5). `fetch-yserver.sh` pins the fork at 1a8752e8, which
since 2026-10-13 also answers a local client's XVidMode gamma writes as
Xwayland does (`docs/WINE.md` §8). The
Wayland backend lists no RandR provider, as Xwayland does: its Vulkan
renderer, listed with no CRTC and no output, made Wine find no monitor and
wineserver divide by a DPI of zero; Wine now reads `WAYLAND-1` from the
screen's resources. And the server sets `WM_STATE` (`NormalState` at a
client's `MapWindow` of a top-level, `WithdrawnState` at its `UnmapWindow`)
while it names itself the window manager, as an ICCCM window manager does:
Wine took no size the compositor gave its window until that came.
`test-xwindow`, `test-yserver`, `test-wine` and `test-dxvk` pass on volumes
made from the pin.

2026-09-29, later: **a window of a fixed size floats at that size**, as in
Hyprland. yserver passes `WM_NORMAL_HINTS` on as `xdg_toplevel`'s least and
greatest size (fork `c5b5935`, which `fetch-yserver.sh` pins), and hyprix
floats a window whose least size is its greatest (Ferrix `ec4ce6b2`); Steam's
sign-in window is one, and was tiled to fill the screen. `against_hyprix`
requires a 150x90 fixed window to float at 150x90 (tiled at 598x438 with the
rule taken out), yserver's unit test reads the hints' flags, and
`test-xwindow` passes on a volume made from the pin. Not yet seen on Steam's
own window.

2026-09-29: Y6 is done, and with it all 36 points. X's `CLIPBOARD` and
`PRIMARY` and hyprix's clipboard and primary selection follow each other
both ways, for text (§4.5); `fetch-yserver.sh` pins the fork at
`9b55c06` and adds `xclip` to the volume. `test-xwindow` copies and pastes
across in both directions for both selections, on its own volume and with
`--everything`; the same test on the server before Y6 fails, with `clip`
finding nothing and `xclip` pasting its own copy. What Y6 found:

* **The toolkit lost a data offer's types.** A program's own objects are
  adopted after the event that makes them, which is too late when the
  object's events follow in the same read: every `data_offer` came with
  no types. `Client::adopt_new_ids` (Ferrix `f1ced561`) says ahead of time
  what an event's new objects are.
* **The core had no way to own or ask for a selection itself**, and a
  `ConvertSelection` of a selection owned by a window of the server's own
  was answered as if nothing owned it. The queue and the server's own
  requests of §4.5 are the change.
* **Not done.** `INCR`, so a selection over one property's size is
  refused; and types other than text (images, files), which the design
  left for later.
* **Estimate against spend.** 5 points estimated, about 4 spent: both
  gate runs green the first time, and the negative control failed as it
  should.

Before it, 2026-09-28, later: Y7 was done too, 31 of the 36 points.
`run-compositor --everything` merges yserver's volume into its own and
starts yserver on `:0` as a client of hyprix, from `exec-once`, with
`DISPLAY=:0` for every program the desktop starts, and floats Steam's
friends list, settings and offers by a `windowrule`. `test-xwindow` starts
the server that same way, and requires the `DISPLAY` it gave; with
`--everything` it runs on the merged volume. Checked with the customer's
command, headless under KVM over VNC: `xev` from the terminal shows as a
tiled window beside Chrome. Next are Y6, the clipboard, and I5b. What Y7
found:

* **Two clashes in the merged volume.** yserver's tree took libxml2 from
  trixie-security's `deb13u1`, the rustc volume from trixie's `deb13u3`;
  the pin now takes `deb13u3`, so the volume has one. And libstdc++6 of gcc
  14 ships its gdb pretty-printers where the rustc volume's gcc 16 has
  its own; the merge keeps the first volume's, beside the newer libstdc++
  it keeps anyway. libgcc_s, libatomic and libwayland were already the
  newer runtime's.
* **yserver runs through its own loader.** On a desktop whose Chrome runs
  on ferrousli, `LD_LIBRARY_PATH` names ferrousli's libraries, so the
  desktop's script unsets it and starts yserver through the volume's
  `ld-linux-x86-64.so.2 --library-path`.
* **The gate cannot read a GL screen.** QMP's `screendump` has no surface
  under `egl-headless`, so `test-xwindow --everything` runs without the 3D
  card; the customer's command ran with it.
* **Estimate against spend.** 2 points estimated, about 3 spent: the two
  clashes, then a gate shared with Y5's.

Before it: Y1 to Y5 were done, 29 of the 36 points.
`fetch-yserver.sh` pins the fork at `a2b01cf`. X top-levels show on hyprix
as windows with their titles and classes, take keys, clicks, the wheel,
the focus and their cursors from it, take the size it tiles them at, float
as dialogs where they are transients, and close when it closes them
(`test-xwindow`). Menus, drop-downs and tooltips, X's override-redirect
windows, show as hyprix's popups where X put them, with their X border
(Y5b, `test-xwindow`'s menu case). What Y5b found:

* **Nothing in hyprix.** A positioner with no constraint adjustment puts a
  popup exactly where X put it, and the popup needs no grab: an X menu
  grabs the pointer inside the server.
* **A popup shows its X border.** No window manager draws one for an
  override-redirect window, so the backend reads the border around the
  content for a popup, and still leaves it out for a top-level.
* **A dismissed popup stays dismissed** until its X window unmaps: the X
  client still thinks its menu is up, and making it again would put back
  what the person just closed.
* **Estimate against spend.** 3 points, about 3 spent. The one surprise was
  xfontsel with no layout, since X programs' app-defaults live in
  `/etc/X11`, which the image did not link from the volume.

What Y5a found:

* **The toolkit stalled a client with its own poll.** `Client::dispatch`
  read the socket only when it had no events queued, and `connect` leaves
  some. yserver's first readiness took those and left the socket unread,
  and mio's edge-triggered poll never woke again. Under sway, which sends
  a window's configure and a ping once, no X window was ever shown; hyprix's
  frame events hid it. The Steam spike found it. Fixed in the toolkit
  (Ferrix `9c84938e`), and checked on the host: the spike's own commit
  never maps xev's window under a headless sway, and with only that fix,
  it does.
* **Three yserver bugs, fixed for every backend.** A grow exposed black,
  because a redirected window's backing was seeded from a leaf the resize
  never repainted (`9053e68`). A window mapped again lost its subwindows'
  borders, because the background repaint of the map painted over them
  (same commit). And the setup thread dropped a client whose setup had not
  arrived yet when its socket came non-blocking from `accept` (`14197fb`),
  which is how Ferrix hands it on (below).
* **The kernel's `accept` handed on `O_NONBLOCK`**, where Linux does not;
  steam-y4 fixed it the same day (`18388c70`). hyprix and yserver no longer
  depend on it either: hyprix reads a `hyprctl` request as it arrives
  (`2f651899`) and yserver makes its setup socket blocking.
* **The spike's RandR fix is on `ferrix`** (`72fde5f`): the synthetic
  output kept its CRTC across rebuilds, which Chromium needs to find a
  display.
* **Estimate against spend.** Y5a was 5 of Y5's 8 points and took about
  7: the three rendering bugs and the stall were found on the way.
* **Not done.** `WM_NORMAL_HINTS` is not passed on, so a
  window with a fixed size is not floated for it as Hyprland would, and a
  tiled one is asked for a size it may refuse.

What Y4 found:

* **Two yserver bugs, fixed for every backend.** A pointer event
  redirected to a grab carried `child` None, so `xwininfo`, `xprop` and
  `xkill`, which pick a window by the child of a grabbed click on the root,
  always picked the root (`ed44c36`). Key events carried the root position
  as their window position (`e81b3a5`). Xorg sets both in
  `FixUpEventFromWindow`.
* **A Ferrix bug that drops X clients.** An accepted socket inherits the
  listener's `O_NONBLOCK` on Ferrix. yserver's listener is non-blocking, so
  a client whose setup had not arrived when yserver first read it was
  dropped, and said `unable to open display`: 3 of 13 `test-xwindow` runs.
  It was also hyprix's empty `hyprctl` request. Fixed in the kernel the
  same day: the listener's flag now decides only whether `accept` waits
  (12 of 12 runs clean after it).
* **Estimate against spend.** 5 points estimated, about 5 spent: one
  `test-xwindow` failure, the pick, which led to the first bug, and the
  second run green.
* **Not done.** Keys held when the keyboard enters a window are not
  pressed in X (the toolkit does not pass `wl_keyboard.enter`'s keys on).
  A layout hyprix changes after yserver starts is not followed. Neither
  `WM_TAKE_FOCUS` nor `_NET_ACTIVE_WINDOW` is sent on focus. Steam may want
  them, and that is found out at I5b.

What Y3 found for the slices after it:

* **A yserver bug fixed on the way.** Redirecting a window seeded its
  backing with each descendant's content but not the descendant's border,
  so xev's subwindow came out without its black ring. The fork's
  `6708199` fixes it for any COMPOSITE client, not only this backend.
* **Override-redirect windows are not shown yet.** Menus and tooltips have
  backings of their own, like every child of the root, so Y5 needs only the
  popup and its placement.
