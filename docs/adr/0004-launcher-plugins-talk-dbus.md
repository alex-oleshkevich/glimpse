# Launcher plugins talk D-Bus

An external launcher plugin is a program whose desktop entry declares `Implements=me.aresa.Glimpse.LauncherPlugin1` and that has a `[launcher.plugins."<id>"]` table. Its desktop id is also its bus name, and its package installs a D-Bus service file for that name, so the bus starts the plugin on the first call and again after a crash, as it does for GNOME search providers. `Query` and `Toggle` return their rows in the reply, which gives order, flow control and staleness for free and matches the trait built-in plugins implement. The `RowsChanged` signal changes rows already listed, and the bus delivers it only from the owner of the name. The launcher supervises nothing: no memory cap, no restart delay, no kill for a plugin that floods it, and a plugin that is disabled keeps running until it exits on its own. It also does not check which process owns the name. A process of the same user could take it first, but such a process could as well enable a plugin of its own in `config.toml`, and a sandboxed app can only own the names its sandbox allows.

## Considered Options

- The exec-applet socket with newline-delimited JSON ([0002](0002-providers-reuse-exec-transport.md)): the launcher would frame, cap and correlate requests itself, which D-Bus method calls already do.
- A transient systemd user unit for each plugin, started by the launcher, with the caller's cgroup as its identity: a plugin installs one file fewer and gets a memory cap, a restart delay and a flood limit, but the launcher has to own units, sessions, restarts and a registration step.
- `Register` with a token, a session object and a `Publish` method: replies would need their own matching to queries, and a token that survives restarts can be read by any process of the same user.
