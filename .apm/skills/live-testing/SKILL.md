---
name: live-testing
description: Live-testing glimpse in the headless QEMU VM, the only place a live test runs. Use when the user asks to live-test, exercise an applet or provider end-to-end, screenshot the panel, or check a change on a real compositor. Headless tests belong to the testing skill. just preview of a blueprint is not this.
---

# live-testing

Every live test runs in the QEMU guest under `var/vm`: its own kernel, compositor, buses, clipboard
and input, no network and no window on the host. The user's session is off limits: no nested niri or
Hyprland, no wayland-mcp `sandbox_start`, no test panel, no injected key, and no signal to any
process there. When the VM cannot run a test, report the case as not tested.

GTK widget tests run on broadway and are in the `testing` skill. Widget look without a daemon is
`just preview`, in `docs/preview.md`. When the user asks to try a build on their own session, start
that one binary by the rules in `docs/live-testing.md` and leave the driving to them.

## Harness

`var/vm` is gitignored, so it exists in the main checkout and not in a worktree. `var/vm/launcher`
is the model. Copy its three scripts to `var/vm/<feature>` and edit them:

| File | Runs on | Edit |
| --- | --- | --- |
| `build.py` | host | `repo` (the worktree under test) and the `put(...)` lines: binaries, each with its `strip` line, icons, data |
| `guest.py` | guest | `test()`: configuration, processes to start, what to drive |
| `run.py` | host | nothing: boots the VM, sends `guest.py`, saves the screenshots, stops the VM |

```bash
cd var/vm/<feature>
python3 build.py
python3 run.py 240 all
```

The first argument is the time limit in seconds; keep it below the timeout of the command that runs
it, or the VM outlives the run. The second becomes `SCENES` in `guest.py`, to run one part again. The
run passes when the last line says `passed True`.

- **Overlay every glimpse binary the test touches.** The base image holds old builds of the panel
  and the providers, and one you do not `put` is the old one.
- Build with `just` first. The overlay copies `target/debug/*` as it is.
- A program or font missing from the guest is one more `put(...)`, with any library it lacks. Leave
  the files directly in `var/vm` as they are: they are shared, and its own `run.py` opens a window on
  the host.
- One VM at a time; it takes 3.5 GB of memory.

## In the guest

`guest.py` runs after the helpers in `var/vm/checks.py`:

- `start('glimpse-panel', '--config-dir', str(cfg))` starts a program from `/usr/bin` by its bare name
  and logs to `/tmp/glimpse-panel.log`; `run(...)` returns the output and fails on a nonzero exit;
  `wait(fn, seconds)` polls until `fn` is true. `start` and `run` take `env=`.
- sway owns the outputs. Keep the lines that start it at the top of `test()`, and the `try` block at
  the end that reports the result. `driver, target = niri()` starts a niri inside it and points
  `WAYLAND_DISPLAY` and `NIRI_SOCKET` at it, so everything started later lands in niri.
- `driver` calls the guest's own wayland-mcp: `driver('type_text', text='fi')`,
  `driver('key', keys=['ctrl', 'Down'], repeat=1)`, `driver('screenshot', format='png',
  include_cursor=False)`. Printing `SHOT <name> <data>` saves `shots/<name>.png`.
- Start `glimpse-compositor-niri` before a panel or anything else that reads compositor state.
- The guest's buses activate nothing, so start each provider the test needs.

A panel test writes `cfg / 'panel.toml'` with **one** `[[panels]]` and only the applet under test. Set
`center = []` and `right = []`: a zone left out keeps its default applets.

```toml
[[panels]]
size = 40
position = "bottom"
left = ["<applet>"]
center = []
right = []
```

Two processes of one binary need distinct application ids (`GLIMPSE_PANEL_APP_ID`,
`GLIMPSE_NOTIFICATIONS_APP_ID`). With one id the second hands off to the first and exits 0, before
it asks for its bus name, so the pair proves nothing about who owns the name.

## Gamma

The guest's sway offers `zwlr_gamma_control_manager_v1` and the niri inside it does not. Start
`glimpse-sunset` before `niri()` to test applying a temperature, and after it to test the permanent
failure (exit 4). A second one on its own bus
(`env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=bus())`) tests contention: it reports
`another gamma client holds the outputs` and takes over on its next tick once the first releases.
Stop it with `SIGTERM`, which resets the ramp; `SIGKILL` leaves the last one applied.

## Look

Read every screenshot and compare it with the acceptance criteria. A tester that cannot read images
says so and checks pixels with `magick <shot> txt:`. Assert in `guest.py` what has a value: the
clipboard, a bus property, a process still running.

The report names what the VM cannot show: frame times and GPU load (it renders in software),
Hyprland (not in the image), anything online, and real hardware.

## Stop

`run.py` stops its VM. `pgrep -af "qemu-system-x86_64 -name Glimpse"` shows nothing; if one is left,
`SIGTERM` the pid that `run.py` printed. Delete `overlay.cpio` and the screenshots when the report
is done.
