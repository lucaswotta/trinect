<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo-dark.svg">
    <img src="docs/media/logo-light.svg" alt="trinect" height="64">
  </picture>
</p>

<p align="center">
  Your remote access that brings VNC, SSH and SFTP together in one window.<br>
  Written in Rust, for Linux and Windows.
</p>

<p align="center">
  <a href="https://github.com/lucaswotta/trinect/releases">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#usage">Usage</a> ·
  <a href="docs/how-to-use.md">How to use</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="README.md">Português</a>
</p>

<p align="center">
  <img src="docs/media/demo.gif" alt="Catalog search, opening a session and a command in the terminal" width="900">
</p>

Whoever looks after remote machines often opens three programs for the same host: a VNC viewer, an SSH terminal and an SFTP client, each with its own list, its own passwords and its own connection. In Trinect, each connection of the catalog ticks the services it uses, and the session opens the three side by side. SFTP and the terminal share one SSH connection, and VNC goes through its tunnel.

The interface is in Brazilian Portuguese and English (Settings > Appearance > Language); the screenshots show it in Portuguese. The changelog is in Portuguese.

## Features

- **Session in columns**: SFTP, remote screen and terminal of the same machine, each column can be minimized. The SFTP tree follows the terminal's `cd`. Tabs move to windows of their own by dragging them out of the bar, without reconnecting.
- **Catalog**: nested groups, tags, colors, favorites and word search. The Grid view shows the last picture of each machine and whether it is up.
- **Wall**: up to 9 live view-only VNC screens, at 0.5 to 5 frames/s. Closing the wall disconnects them all.
- **Run on several**: one command on several machines, one after the other or in parallel, with a review before and each machine's output after. `sudo`, `rm` and `reboot` ask first.
- **VNC**: RFB 3.3, 3.7 and 3.8; None, VNC, VeNCrypt with an X509 certificate and RealVNC's RSA-AES authentication; Raw, CopyRect, Hextile, ZRLE and Tight encodings; clipboard, remote cursor, view only and choice of a remote monitor.
- **SSH**: terminal with tabs and saved commands, jump host (ProxyJump) and port forwarding.
- **SFTP**: download, upload, rename, permissions and owner; open in the system's program and upload again at each save; transfers that resume from the byte where they stopped.
- **Group credentials**: connections inherit the user and password of their group.
- **Import** from `~/.ssh/config`, Remmina, mRemoteNG, PuTTY, MobaXterm and CSV. Team catalog read from a folder, a `git` repository or, read-only and with a preview of the changes, a CSV sheet, a CSV or JSON list at an HTTPS address or the output of a command.
- **Captured keyboard** on the remote screen, Alt+Tab and Super included; right Ctrl (configurable) gives it back.
- **Themes** for the app and the terminal, editable and exported as TOML.
- **Updates** from the GitHub releases, each package checked against the release's Ed25519 signature.

## Security

- Passwords stay in the system vault (Secret Service on Linux, Credential Manager on Windows), never in `catalog.toml` or on the command line.
- Host keys are accepted on first use and checked on the next connections, in a `known_hosts` of its own. That covers SSH and the RSA-AES key of a VNC server; an unknown or changed key opens a dialog before any password is sent.
- By default VNC goes through the SSH tunnel. Without the tunnel, the traffic is encrypted only with VeNCrypt X509 or RSA-AES, and the session bar tells when the connection is encrypted.

Security flaws are reported privately, as [SECURITY.md](SECURITY.md) describes. To build, test and propose changes, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Installation

Each version published in [Releases](https://github.com/lucaswotta/trinect/releases) carries:

| File | Use |
|------|-----|
| `trinect_<version>_amd64.deb` | Debian and Ubuntu: `sudo apt install ./trinect_<version>_amd64.deb` |
| `trinect-<version>-x86_64.AppImage` | Other Linux distributions: `chmod +x` and run |
| `trinect-<version>-linux-x86_64.tar.gz` | Standalone Linux binary, with the `.desktop` file and the icon |
| `trinect-<version>-windows-x86_64-setup.exe` | Windows installer, without administrator rights |
| `trinect-<version>-windows-x86_64.zip` | Portable Windows |
| `SHA256SUMS.txt` | Hash of each file: `sha256sum -c SHA256SUMS.txt --ignore-missing` |
| `SHA256SUMS.txt.sig` | Ed25519 signature of the sums, checked by the app's updater |

The Linux packages need glibc 2.35 or newer (Ubuntu 22.04, Debian 12). To keep passwords on Linux, the session needs a Secret Service (GNOME Keyring or KWallet) or the app's local vault, encrypted with a master password.

The Windows installer and executable are not signed: SmartScreen warns at the first run ("More info", then "Run anyway").

### Updating

Settings > Updates looks for new versions on GitHub (at opening, once a day, can be turned off). The AppImage is replaced and the Windows installer runs; the `.deb` is downloaded and checked, and the `apt` command installs it. By hand: the new `.deb` over the old one with `sudo apt install ./trinect_<version>_amd64.deb`, the AppImage by replacing the file, the Windows installer over the previous one, and the `.tar.gz` or `.zip` by replacing the folder. Catalog, passwords and preferences stay.

### Uninstalling

- `.deb`: `sudo apt remove trinect`.
- AppImage, `.tar.gz` and `.zip`: delete the file or the folder.
- Windows: "Trinect" in Settings > Apps > Installed apps.

The user's data stays for a reinstall: the settings folder, the cache and the secrets in the system vault under the `trinect` service (see [Where the data is](#where-the-data-is)). To erase everything, remove the folders and the secrets of the `trinect` service in Seahorse, KWalletManager or the Windows Credential Manager.

### Common problems

- **Passwords are not kept on Linux**: the session has no Secret Service. Install and start GNOME Keyring (`gnome-keyring`) or KWallet, or create the local vault in Settings > Connection > Local password vault.
- **The AppImage does not open** ("FUSE"): the distribution lacks `libfuse2`. Install it or run `./trinect-<version>-x86_64.AppImage --appimage-extract-and-run`.
- **Alt+Tab and Super do not reach the remote screen on GNOME Wayland**: accept the permission GNOME asks for at the first keyboard capture.
- **SmartScreen blocks it on Windows**: "More info", then "Run anyway"; the executable is not signed.
- **Black window or no acceleration**: the app draws with Vulkan or OpenGL; install the Mesa drivers (`mesa-vulkan-drivers`, `libgl1-mesa-dri`).

### Building

Needs Rust 1.95 or newer and, on Linux, the Wayland, X11 and OpenGL development libraries (`libwayland-dev`, `libxkbcommon-dev`, `libgl-dev` on Debian).

```bash
cargo build --release
```

The binary is in `target/release/trinect`.

## Usage

The walkthrough, from the first connection to the team catalog, is in [docs/how-to-use.md](docs/how-to-use.md). Without arguments, the app opens the catalog: groups on the left, connections on the right and the search on top, which wants each typed word in the name, host, group or tag ("north 02" finds station-02 of the North Branch group). Double click or Enter opens the connection; right click edits, duplicates, moves or deletes it. Right click on a group opens all its connections, the wall, running on several machines and the group's default credentials.

Quick connection, saving nothing:

```bash
trinect 192.0.2.5:1
trinect --ssh root 192.0.2.5
```

The address takes `host` (display 0, port 5900), `host:N` (display N, or port N when N >= 100) and `host::PORT`. With `--ssh USER` VNC goes through the SSH tunnel; passwords are asked in the window.

On the remote screen, click to send keyboard and mouse; right Ctrl gives the keyboard back (configurable: right Ctrl, F9 to F12 or Pause). When the server reports more than one monitor, the session bar gets a monitor picker.

In the SFTP column, right click on an item downloads, renames, changes permissions and owner, copies the path or deletes; a double click on a folder makes it the root, and on a file opens it in the system's program. Files dropped on the column from the file manager go to the selected folder; an item dragged from the tree to the terminal pastes its full path.

### Where the data is

| File | Content |
|------|---------|
| `catalog.toml` | Connections and groups, without passwords |
| `preferences.toml` | Language, themes, shortcuts, VNC and wall quality, reconnection, SSH paths |
| `known_hosts` | Accepted host keys, apart from the system `ssh` ones |
| `teams/<id>/` | Local copy and sync base of each team catalog |

In `~/.config/trinect` on Linux and `%APPDATA%\trinect` on Windows. The last picture of each screen, shown in the grid, is in the cache: `~/.cache/trinect/screens` on Linux and `%LOCALAPPDATA%\trinect\screens` on Windows. "Export catalog…", in the catalog's "…" menu, writes the catalog without passwords to another file. Anyone who used ShellView, the app's earlier name, has connections, passwords and themes copied at the first opening.

The log is in `~/.cache/trinect/logs` on Linux and `%LOCALAPPDATA%\trinect\logs` on Windows: `trinect.log` is the current run and `trinect.1.log` to `trinect.5.log` the five before it. A crash writes its message and backtrace there. The default level records warnings; the "Detailed connection log" option, in Settings > About > Diagnostics, or `RUST_LOG=debug trinect` records each step of the connections. The option applies from the next start, and `RUST_LOG` takes precedence over it. Settings > About > Diagnostics opens the folder.

## Layout

| Crate | Content |
|-------|---------|
| `trinect-rfb` | Asynchronous RFB client (Tokio), with no interface dependency |
| `trinect-ssh` | SSH client over `russh`: authentication, its own `known_hosts`, tunnel, shell and SFTP with a transfer queue |
| `trinect` | The `egui` application |

To test a VNC server without opening the window:

```bash
cargo run -p trinect-rfb --example probe -- 192.0.2.5:5901 PASSWORD
```

## Limitations

- Dragging from the SFTP tree to the file manager does not exist: `winit` does not start a drag out of the window. "Download" saves to the downloads folder, "Download to…" asks for the folder, and "Open folder" in the queue shows the downloaded file.
- Dropping files from the file manager on the SFTP column works on X11 and not in a Wayland session; on Wayland, use "Upload files to this folder…" or run with an empty `WAYLAND_DISPLAY` to open through XWayland.
- `chown` takes user and group numbers: SFTP version 3 carries no names.
- A file open in the local editor is no longer uploaded once the session closes; what was saved and not sent is copied to the downloads folder.
- Without a Secret Service in the session, passwords are kept only in the local vault with a master password (Settings > Connection > Local password vault); without it, the connection is tried without them.
- VeNCrypt without a certificate (TLSNone, TLSVnc, TLSPlain) is not supported.
- RealVNC's two-step RSA-AES (types 13 and 133) is not supported.
- On GNOME Wayland, capturing Alt+Tab and Super asks for permission the first time.
- The wall keeps each whole screen in memory (9 screens of 1920x1080 add up to about 75 MB): VNC sends only the parts that change, and building the next frame needs the whole previous screen.
- Automatic updates replace the AppImage and run the Windows installer; the `.deb` is downloaded and checked, and the `apt` command installs it. The `.tar.gz` and the portable `.zip` are updated from the release page.
- On X11 with IBus (`XMODIFIERS=@im=ibus`), typing very fast may swap letters or lose an accent: XIM hands the keys over out of order. Whoever uses no Asian-language IME can start the app with an empty `XMODIFIERS=`; a Wayland session does not have the problem.

The full scope is in [docs/VISAO.md](docs/VISAO.md) and the phases in [docs/ROADMAP.md](docs/ROADMAP.md), both in Portuguese.

## License

MIT or Apache-2.0, at your option.
