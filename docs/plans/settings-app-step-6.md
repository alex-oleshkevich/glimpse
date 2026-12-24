# Step 6: Wi-Fi and Network (bead glimpse-wwzdw.7), approved 2026-12-24

## Header

- **Goal:** the Wi-Fi and Network pages work on the real system. Wi-Fi: pick an adapter, join, edit, share and forget networks,
  run a hotspot, airplane mode. Network: every Ethernet adapter, VPN connections with WireGuard by form or file, the proxy.
- **Architecture:** the network service follows one wireless adapter, like the Bluetooth service since step 5. Each page runs a
  service of its own. An edit reads the connection fresh, writes only the fields the user changed, and sends no password.
- **Delivered as two pull requests:** 6A Wi-Fi with everything both pages share, then 6B Network. Each is tested and reviewed
  on its own.
- **Closest existing pattern:** `pages/bluetooth.rs` and `services/bluetooth/source.rs` (step 5).
- **Reference class:** step 5 (Bluetooth: 15 plan findings, 6 defects found live, 3 in review) and step 2 (3 defects found live).
  This is the largest service change of the series; expect the surprises in what NetworkManager does with settings sent back.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- change what the panel shows or does, apart from traps 6, 8 and 9;
- ask for Wi-Fi passwords here: they belong to `glimpse-agents`;
- start the service, a scan or a bus connection before a page is first shown; the list of radios is no bus and is read at the start;
- add a crate other than `qrcode`, or a config key;
- touch the user's own network: live tests run in the VM on simulated radios.

## Files (only these)

| Part | Action | File | Change |
|---|---|---|---|
| A | Modify | `crates/glimpse-dbus/src/clients/network_manager.rs`, its tests | new properties, `GetSecrets`, `Reapply` |
| A | Modify | `crates/glimpse-services/src/services/network/{mod,call,failure,source}.rs`, their tests; `services/mod.rs`; `README.md` | followed adapter, edits, hotspot, one signal stream, failure texts |
| A | Create | `crates/glimpse-services/src/services/network/{options.rs,options/tests.rs}` | reading and writing the settings of a connection |
| A | Modify | `crates/glimpse-panel/src/applets/network/{render,indicator}.rs`, tests | uses the moved failure texts, one line in `indicator.rs:95` |
| A | Create | `crates/glimpse-settings/src/{rfkill,qr}.rs`, `blueprints/wifi_share.blp`, tests | airplane mode, QR code |
| A | Modify | `crates/glimpse-settings/src/{ip,cli,app}.rs`, `pages/{wifi,mod,bluetooth}.rs`, `blueprints/{wifi,wifi_hotspot}.blp`, `Cargo.toml`, `README.md`, tests | live page; Unblock on the Bluetooth page |
| A | Rename | `blueprints/bluetooth_forget.blp` to `blueprints/remove.blp` | one question for devices, networks and VPNs |
| B | Create | `crates/glimpse-services/src/services/network/{wireguard.rs,wireguard/tests.rs}` | WireGuard files and settings |
| B | Modify | `network_manager.rs`, `services/mod.rs`, `services/network/{mod,call}.rs`, tests | `AddConnection2`, wired details, VPN edits, tunnels of other programs |
| B | Modify | `crates/glimpse-settings/src/pages/{network,mod}.rs`, `blueprints/{network,vpn}.blp`, `README.md`, tests | live page |
| both | Modify | `PKGBUILD` (`dnsmasq`, `nm-connection-editor` as optional), `justfile:115` (A) | what the pages can use; `--adapters` goes |
| both | Modify | `Cargo.toml`, `Cargo.lock` (A), `po/glimpse.pot`, `scripts/wifi-fake-adapters.sh` (new, A), its entry in the testing skill | |

**Do not modify:** `glimpse-agents`, `glimpse-widgets`, `glimpse-config`.

## New

```rust
// crates/glimpse-services/src/services/network/mod.rs
pub struct Adapter { pub id: NetworkId, pub interface: String, pub usb: bool, pub hotspot: bool }   // hotspot: the card can do it
pub struct Hotspot { pub profile: NetworkId, pub name: String, pub active: bool }                    // also while it is off
pub struct Share { pub ssid: String, pub password: Option<String>, pub hidden: bool }                // Debug hides the password
pub enum Change { Autoconnect(bool), Metered(bool), Addresses { from: Options, to: Options } }

impl NetworkHandle {                                                                                 // A
    pub async fn follow(&self, id: NetworkId) -> Result<(), NetworkError>;
    pub async fn options(&self, id: NetworkId) -> Result<Options, NetworkError>;
    pub async fn edit(&self, id: NetworkId, change: Change) -> Result<(), NetworkError>;
    pub async fn share(&self, id: NetworkId) -> Result<Share, NetworkError>;
    pub async fn start_hotspot(&self, name: String, password: String) -> Result<(), NetworkError>;
    pub async fn tunnel(&self, id: NetworkId) -> Result<Tunnel, NetworkError>;                       // B
    pub async fn save_tunnel(&self, id: Option<NetworkId>, tunnel: Tunnel) -> Result<(), NetworkError>;
}
// failure.rs: Action::Edit, Action::Hotspot, impl Failure { pub fn text(self) -> String }

// crates/glimpse-services/src/services/network/options.rs (A)
pub enum Method { Automatic, Manual, Off, Other }          // Other: set by another program, shown and left alone
pub enum Mac { Default, Permanent, Random, Stable, Other }   // Default: nothing is set, NetworkManager decides
pub struct Options { pub autoconnect: bool, pub metered: Option<bool>, pub ipv4: Method,
    pub address: Option<(Ipv4Addr, u8)>, pub gateway: Option<Ipv4Addr>, pub auto_dns: bool, pub dns: Vec<IpAddr>,
    pub ipv6: Method, pub mac: Mac }
pub fn read(settings: &nm::Settings) -> Options;
pub fn write(settings: &mut nm::Settings, from: &Options, to: &Options);   // touches only what differs between the two

// crates/glimpse-services/src/services/network/wireguard.rs (B)
pub struct Tunnel { pub name: String, pub addresses: Vec<(IpAddr, u8)>, pub private_key: String, pub dns: Vec<IpAddr>,
    pub search: Vec<String>, pub mtu: u32, pub listen_port: u32, pub fwmark: u32, pub peers: Vec<Peer> }   // Debug hides keys
pub struct Peer { pub public_key: String, pub preshared_key: Option<String>, pub endpoint: String,
    pub allowed: Vec<String>, pub keepalive: u32 }                                                        // Debug hides keys
pub enum Refusal { TooLarge, RunsCommands, Unknown(String), Incomplete, NotWireguard }
pub fn parse(name: &str, text: &str) -> Result<Tunnel, Refusal>;

// crates/glimpse-settings/src/rfkill.rs (A)
pub struct Radios { pub wifi: bool, pub kinds: usize, pub off: bool, pub bluetooth: bool }
    // wifi: there is a card, also when the list cannot be read; off: every radio; bluetooth: blocked, and only by software
pub enum Kind { All, Bluetooth }
pub fn radios() -> watch::Receiver<Radios>;                    // one reader for the app, started by the first call
pub async fn block(kind: Kind, blocked: bool) -> std::io::Result<()>;

// crates/glimpse-settings/src/app.rs (A)
Input::Radios(Radios)                                          // shows or hides the Wi-Fi page

// crates/glimpse-settings/src/qr.rs (A)
pub fn network(ssid: &str, password: Option<&str>, hidden: bool) -> String;   // "WIFI:T:WPA;S:...;P:...;;"
pub fn picture(text: &str) -> Option<gdk::Texture>;                            // black on white, also in dark mode

// crates/glimpse-settings/src/pages/mod.rs (A)
fn ask(view: &impl IsA<gtk4::Widget>, heading: &str, body: &str, accept: &str, accepted: impl Fn() + 'static);
```

**New crate, approved:** `qrcode` 0.15.0 (released 2026-11-19, MIT or Apache-2.0) with `default-features = false`, which has no
dependencies. Only `glimpse-settings` uses it.

**Config, existing, owner `glimpse-config`, unchanged:** `[network] hide-unnamed` (default true) applies to the page.
`scan-timeout` (default 30) stays the panel's: the page scans as long as it is open. **No new key.**

## Changed

```rust
// crates/glimpse-services/src/services/network/mod.rs
pub struct NetworkState { /* plus */ adapters: Vec<Adapter>, adapter: Option<NetworkId>, hotspot: Option<Hotspot>,
                          sign_in: Option<String>, tunnels: Vec<String> }     // `networks` are those of the followed adapter
pub struct Saved { /* plus */ security: nm::Security, failure: Option<Failure> }
pub struct Wired { /* plus */ usb: bool, mac: Option<String>, profile: Option<NetworkId> }
pub struct Vpn { /* plus */ uuid: Option<String>, external: bool }
enum Command { /* plus */ Follow, Options, Edit, Share, StartHotspot, Tunnel, SaveTunnel; /* minus */ SetAutoconnect }
// `NetworkHandle::set_autoconnect` stays and sends `Edit` with `Change::Autoconnect`

// crates/glimpse-settings
pages/wifi.rs, pages/network.rs:  type Init = Rc<Bindings>;                   // `--sample` shows two adapters, as in step 5
ip.rs:                            impl Ip { pub fn show(&self, options: &Options); pub fn read(&self) -> Options }
cli.rs:                           `--adapters` goes, nothing uses it any more
```

**Removed from the service:** `Watch::{Properties,ActiveStates,DeviceStates,ProfileUpdates}` and their sources; `Watch::Objects` carries
every signal (trap 8); `call::set_autoconnect`; failures kept by network name, now by profile (trap 16). **From the panel:** `wording`.

Pinned old behavior: `tests/service.rs` `commands_go_through_the_adapter_that_is_carrying_the_connection` stays true while nothing is
followed. `tests/profiles.rs` tests `SetAutoconnect` and moves to `Edit`. `tests/service.rs:217-232` and
`source/tests.rs` name the removed watches and rule; the builders of `Wired`, `Vpn` and `Saved` in the panel's `indicator/tests.rs` and
`render/tests.rs` get the new fields; `a_failure_is_filed_under_the_name_...` files it under the profile. `app.rs`: `joining_a_network_drops_...`,
`the_adapter_choice_...`, `a_network_opens_in_a_dialog_...` and `editing_a_wireguard_vpn_...` run on the new sample;
`only_finished_pages_are_listed_and_searched` gets Wi-Fi (A) and Network (B), and sends `Input::Radios` itself, or it would depend on the
computer it runs on.

**The pages, against the approved preview:**

| Part | Change | Why |
|---|---|---|
| Adapter | "Wi-Fi (wlan0)", "USB Wi-Fi (wlan1)" | NetworkManager has no product names |
| Wi-Fi without a card | the page goes | nothing on it would work |
| Airplane Mode | shown with Wi-Fi and Bluetooth; with one kind of radio it goes | it would only repeat the Wi-Fi switch |
| Forget Network, Remove VPN | ask first, no Undo | the password or key is gone; the same as Forget Device |
| Wi-Fi in airplane mode | its switch stays usable; switching it on ends airplane mode, Bluetooth stays off | Wi-Fi on a plane; otherwise blocked Bluetooth would lock it |
| Bluetooth page, blocked by software | its banner gains Unblock | the way back after the row above; left out of step 5 for this step |
| MAC Address | gains Default | nothing is set on a new network, and it must not claim "Permanent" |
| Hotspot | Band goes; name and password are kept for the next time | NetworkManager picks the band; GNOME does the same |
| Hotspot, when on | a Share row with its QR code | a hotspot is what one shares most |
| Hotspot without `dnsmasq`, or on a card that cannot do it | row insensitive, says why | NetworkManager only writes it to its log |
| Public Wi-Fi with a sign-in page | banner "This network needs you to sign in", button Sign In | was planned without a place |
| IPv6 | Automatic and Off; Manual goes | it never had address fields |
| Settings made by another program | shown as "Custom" and left alone | this page must not simplify them |
| Work and school networks | not saved: insensitive, "Can't be set up here"; saved: work as usual | 802.1X is out of this step |
| A wired adapter's dialog | gains Connect / Disconnect | the preview had no way to do it |
| Imported or new VPN | stays off until it is switched on | `nmcli` connects it at once and at every login |
| VPNs of other types | Edit opens the connection editor, if it is installed | decision 2 of the main plan |
| Managed by Other Apps | lists tunnels only; the row goes when there are none | Docker bridges are noise |

## Acceptance criteria

**6A, Wi-Fi**

| # | Given / when | Then |
|---|---|---|
| 1 | two adapters; the second is picked | picker with both; its own networks; a network clicked there connects on it, and the first stays connected |
| 2 | one adapter; a second is plugged in or removed | no picker; it appears and goes; if the picked one goes, the page follows the other |
| 3 | no Wi-Fi card; one is plugged in; it is pulled out while the page is open | the page is not in the sidebar, in Search or reachable from the command line; it appears; the first page opens |
| 4 | NetworkManager is stopped, or leaves the card to another program | banner "NetworkManager isn't running", or "NetworkManager doesn't manage this adapter"; rows insensitive, both recover |
| 5 | a hardware switch blocks Wi-Fi | banner "Wi-Fi is off by a switch on this computer", switch insensitive |
| 6 | a network that is up on the first adapter is clicked on the second | it moves there; the first adapter disconnects |
| 7 | a profile bound to another adapter | is not offered as saved on this one |
| 8 | a new secured network is clicked | spinner; the prompt of `glimpse-agents`; "Connected" |
| 9 | the password is wrong, or the network is gone | its row shows `Failure::text` until the next try, for example "The password was not accepted." |
| 10 | networks come and go, strengths change, a network moves to another of its access points | no row moves, an open dialog stays; a new one is added at the end; the connected one is first when the page opens |
| 11 | DNS is changed and applied on a connected network | the device uses it without a disconnect; after a reconnect the saved password still works |
| 12 | address, netmask and gateway are set | `address-data` and the device have them; Automatic brings the old way back |
| 13 | MAC Address is set to Random | the network reconnects, the adapter's address differs from its permanent one |
| 14 | an invalid address, netmask, gateway or server | marked, Apply insensitive |
| 15 | Metered is switched, or another program changes the address, while a DNS server is typed; Apply | both changes are there, and the typed text was not touched |
| 16 | a connection with a second address, routes or a link-local method | those stay after an edit of something else; the method shows "Custom" |
| 17 | Connect Automatically, Metered | written at once; the device reports metered without a disconnect |
| 18 | Forget Network | asks; Cancel changes nothing; Forget deletes the profile and closes the dialog |
| 19 | Hidden Network | connects with the name typed; if it is not there, a toast after about 25 s, and its row under Saved Networks says why |
| 20 | Share, on a saved network with a password, an open one, and one named `a;b"c\` | the QR code decodes to exactly the network and its password |
| 21 | Share where the password cannot be read; a work network | no code, "The password can't be read"; no Share row, also when it is out of range |
| 22 | Hotspot is turned on with a name and 8 characters or more; less | another device joins with them; Turn On insensitive |
| 23 | it is on, turned off, and turned on again; Wi-Fi is switched off and on; a network has the hotspot's name | banner "Hotspot ... is on"; Wi-Fi reconnects; name and password are filled in; it never starts by itself or by a click on that network |
| 24 | `dnsmasq` is missing | row insensitive: "Needs the dnsmasq package" |
| 25 | Airplane Mode on, then off | every radio is off, list hidden; afterwards Wi-Fi is on only if it was on before |
| 26 | Wi-Fi is switched on in airplane mode; then Unblock on the Bluetooth page | only Wi-Fi comes back, the row goes off; Bluetooth comes back; no button for a hardware switch |
| 27 | airplane mode is switched by a key while the page is open; no right to `/dev/rfkill` | the row follows; toast "Could not switch airplane mode" |
| 28 | the page is left | no scan is asked for; the service ends its scan |
| 29 | unit `options` | without a change, `x` stays as it was, minus the old keys; each field alone changes only its own keys |
| 30 | unit: signals | one stream; other senders are ignored; a gap reads everything again |
| 31 | `--sample` | two adapters, as in the approved preview, with the changes above |

**6B, Network**

| # | Given / when | Then |
|---|---|---|
| 32 | Ethernet with and without a cable, veth and bridges present | one row for each real adapter, "Cable unplugged" or speed and address; no veth, no bridge |
| 33 | an adapter without a cable; without any profile | its newest profile that fits is edited; only status and hardware address are shown |
| 34 | the adapter only has the profile NetworkManager made up; DNS is changed; restart | the change is still there |
| 35 | Disconnect, Connect on a wired adapter | works; the row follows |
| 36 | a WireGuard file with DNS, two addresses, MTU and a keepalive is imported | the same settings as from `nmcli con import`, except that it does not connect by itself |
| 37 | a file with `PostUp`, `PreUp`, `PostDown` or `PreDown` | "This file runs commands, so it can't be imported."; nothing is added or run |
| 38 | a file over 64 KiB, an unknown key, no private key, a picture | refused with a reason that names the key but no value |
| 39 | the log at `trace` after an import and an edit | holds no key |
| 40 | a VPN is added by the form; its private key is changed | it connects; the preshared key it had is still there |
| 41 | a tunnel with two peers, an OpenVPN connection | Edit opens `nm-connection-editor --edit=<uuid>`; without that program there is no Edit |
| 42 | a VPN is switched on and off; it fails | spinner, on, off; its row says why until the next try |
| 43 | Remove | asks, then deletes |
| 44 | tunnels made by other programs (`tun`, WireGuard) | listed under Managed by Other Apps, not under VPN |
| 45 | Proxy: Off, Automatic with an address, Manual with `host:port` | the keys of `org.gnome.system.proxy` have them; an invalid port is marked and not written |
| 46 | the proxy is changed elsewhere; the schema is missing | the row follows; the row goes |
| 47 | each part | `just verify` and all window tests pass |

## Traps

1. **The old form of a setting wins.** `GetSettings` returns `addresses`, `routes` and `dns` beside `address-data`, `route-data` and
   `dns-data`, and an update that still has the old ones is accepted and ignored -> remove them from `ipv4` and `ipv6` first.
2. **Send all secrets or none.** None keeps all of them; only a new private key deletes the preshared keys -> Wi-Fi and wired edits
   send none; `save_tunnel` reads the secrets, changes them and sends every one.
3. **A wired profile that NetworkManager made up exists only in memory**, and `Update2` with flags 0 (`call.rs:184`) leaves it there ->
   flag 0x1, to disk.
4. **`cloned-mac-address` is bytes** -> `assigned-mac-address`, a text: `permanent`, `random`, `stable`.
5. **`Reapply` refuses a new MAC address** (`IncompatibleConnection`) -> activate the connection again on the same device.
6. **A profile runs on one adapter**, and one with an `interface-name` is refused elsewhere -> `profile_matching` (`mod.rs:1232`) and
   `known` skip profiles bound to another interface, in the panel too, where a click on one only failed. AC 6 is what NetworkManager does.
7. **The adapter is chosen in one place** (`wireless_device`, `mod.rs:1041`), which prefers the connected one -> it returns the
   followed one first. `ConnectProfile` (`:1376`) and `ConnectHidden` (`:1358`) use it already.
8. **Signals of different kinds come through six queues** (`source.rs:117-186`), and any program can fake them, because the name is
   not checked -> one stream matched by the unique name of the owner, like `bluetooth/source.rs:30`; a gap is the existing `OwnerMissed`. The panel gets
   this too.
9. **A saved hotspot is a Wi-Fi profile**: it would be listed as known, and a click on a network of the same name would start it, in the
   panel too -> `known` and `profile_matching` skip mode `ap`. It is saved with `autoconnect: false`, or it starts at login.
10. **"Managed" does not mean "ours".** Bridges, tunnels and WireGuard interfaces of other programs are managed and connected here ->
    the flag external (0x8) of `Settings.Connection.Flags`. The panel keeps showing them under VPN.
11. **NetworkManager remembers the Wi-Fi switch by itself** while the radios are blocked -> airplane mode only writes
    `CHANGE_ALL` to `/dev/rfkill`, and stores nothing.
12. **With only Wi-Fi, switching it off looks like airplane mode** -> count the kinds of radio; fewer than two, no row.
13. **`/dev/rfkill` blocks a reader** -> `AsyncFd`; events are 8 or 9 bytes, so read into a larger buffer and use the first 8.
14. **`org.freedesktop.NetworkManager.checkpoint-rollback` asks for a password** -> no automatic undo of a wrong address; see decision 4.
15. **One scan request is one scan** -> while the page is shown it asks again every 15 s; a refusal for asking too often is routine
    (`failure.rs`).
16. **Failures are kept by network name**, so a hidden network and a VPN have no place for theirs -> keep them by profile, found through
    the active connection of the device. The device says why (53 for a hidden network, 7 for a missing key); the connection only says 3.
17. **An SSID is bytes** -> share only what is valid UTF-8; escape `\`, `;`, `,`, `:` and `"`.
18. **An interface name has at most 15 characters** and WireGuard needs a free one -> cut the file name, add a number.
19. **`GetSecrets` can wait for an agent** -> `share` and `tunnel` go through `ctx.spawn_detached`, like every call.
20. **One network has several access points**, and its id changes when the strongest one does (`strongest`) -> keep the order and the open
    dialog by SSID, and use the id only for networks without a name.
21. **An SSH shell in the VM has no rights over the network** -> start the app with `systemd-run --user`.

## Assumptions

| # | Assumption | Result, checked in the VM with NetworkManager 1.58.1 on 2026-12-24 |
|---|---|---|
| 1 | two adapters can be tested without hardware | yes: `mac80211_hwsim`, access points from `wpa_supplicant` |
| 2 | an edit without secrets keeps them | yes, Wi-Fi and WireGuard |
| 3 | addresses, DNS, IPv6 and metered apply without a disconnect | yes, `Reapply` |
| 4 | a saved hotspot does not start by itself, and can be renamed without its password | yes |
| 5 | none of this asks for a password in a desktop session | yes, also on the user's laptop; only rollback does |
| 6 | a hotspot works on the second adapter | yes, 10.42.0.1/24, with `dnsmasq` |
| 7 | the user may write `/dev/rfkill` | yes, in the VM and on the laptop |
| 8 | other programs' tunnels can be told apart | yes, flags 15 against 0 to 3 |
| 9 | a sign-in page is noticed | yes: `Connectivity` 2; also for each device, as `Ip4Connectivity` |
| 10 | a phone reads the QR code | **open:** AC 20 decodes it by program, manual step 2 uses a phone. If false: stop and report |

## Reusability

| Need | Reused |
|---|---|
| running a service for a page, waiting commands | `on_first_map`, `follow`, `Latest` (`live.rs`), `attempt` (`pages/mod.rs`) |
| one ordered stream by unique name | `services/bluetooth/source.rs:30` |
| rows that keep their place | `arrange` (`pages/bluetooth.rs:222`), moved to `pages/mod.rs`, for any kind of key |
| picker, dialog filled before it opens, marked fields | `offer`, `open_filled`, `require` (`pages/mod.rs`), `ip.rs` |
| rows, dialogs, read-only values | `Item`, `List`, `SettingsDialog`, `DialogRow`, `PropertyRow` |
| desktop settings | `gio::Settings` as in `pages/sound.rs:96` |
| watching a device file, telling several pages | `tokio` `AsyncFd` and `live::each` |
| names from outside | `decode_ssid`, `optional_clean`, `glimpse_utils::clean` |

New code: reading and writing connection settings, because NetworkManager's library for it is C; the WireGuard file, which D-Bus
cannot import; the QR code, which nothing in the workspace draws.

## Security

- **Untrusted input:** network names (capped, cleaned, never markup) and WireGuard files (64 KiB, fixed list of keys, nothing in them
  is run, refusals name a key but never a value).
- **Keys and passwords** are held only while a dialog is open, never logged, and `Debug` hides them. Share shows a password to whoever
  sits at the unlocked computer, as GNOME Settings does.
- **Signals** are believed only from NetworkManager itself (trap 8). `glimpse-8v5tw` stays open for battery and removable drives.
- **Sign In** opens the address NetworkManager checks with, in the browser, only when the button is pressed.
- **Privileges:** none beyond the desktop session's. polkit decides; `/dev/rfkill` is open to the active user by systemd's rule.

## Performance

- **Idle:** nothing runs until a page is opened; both pages end their service with the window.
- **While Wi-Fi is open:** a scan every 15 s, as in GNOME Settings, and one blocked read on `/dev/rfkill` without a thread.
- **The panel** goes from six match rules for signals to one. Signals its filter does not want are dropped before a rebuild, as today.

## Verification, for each part

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify` | console | clean, zero warnings |
| 2 | gating | all window tests, one process each, off-screen | console | all pass |
| 3 | gating | mutations: keep the old keys (trap 1), send one secret (trap 2), flags 0 (trap 3) | bead notes | one test fails for each |
| 4 | gating | hidden: QEMU, every AC of the part, with NetworkManager's own values read after each | bead notes | results match |
| 5 | gating | hidden: the panel's network popover in the same VM, old and new build | bead notes | same rows |
| 6 | gating | hidden: the Arch package in QEMU, joining through the real prompt | bead notes | works |
| 7 | evidence | light, dark and 360 px renders | one sheet | shown to the user |
| 8 | gating | an independent review of the finished diff | bead notes | every finding fixed or answered |

## Workers

| Slice | Owns | ACs | After |
|---|---|---|---|
| A1. Service | `glimpse-dbus`, `glimpse-services`, the panel's `render.rs` and `indicator.rs:95` | 7, 29, 30 | |
| A2. Page | `glimpse-settings` without `pages/network.rs` | 1 to 6, 8 to 28, 31 | A1 |
| B1. Service | `glimpse-dbus`, `glimpse-services` network | 36 to 39 (parsing and settings) | A2 |
| B2. Page | `pages/network.rs` and its blueprints | 32 to 35, 40 to 46 | B1 |

**Orchestrator:** all commands, `scripts/wifi-fake-adapters.sh`, READMEs, `po`, AC 47, Verification 1 to 8. **Contract between slices:**
the signatures under New and Changed.

## Manual list

1. Do: open Wi-Fi on your laptop. Expect: no adapter picker, your network first and connected. Fails if: Docker bridges show up.
2. Do: Share, and scan the code with a phone. Expect: the phone joins. Fails if: it asks for a password.
3. Do: turn Airplane Mode on and off. Expect: Wi-Fi and Bluetooth go and come back, headphones too. Fails if: one stays off.
4. Do: open Network with the dock plugged in and pulled out. Expect: its row appears and goes. Fails if: it stays.
5. Do: import a WireGuard file you really use, and switch it on. Expect: it connects. Fails if: it only works from `nmcli`.

## Not in this step

- work and school networks (802.1X), mobile broadband; WEP networks that are not saved yet;
- undoing a wrong address by itself; manual IPv6; routes;
- airplane mode and several adapters in the panel;
- editing tunnels with several peers; adding OpenVPN connections.

## Decisions

1. **Approved:** the pages' changes against the preview, listed under Changed.
2. **Approved:** the crate `qrcode`. Without it, Share shows only the password.
3. **Approved:** two pull requests. The Network page depends on the edits and the service of the Wi-Fi page, so they cannot go in
   parallel, and one diff would be too large to review.
4. **Approved:** a wrong address is not undone automatically. NetworkManager can do it, but asks for a password each time (trap 14).
   GNOME Settings does not undo it either.
5. **Decided by the user:** without a Wi-Fi card the page goes, as section 6 of the main plan says. The kernel's list of radios tells,
   which airplane mode reads anyway. Bluetooth stays listed.
6. Airplane mode lives in the settings app, not in a service: only its pages use it.
7. The panel keeps its first adapter; only traps 6, 8 and 9 reach it.
8. Apply sends the fields the user changed, on top of what is saved now. If two programs change the same field, the last one wins.
9. A hidden network that was not found stays under Saved Networks, as NetworkManager keeps it, and can be forgotten there.
10. **Reviewed** on 2026-12-24 by an independent agent, because Neon's quota is used up: 11 findings and 3 simplifications, all taken.
    Three were solved differently: Apply works field by field instead of reading the version again; the Wi-Fi switch in airplane mode
    needed Unblock on the Bluetooth page; the hidden network's reason was measured first. All line numbers were checked against
    `b238da65`.

## Deviations

**6A**

- `Hotspot { profile, name, device, failure }`: `device` replaces `active`, because the list is hidden only on the adapter that runs the
  hotspot; `failure` says under the row why it did not start.
- `Change::Addresses` is written field by field on what is saved at that moment, without the version number NetworkManager offers.
- `glimpse_dbus::signals_of` is the ordered stream; Bluetooth and network share it. `glimpse-8v5tw` can use it.
- AC 6 holds for a profile that belongs to no adapter. NetworkManager ties a new one to the adapter it was made on, so on the other
  adapter the network asks for its password again, and both stay connected. GNOME Settings behaves the same.
- A row now also keeps its spinner while the password is asked for again, in the panel too: NetworkManager drops the access point then.
- A hidden network has a row with a spinner while it connects. Trying it again uses the saved profile, or each try would add one.
- The first scan has a spinner for 10 s, later ones have none.
- With two adapters and none picked, the one shown first stays until it is gone. NetworkManager's choice moves with every disconnect.
- AC 14 also marks a DNS server whose family is Off or Custom. NetworkManager drops it or refuses the whole change.
- `nm-connection-editor` goes to the optional packages with 6B, which is the part that opens it.
- A password prompt that stays after NetworkManager gave up is a fault of `glimpse-agents` and filed on its own.
