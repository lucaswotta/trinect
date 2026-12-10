# How to use Trinect

A walkthrough for the first time the app opens. The pictures show demonstration machines at 192.0.2.x, addresses reserved for documentation, with the interface in Portuguese; Settings > Appearance > Language switches it to English. In Portuguese: [como-usar.md](como-usar.md).

## 1. The first connection and the first group

The catalog starts empty. "New connection" (`Ctrl+N`) opens the form:

<p align="center"><img src="media/form-conexao.png" alt="The form of a connection" width="600"></p>

- **Name** and **Host**: the name is shown in the catalog; left blank, the host is used.
- **Group**: pick one or create it with "New group" (the `+` of the sidebar). Groups nest ("Production / Web"), and dragging a connection onto a group of the sidebar moves it.
- **Services of this machine**: tick only what the machine has. Each service becomes a column of the session. SFTP and the terminal share one SSH connection.
- **SSH and SFTP**: user, port and authentication (password, key or SSH agent), jump host and port forwards.
- **VNC**: port, password and "Tunnel" (VNC goes through the SSH connection), on by default.
- "Test connection" checks the ports before saving.

Passwords stay in the system vault (Secret Service on Linux, Credential Manager on Windows), never in `catalog.toml`.

### Group credentials

When several machines share a login, right click the group and pick "Group default credentials…": user, password or key, VNC password, jump host and forwards. Connections with "Use the group credentials" inherit them, in subgroups too, and each one can override what it needs.

## 2. The session

Double click or `Enter` on a connection opens the session in a tab. The columns sit side by side (SFTP, VNC and SSH); in a narrow window they stack.

- Each column minimizes with the `–` of its title, and the dividers change its width. "Pin the layout of this connection", in the layout button of the session bar, keeps the arrangement for next time.
- **Captured keyboard**: a click on the remote screen sends keyboard and mouse to it, Alt+Tab and Super included. Right Ctrl gives the keyboard back (Settings > Keyboard: right Ctrl, F9 to F12 or Pause).
- **View only**: the eye icon of the VNC column lets you look without touching. "Open in View only", in the group menu, applies to every connection of the group.
- `Ctrl+Shift+T` opens another connection in a new tab; `Ctrl+1` to `Ctrl+9` switch tabs; `F6` moves the focus to the next column.

### Tabs in windows of their own

To see two machines side by side, or keep a screen on another monitor, hold the tab and drag it out of the bar: the session opens in a window of its own where it is let go, without reconnecting. The tab menu ("Move to a new window") and `Ctrl+Shift+N` do the same.

<p align="center"><img src="media/janela-separada.png" alt="A session in a window of its own beside the catalog" width="900"></p>

- Dragging a tab onto another window's bar joins them; dragging it back onto the main bar returns it where it is let go. `Esc` cancels the drag.
- A double click on the tab of a session window, or "Back to the main window" in its menu, also brings it back.
- Each connection remembers the place and size of its window; when that monitor is gone, the window opens on the main screen.
- On Wayland the compositor places the windows, and a tab comes back from another window by double click or by its menu.

### Files over VNC

With UltraVNC and TightVNC 2 servers, the VNC column sends and receives files without SSH.

- **Send**: drag files from the file manager onto the remote screen, copy them and paste with `Ctrl+V` while the screen has focus, or use "Send files…" in the files panel. They go to the folder the panel shows: at first the user's Desktop on UltraVNC and the public Desktop (`C:\Users\Public\Desktop`) on TightVNC, which runs as a service. A file of the same name is not replaced: the new one gets `(2)`.
- **Download**: the folder icon in the VNC column bar opens the panel with the folders of the remote computer; a click on a file writes it to the downloads folder. The panel shows the progress, and "Cancel" stops without leaving half a file.
- Files only: folders go through SFTP. A transfer cut by a dropped connection does not resume.
- TigerVNC, RealVNC, x11vnc and the macOS VNC have no file transfer in an open protocol; dropping a file on their screen says so and points to SFTP. UltraVNC refuses when transfer is off in its options or when the session logged in with the view-only password.
- With UltraVNC running as a service, a transfer while the station is locked or nobody is logged in makes the server close the connection, and Trinect reconnects. So the permission is asked only on the first file action, and connecting to a locked station is not affected.
- Dropping on the VNC screen relies on Windows telling where the file landed. On Linux, use "Send files…" in the panel.
- The `files` format of the RFB extended clipboard is not used: no known server implements it.

## 3. SFTP

- **Upload**: drag files from the file manager onto the tree (X11 and Windows), use "Upload files to this folder…" in a folder's menu, or "Upload files…" in the empty queue. The queue shows the progress, and an interrupted transfer resumes where it stopped.
- **Wayland**: in a Wayland session, files dropped from the file manager do not reach the window. Use "Upload files…", or start Trinect with `WAYLAND_DISPLAY=` (empty) so it uses XWayland, where dropping files works: `WAYLAND_DISPLAY= trinect`.
- **Download**: "Download" saves to the downloads folder, "Download to…" asks for the folder, and "Open folder" in the queue shows the file.
- **Open in the editor**: a double click on a file opens it in the system's program; when it is saved, Trinect uploads it again.
- **Drag to the terminal**: an item of the tree dropped on the SSH column pastes its full path.
- The tree follows the terminal's `cd`. With Debian's and Ubuntu's bash, which does not report the folder, Trinect reads it from the server's `/proc`.

## 4. Several machines

- **Wall**: select connections and "Open in the wall", or "Open the group wall" in the group menu. Each screen is a live view-only VNC connection, up to 9, at the chosen rate (0.5 to 5 frames/s). The wall moves to a window of its own by dragging its tab.
- **Run on several**: in the group or selection menu. A command runs one machine after the other or in parallel, with a review before and each machine's output after. `sudo`, `rm` and `reboot` ask first.
- **Check status**: tests the SSH and VNC ports of a group, or of the whole catalog with "Check all" in the "…" menu. Interval and parallelism are in Settings > Connection.

## 5. Import and team catalogs

- **From other programs**: catalog "…" menu > "Import from another program…" reads Remmina, mRemoteNG, PuTTY, MobaXterm and CSV; "Import from ~/.ssh/config…" reads the OpenSSH file. A preview shows what comes in and what already exists.
- **Team catalog**: Settings > Catalog > Team catalogs. The source can be a TOML file in a shared folder, a `git` repository, a CSV sheet, a CSV or JSON list at an HTTPS address, or the output of a command. Folder and `git` can be edited by everyone; sheet, address and command are read-only, and each update first shows what enters, changes and leaves. The team shows in the sidebar, in a section of its own.

## 6. Shortcuts, themes, updates and files

- `F1` lists every shortcut; Settings > Keyboard changes any of them and warns about conflicts.
- Settings > Appearance has the Dark, Light, High contrast and Custom themes (a color editor that measures contrast as you go), and the terminal theme.
- Settings > Updates looks for new versions on GitHub, once a day at opening (can be turned off), on the stable or pre-release channel. The AppImage replaces itself and the Windows installer runs; the `.deb` is downloaded and checked, with the `apt` command. No package is used without the release's signature checked.

<p align="center"><img src="media/atualizacoes.png" alt="Settings, Updates" width="600"></p>

The files are in `~/.config/trinect` on Linux and `%APPDATA%\trinect` on Windows (`catalog.toml`, `preferences.toml`, `known_hosts`, `teams/`). The grid pictures are in the cache (`~/.cache/trinect/screens`), and the logs in `~/.cache/trinect/logs`. Anyone who used ShellView, the app's earlier name, has connections, passwords and themes copied at the first opening.

## 7. Keyboard capture on GNOME Wayland

On GNOME Wayland the app asks the compositor to inhibit the system shortcuts while the remote screen holds the keyboard. At the first capture GNOME asks whether to allow it; accept so that Alt+Tab and Super reach the remote machine. Without it, the other keys still go to the remote screen.
