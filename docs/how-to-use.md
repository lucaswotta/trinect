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
- **Drag out** (Windows): a file of the tree dragged past the window's edge is downloaded and, with the button still down, becomes a Windows drag: drop it on Explorer, the Desktop or another program. While it downloads, the drag label says "Downloading…" and the queue shows the progress; letting go before that cancels the drag and the download. The copy stays in a temporary folder of the session, deleted when the tab closes; the program it was dropped on must have copied or opened it by then. Folders do not go out this way. On Linux the window cannot start a drag into other programs (winit does not offer it); use "Download".
- **Drag to the terminal**: an item of the tree dropped on the SSH column pastes its full path.
- The tree follows the terminal's `cd`. With Debian's and Ubuntu's bash, which does not report the folder, Trinect reads it from the server's `/proc`.

## 4. Several machines

- **Wall**: select connections and "Open in the wall", or "Open the group wall" in the group menu. Each screen is a live view-only VNC connection, up to 12, at the chosen rate (0.5 to 5 frames/s). With a wall open, "Open in the wall" asks where to: a new wall or an open one that still has room. Each wall has its own tab, rate and screens, moves to a window of its own by dragging its tab, and closing one disconnects only its screens. With more than one wall, the header also shows the traffic of all of them.
- **Run on several**: in the group or selection menu. A command runs one machine after the other or in parallel, with a review before and each machine's output after. `sudo`, `rm` and `reboot` ask first.
- **Check status**: tests the SSH and VNC ports of a group, or of the whole catalog with "Check all" in the "…" menu. Interval and parallelism are in Settings > Connection.

## 5. Import and team catalogs

- **From other programs**: catalog "…" menu > "Import from another program…" reads Remmina, mRemoteNG, PuTTY, MobaXterm and CSV; "Import from ~/.ssh/config…" reads the OpenSSH file. A preview shows what comes in and what already exists.
- **From another Trinect**: "Import TOML catalog…" adds to your catalog the file that "Export catalog" or "Publish for the team" wrote. A connection with the same id, or with the same host in the same group, is updated instead of duplicated, and the favorite and last use stay yours; a saved command with the same name is updated too. Importing the same file again duplicates nothing, and "Undo" on the notice brings back the catalog from before. If the file carries sealed group passwords, the app asks for the team password to keep them in the vault.
- **Team catalog**: Settings > Catalog > Team catalogs > "Add team catalog…", with a name and the address of the team file: `http://` or `https://`, or a local or network path. The file is the Trinect TOML, the same "Export catalog" writes. The team shows in the sidebar, in a section of its own with a lock: only whoever publishes the file creates, moves, renames groups or deletes connections. Trinect updates each team when it opens and when you click "Update now"; with the server down, the copy of the last update still holds.
- **Joining a team**: at the first update, if a connection of yours has the host and ports of one of the team, the app lists the pairs and offers to remove yours. On removing, the favorite, the passwords of the connection, the picture and the layout go to the team connection (what it already has stays), and groups of yours left empty go too (a group with a credential, a saved command or a publish stays). "Undo" in the notice, or Ctrl+Z, brings it all back.
- **Local adjustment**: in the menu of a team connection, "Edit on this computer…" opens the editor. What you change (name, host, ports, user, VNC, SSH, notes, inheriting the credential) holds on this computer only and stays at the next updates; the other fields follow the team. The group is the team's: to change the group, use "Copy to my catalog". A connection with a field that differs from the team file shows "Adjusted locally" in the editor, with "Back to the team's", which Ctrl+Z undoes.
- **Publish for the team**: whoever keeps the catalog builds a group of their own and uses the group menu > "Publish for the team…". The group becomes the root of the file: its subgroups show right under the team, and the group credential holds for all its machines. The file goes to a path on this computer or on a network share, or, over SFTP, to a machine in the catalog (the web server that serves the address, for example). Saved commands of the group go along when ticked. Publish again after each change; colleagues get it when the app opens or with "Update now".
- **Team password**: the passwords of the group credential never go open in the file. When publishing, type a team password of 8 characters or more, twice (it stays in your vault), and pass it to colleagues apart. It seals the passwords and signs the whole file: a file changed after it was published, by hand or on the way (served over `http://`, for example), does not come in, and the colleague sees a notice. Without passwords in the group, the team password is optional; with it, the file goes signed all the same. Each colleague types it once, when the app asks, and the team connections come in after it; it stays in their vault and is asked again only if it changes. Removing the team deletes from the vault its team password and its group passwords.
- In a team group and on the team header, "Group default credentials…" lets you use a credential of your own in place of the published one; removing yours brings back the team's.
- Teams from `git`, a CSV sheet, a command or a CSV/JSON list at an address, of earlier versions, leave the sidebar when 1.1.0 opens. Ask whoever keeps the catalog for the address of the team file. CSV stays in Import, as a one-off copy.

## 6. Shortcuts, themes, updates and files

- `F1` lists every shortcut; Settings > Keyboard changes any of them and warns about conflicts.
- Settings > Appearance has the Dark, Light, High contrast and Custom themes (a color editor that measures contrast as you go), and the terminal theme.
- Settings > Updates looks for new versions on GitHub, once a day at opening (can be turned off), on the stable or pre-release channel. The AppImage replaces itself and the Windows installer runs; the `.deb` is downloaded and checked, with the `apt` command. No package is used without the release's signature checked.

<p align="center"><img src="media/atualizacoes.png" alt="Settings, Updates" width="600"></p>

The files are in `~/.config/trinect` on Linux and `%APPDATA%\trinect` on Windows (`catalog.toml`, `preferences.toml`, `known_hosts`, `teams/`). The grid pictures are in the cache (`~/.cache/trinect/screens`), and the logs in `~/.cache/trinect/logs`. Anyone who used ShellView, the app's earlier name, has connections, passwords and themes copied at the first opening.

## 7. Opening from a trinect:// link

A button or link in another system (a dashboard, an inventory, a ticket) opens the machine in a Trinect tab. The Windows installer and the `.deb` register the `trinect://` scheme; the AppImage, the `.tar.gz` and the `.zip` do not.

```text
trinect://open?host=192.0.2.10&user=suporte&name=Caixa%2001&services=ssh,sftp,vnc
trinect://open?id=<id of the catalog connection>
```

| Parameter | Value |
|---|---|
| `host` | Address of the machine. Required without `id`. |
| `id` | Id of a catalog connection; when the catalog lacks it, `host` counts. |
| `user` | SSH user. |
| `port` | SSH port, or the VNC port when `services` is `vnc` alone. |
| `name` | Name of the machine. |
| `services` | `ssh`, `sftp` and `vnc`, comma separated. |

- A machine in the catalog (by `id`, or by `host`, the one with the same `user` first): opens with its credentials and its group's and with the catalog settings; the link changes nothing in it. When it already has an open tab, the link goes to that tab.
- A machine outside the catalog: the quick connection opens filled in, without connecting. Connect there is the confirmation, and the password is typed there.
- With Trinect open, the link becomes a tab of the open window.
- A link never carries a password, key or token: a parameter with `pass`, `senha`, `pwd`, `secret`, `token` or `key` in its name gets the link refused with a notice. Passwords stay in each user's vault.

Whoever builds the link encodes the values, as `encodeURIComponent` in JavaScript:

```html
<a href="trinect://open?host=10.29.3.200&name=Loja%20207%20Concentrador&services=ssh,sftp,vnc">Open in Trinect</a>
```

```js
const link = `trinect://open?host=${encodeURIComponent(host)}&name=${encodeURIComponent(name)}`;
```

From the command line, `trinect --open-link "<link>"` does the same.

## 8. Keyboard capture on GNOME Wayland

On GNOME Wayland the app asks the compositor to inhibit the system shortcuts while the remote screen holds the keyboard. At the first capture GNOME asks whether to allow it; accept so that Alt+Tab and Super reach the remote machine. Without it, the other keys still go to the remote screen.

## 9. AI over MCP

An AI client with MCP (Claude Code, Claude Desktop or another) opens and works the machines of the catalog through the Trinect window, which shows everything it does. Passwords, keys and the vault stay in Trinect: the AI gets only the result.

1. In Settings > MCP, check "Let an AI client use Trinect over MCP". While it is off, the window opens no local channel and `trinect mcp` exits explaining how to turn it on.
2. Set up the client once. The Settings pane shows the command with the path of the installed app.

Claude Code:

```bash
claude mcp add trinect -- trinect mcp
```

On Windows, with the installer's path:

```powershell
claude mcp add trinect -- "C:\Program Files\Trinect\trinect.exe" mcp
```

Claude Desktop, in `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "trinect": { "command": "C:\\Program Files\\Trinect\\trinect.exe", "args": ["mcp"] }
  }
}
```

`trinect mcp` passes each call to the open window over a local channel that only takes the user who owns the window: the `trinect-mcp-<user>` named pipe on Windows, `trinect-mcp.sock` in the user's runtime folder on Linux. With Trinect closed only `listar_conexoes` answers, reading the catalog from disk; the other tools ask to open Trinect.

While a client is connected, the top of the window shows "Claude is using Trinect" (or the name the client gives). With MCP on, the AI reaches every connection of the catalog, team ones included.

| Tool | What it does |
|---|---|
| `listar_conexoes` | Catalog connections: id, name, group, address, services, tags, notes and the state of the open tab. No password or key. |
| `abrir_conexao` | Opens in a tab, with SSH and SFTP only, a catalog connection (id or name) or a loose address (`user@host:port`). Without a stored password, the user types it in the window. A connection already open comes forward. |
| `sessao_atual` | The tab in front: connection, services, state, notes, tags and group. For "look at this machine" without an IP or name. |
| `listar_sessoes` / `fechar_sessao` | Open tabs with the state of SSH, SFTP and VNC; closes a tab by its number. |
| `resumo_maquina` | Host, uptime and disk of the session's machine. |
| `executar_comando` | Runs a command on an SSH channel of its own, outside the user's terminal, and returns output, errors and exit code (up to 64 KB, the end; 60 s by default, up to 600 s). Reading commands from the `read_commands` list of the `[mcp]` section of `preferences.toml` (`df`, `uptime`, `ls`, `cat`, `head`, `tail`, `grep`, `ps`, `free`, `journalctl`, `systemctl status`), without `;`, `\|`, `&`, `>`, `<`, backtick, `$(` or a line break, run at once. The others ask for Allow, showing the machine, the exact command and its dangerous words; "Allow for this session" lets the next ones through when they have no dangerous word or `sudo`. |
| `executar_comando_salvo` | Runs a Saved command of the connection, with its variables filled in, by the same rule as `executar_comando`; those marked to confirm always ask for Allow. |
| `terminal_ler` / `terminal_digitar` | Reads the text of the tab's terminal; types in it (asks for Allow). |
| `aguardar` | Waits for a text to show up in the terminal, up to a time limit. |
| `listar_arquivos` / `ler_arquivo` | Lists a folder over SFTP; reads the end of a text file (`.gz` decompressed on the server). |
| `baixar_arquivo` | Copies a file to this computer, to Downloads by default, never over another file. |
| `enviar_arquivo` / `renomear_arquivo` / `apagar_arquivo` | Uploads, renames or moves and deletes on the machine (ask for Allow; deleting always asks). |
| `liberar_tela` | Asks for access to the session's screen (VNC): "Let <client> access the screen of <machine>?". Without the screen open in the tab, it opens in a new tab with VNC only. Access lasts until the tab closes. |
| `tela_capturar` | Image of the screen let in, shrunk to 1280 pixels wide by default, at most one a second per tab. |
| `tela_clicar` / `tela_arrastar` / `tela_rolar` | Mouse, in coordinates of the last image. |
| `tela_digitar` / `tela_tecla` | Text and combinations (Enter, F1 to F24, Ctrl+Alt+Del, Alt+Tab). |
| `iniciar_tarefa` / `concluir_tarefa` | Asks to let in a task with a description and what it uses (screen, commands, files); ends it with a summary. |

Seeing and controlling screens is a setting of its own under Settings > MCP, off by default: a screen can show customers' personal data, and the image goes to the AI's provider. With it on, each screen still asks to be let in, and each click or key of the AI asks for Allow. A screen in "View only" refuses the AI's mouse and keyboard.

A task let in lets the AI use what it asked for (screen, commands, files) without further questions on that tab, until `concluir_tarefa`, the time limit `task_minutes` in `preferences.toml` (15 minutes by default) or Stop, in the bar at the top. A command with a dangerous word or `sudo` still asks for Allow. With the AI in control, the screen gets a border; a click or key of the user on the screen pauses the task until Resume.
