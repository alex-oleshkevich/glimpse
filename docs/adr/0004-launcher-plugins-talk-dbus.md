# Launcher plugins talk D-Bus

An external launcher plugin is a program whose desktop entry declares `Implements=me.aresa.Glimpse.LauncherPlugin1` and that has a `[launcher.plugins."<id>"]` table. The launcher runs it as a transient systemd user unit, and the plugin connects to the launcher over D-Bus: it calls `Register`, and the launcher calls it back at the unique name it connected from. `Query` and `Toggle` return their rows in the reply, which gives order, flow control and staleness for free and matches the trait built-in plugins implement. `Update` changes rows already listed. The systemd unit read from the caller's cgroup is the plugin's identity, and a session ends when its bus name does.

## Considered Options

- The exec-applet socket with newline-delimited JSON ([0002](0002-providers-reuse-exec-transport.md)): the launcher would frame, cap and correlate requests itself, which D-Bus method calls already do.
- `Register` with a token, a session object and a `Publish` method: replies would need their own matching to queries, and a token that survives restarts can be read by any process of the same user.
