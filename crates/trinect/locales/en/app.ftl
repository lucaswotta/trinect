# Main window: session, dialogs and status line.

# App name in every text; renaming changes only this value.
-app-name = trinect

app-no-config-dir = no configuration folder: the catalog will not be saved
app-start-failed-title = { -app-name } did not open
app-start-failed = { -app-name } could not open its window on this computer. Last error: { $error }. The log with the details is in { $folder }.
app-font-missing = font { $font } not found; the terminal uses the default
app-catalog-not-saved = catalog not saved: { $error }
app-settings-not-saved = settings not saved: { $error }
app-file-unreadable = { $error }. Nothing is written over it: a copy is kept beside it before the first save.
app-file-kept = The file that did not load was copied to { $path } before being saved over.
catalog-newer-format = written by a newer Trinect (catalog format { $format }); update Trinect to open it
app-migrated = Data of the earlier version copied to { $folders }. The old folders were left as they were.
app-migration-failed = { $from } was not copied to { $to }: { $error }. The old folder was left as it was.
app-disconnected = Connection closed: { $error }
app-disconnected-by-server = Connection closed by the server
app-copy-of = { $name } (copy)
app-delete-title = { $count ->
    [one] Delete connection
   *[other] Delete { $count } connections
}
app-delete-question = { $count ->
    [one] Delete “{ $name }”? You can undo it right after, from the notice or with Ctrl+Z.
   *[other] Delete these connections? You can undo it right after, from the notice or with Ctrl+Z.
}
app-delete = { $count ->
    [one] Delete
   *[other] Delete { $count }
}
app-cancel = Cancel
app-close = Close
app-import-title = Import TOML catalog
app-import = Import
app-export-title = Export catalog
app-export = Export
app-export-replace = Replace
app-export-exists = A file already exists at { $path }. Click Replace to write over it, or change the name.
app-catalog-file-hint = TOML file; passwords never go into it.
app-exported = { $count ->
    [one] 1 connection exported to { $path }
   *[other] { $count } connections exported to { $path }
}
app-export-failed = export failed: { $error }
app-imported = { $count ->
    [one] 1 connection imported from { $path }; the password is asked on connecting
   *[other] { $count } connections imported from { $path }; passwords are asked on connecting
}
app-imported-replaced = { $count ->
    [one] 1 connection of this catalog was replaced by the file's version
   *[other] { $count } connections of this catalog were replaced by the file's version
}
app-import-failed = import failed: { $path }: { $error }
app-quick-connect = Quick connection
app-connect = Connect
app-connecting = Connecting to { $name }…
app-host-key-title = Unknown host key
app-host-key-first = {"First "}{ $protocol }{" connection to "}
app-host-key-algorithm = . { $algorithm } key:
app-host-key-check = Check the fingerprint with whoever runs the host before trusting it. When in doubt, cancel.
app-host-key-trust-all = Trust all { $count } waiting
app-host-key-trust = Trust and connect
app-key-changed-title = The host key of { $name } changed
app-key-changed-blocked = {"Connection blocked. "}
app-key-changed-why = {" "}offered a key other than the recorded one. The server may have been reinstalled, or someone may be posing as it to read passwords and commands.
app-key-changed-recorded = Recorded
app-key-changed-offered = Offered now ({ $algorithm })
app-key-changed-confirm = Confirm the new key with whoever runs { $name }. Only then remove the old key; the new one will be shown for checking.
app-key-changed-copy = Copy details
app-key-changed-copied = Details copied: host, the fingerprints and the known_hosts file.
app-key-changed-details =
    { $address }
    Recorded: { $recorded }
    Offered now: { $algorithm } { $offered }
    { $file }
app-key-changed-forget = Remove the old key…
app-forget-key-title = Remove the old key
app-forget-key-only = Remove it only if whoever runs { $name } confirmed the key changed.
app-forget-key-type = Type the host
app-forget-key-done = Old key of { $name } removed. On connecting, check the new one.
app-grab-full = full capture
app-grab-none = no capture of system shortcuts
app-grab-release = { $capture }, { $key } releases the keyboard
app-settings = Settings
app-disconnect = Disconnect
app-all-minimized = All columns are minimized.
app-monitor = Monitor { $number } ({ $width }×{ $height })
app-all-monitors = All { $count } monitors
app-all = All
app-minimize-column = Minimize the { $column } column
app-show-column = Show the { $column } column
app-no-ssh-login = No SSH login in this connection.
app-via-tunnel = { $address } through the SSH tunnel of { $host }
app-connect-timeout = timed out connecting to { $address }
tabs-catalog = Catalog
tabs-open = Open a connection ({ $key })
opener-hint = Search the catalog or type user@host
opener-clear = Clear the search
opener-keys = ↑↓ picks, Enter opens, { $new } makes a connection, Esc closes. An address that is not in the catalog opens the quick connection.
opener-quick = Connect to { $address }
opener-quick-detail = quick connection
opener-open-tab = { $host } · tab open
opener-new = New connection…
tabs-close = Close the tab
window-minimize = Minimize
window-maximize = Maximize
window-restore = Restore
window-close = Close the window
app-session-closed = Session with { $name } closed.
app-snapshot-bad-id = invalid connection id
app-snapshot-bad-file = invalid picture file
app-snapshot-error = The last screen of { $name } was not kept: { $error }
app-session-error = { $name }: { $error }
app-reopen = Reopen
notice-close = Close the notice
status-catalog = { $connections ->
    [1] 1 connection
   *[other] { $connections } connections
} · { $sessions ->
    [0] no open session
    [1] 1 open session
   *[other] { $sessions } open sessions
}
status-session-hint = { $sidebar } sidebar · { $cycle } next column · F1 shortcuts
status-session-hint-vnc = { $key } releases the keyboard · { $sidebar } sidebar · { $cycle } next column · F1 shortcuts
status-session = { $name }: { $state ->
    [connecting] connecting
    [reconnecting] reconnecting
    [failed] not connected
    [lost] disconnected
   *[connected] connected
}

## Catalog: undo (main.rs)
app-moved = { $count ->
    [one] Connection moved to { $folder }.
   *[other] { $count } connections moved to { $folder }.
}
app-group-moved = Group moved: { $name }.
app-group-renamed = Group renamed: { $name }.
app-group-deleted = Group { $name } deleted.
app-deleted = { $count ->
    [one] { $name } deleted.
   *[other] { $count } connections deleted.
}
app-undo = Undo
app-undone = Undone.
open-many-progress = Opening { $started } of { $total } connections
open-many-stop = Stop
app-nothing-to-undo = Nothing to undo.

## Session failure (failure.rs, main.rs)
failure-open-title = Could not connect to { $name }
failure-lost-title = The connection to { $name } dropped
failure-step = Connection to { $name }
failure-at = at { $time }
failure-guidance = { $cause ->
    [vendor] RealVNC's authentication protocol is not published, so { -app-name } does not implement it.
    [timeout] The host did not answer in { $seconds } s. Check that the machine is on, the address, and that the network lets port { $port } through.
    [refused] The host refused the connection. Check the port and that the service is running.
    [auth] The login was refused. Check user, password and key in the connection editor.
    [address] The address was not found. Check the name or IP in the connection editor.
   *[other] Check the connection details and the network, and try again.
}
session-ssh-failed = { $reason }. The screen of { $name } opened straight on the VNC port, without the tunnel. Click SFTP or SSH in the header to see why.
session-vnc-failed = The screen of { $name } did not open: { $reason }. The terminal and the files are still available.
session-vnc-lost = The screen of { $name } dropped: { $reason }. The terminal and the files stay open.
failure-retry = Try again
failure-edit = Edit connection
failure-copy = Copy details
failure-copied = Details copied: what failed, the message and the time.
failure-stopped = attempts stopped
failure-ssh-closed = the SSH connection was closed
lost-head = Connection lost
lost-reconnect = Reconnect now
lost-stop = Stop
lost-next = Next attempt in { $seconds } s, attempt { $attempt } of { $max }.
lost-trying = Trying now, attempt { $attempt } of { $max }.
lost-gave-up = No connection after { $max } attempts.
lost-kept = The terminal history and the transfer queue were kept.
lost-reason = { $cause ->
    [vendor] RealVNC's own authentication
    [timeout] timed out
    [refused] connection refused
    [auth] login refused
    [address] address not found
   *[other] { $error }
}

session-state-reconnecting = Reconnecting
session-state-failed = Did not connect
session-state-disconnected = Disconnected
session-close-tab = Close the tab
session-column-hint = Show or minimize the { $column } column
session-divider-width = Width of the { $column } column
session-divider-height = Height of the { $column } column
session-column-missing = This session has no { $column }. Click to see why and how to turn it on.
service-help-title = No { $column } in this session
service-help-failed = The connection has VNC, but the screen did not open:
service-help-failed-hint = If the machine has no VNC, uncheck VNC in the connection editor so it is not tried again.
service-help-ssh-failed = The connection has an SSH login, but SSH did not open:
service-help-ssh-failed-hint = The screen was opened straight on the VNC port, without the tunnel. If the machine has no SSH server, uncheck SFTP and SSH in the connection editor.
service-help-login-refused = The server refused the SSH login:
service-help-login-refused-hint = The screen was opened straight on the VNC port, without the tunnel. Correct the login and the session reconnects with the terminal and the files.
service-help-login = Correct the login…
service-help-partial = This session was opened with only some services of the connection. Reconnect to open them all.
service-help-unchecked = This connection has an SSH login, but { $column } is unchecked in it.
service-help-no-login = SFTP and the terminal use an SSH login, which this connection does not have. The machine needs an SSH server running; on Windows it is the optional feature “OpenSSH Server”.
service-help-no-vnc = This connection has no VNC. The machine needs a VNC server running, on port 5900 by default.
service-help-quick = Quick connection: the host opens again, in another tab, with what was missing.
service-help-add = Add { $column }…
service-help-add-login = Add SSH login…
service-help-reconnect = Reconnect
session-grab-chip = Full capture · { $key } releases
session-grab-partial-chip = No system shortcuts · { $key } releases
session-view-only-chip = View only
session-view-only-chip-hint = Mouse and keyboard do not reach the server
session-view-only-on = View only: on. Mouse and keyboard do not reach the server.
session-view-only-off = View only: off. Turn it on to look without touching.
session-fit = Fit
session-scale = Scale

login-title = Log in to { $name }
login-missing-user = {"The user is missing to log in to "}
login-missing-password = {"The password is missing to log in to "}
login-missing-both = {"The user and the password are missing to log in to "}
login-user = User
login-password = Password
login-keep = Keep the password in the vault
login-user-saved = The user is saved in the connection.
login-inherited = Login inherited from the group { $group }. The password typed here is for this connection only.
login-refused = { $host } refused the user or the password{ $tries ->
    [1] {""}
   *[other] {" "}(attempt { $tries })
}. Nothing was kept. Check and try again.
app-settings-restored = Settings restored.
app-layout-restored = Default layout restored.
app-check-busy = Wait for the check { $what } to end.
app-check-scope-all = of every connection
app-check-scope-group = of { $group }
app-check-empty = Nothing to check here.
app-check-cancelled = Check cancelled: { $done } of { $total } done.
app-check-pictures = { $taken ->
    [one] { $taken } picture updated.
   *[other] { $taken } pictures updated.
}
app-check-pictures-missed = { $taken ->
    [one] { $taken } picture updated
   *[other] { $taken } pictures updated
}; { $missed } failed: { $reasons }.
app-check-pictures-host-key = For the host key, open the machine once and accept its key, or pick "Accept and record" in Settings > Connection.
app-picture-no-secret = { $count } without password or credential
app-picture-host-key = { $count } with an unknown or changed host key
app-picture-login-refused = { $count } with the SSH login refused
app-picture-vnc-refused = { $count } with the VNC password refused
app-picture-no-reply = { $count } without an answer in time
app-picture-down = { $count } down at the check
app-picture-other = { $count } for another reason (see the log)

session-jump-hint = SSH, SFTP and the VNC tunnel go through the jump { $jump } ({ $host }:{ $port }). If the jump drops, this session drops with it.
session-vnc-tunnel = VNC through the SSH tunnel
session-vnc-tunnel-hint = The VNC screen (port { $vnc } on { $host }) goes encrypted inside the SSH connection (port { $ssh }). No VNC port is exposed on the network.
session-vnc-tunnel-jump-hint = The VNC screen (port { $vnc } on { $host }) goes encrypted inside the SSH connection (port { $ssh }), which goes through the jump { $jump }. No VNC port is exposed on the network.
session-vnc-encrypted = Encrypted VNC ({ $security })
session-vnc-encrypted-hint = Direct VNC on port { $vnc } of { $host }, encrypted by VNC itself ({ $security }).
session-vnc-direct = Direct VNC, unencrypted
session-vnc-direct-hint = Direct VNC on port { $vnc } of { $host }, without SSH encryption. Use only on a trusted network.
session-ports = Ports
session-ports-active = Ports · { $count } active
session-ports-hint = Port forwards of this session
session-summary = { $host } · up { $uptime } · disk { $used } of { $size }
session-summary-hint = Read after the SSH login:
ports-title = Ports of { $name }
ports-route = Everything goes encrypted through the SSH connection to { $host }. Disconnecting stops them all.
ports-route-jump = Everything goes encrypted through the SSH connection to { $host }, which goes through the jump { $jump }. Disconnecting stops them all.
ports-empty = No forwards. The fixed ones live in the connection.
ports-active = active
ports-starting = starting
ports-stopped = stopped
ports-local = local
ports-remote = remote
ports-stop = Stop
ports-start = Start
ports-remove = Remove { $forward } from the list
ports-adhoc = Ad hoc, this session only
ports-adhoc-mark = · this session only
ports-kind-local = Local -L
ports-kind-remote = Remote -R
ports-port = port
ports-range = Ports go from 1 to 65535.
ports-no-host = Enter the destination host.
ports-fixed = The fixed ones, which start on connect, live in the connection.
ports-edit = Edit the connection…
ports-tip-local = Local: port { $listen } of this computer leads to { $host }:{ $port } as seen from { $name }.
ports-tip-remote = Remote: port { $listen } of { $name } leads to { $host }:{ $port } as seen from this computer.
ports-start-failed = Forward { $forward } did not start: { $error }.
session-via = via { $jump }
app-maximize-column = Maximize the { $column } column (double click the bar)
app-restore-column = Restore the previous layout (double click the bar)
app-copy-path = Copy path
session-column-more = More actions of this column
session-monitor = Monitor
session-keys = Keys
session-keys-hint = Send Ctrl+Alt+Del, Ctrl+Alt+F1 to F7, Alt+Tab, Super and Print Screen
session-keys-more = Special keys…
session-keys-head = Send to the server
session-keys-console = Ctrl+Alt+F1 to F7: switch console
session-view-only = View only, no input
session-clipboard = Synced clipboard
session-clipboard-on = Synced clipboard: on. What you copy here reaches the server and the other way round.
session-clipboard-off = Clipboard: off. Nothing is exchanged with the server.
session-snapshot = Save a picture of the screen (PNG)
session-snapshot-saved = Picture saved to { $path }
session-snapshot-failed = Screen picture not saved: { $error }
session-snapshot-no-dir = no home folder
session-keys-print = Print Screen
session-read-only = read only
session-info-hint = Details and notes of the connection
session-info-host = Host
session-info-ports = Ports
session-info-user = User
session-info-auth = Authentication
session-info-auth-key = key { $path }
session-info-auth-password = password from the vault
session-info-forwards = Forwards
session-info-jump = Jump
session-info-group = Group
session-info-tags = Tags
session-info-notes = Notes
session-info-no-notes = None. Edit the connection to add some.
session-info-edit = Edit the connection…
session-head-more = More about this session
session-layout = Layout
session-layout-hint = Layout of this session
session-layout-default = Use this layout as the default
session-layout-pin = Pin the layout of this connection
session-layout-reset = Back to the default layout
session-layout-default-done = Default layout: SFTP at { $sftp } px and SSH at { $ssh } px in the next sessions.
session-layout-pinned = Layout pinned: { $name } always opens with these columns and widths.
session-layout-unpinned = { $name } opens with the default layout again.
session-column-failed = The session did not connect: { $column } is not open
session-quick = Quick connection, not saved
session-quick-save = Save to the catalog
tab-hint = { $name } · { $host } · { $state ->
    [connecting] Connecting
    [reconnecting] Reconnecting
    [failed] Did not connect
    [lost] Disconnected
   *[connected] Connected
}
session-state-connecting = Connecting
connecting-now = connecting…
connecting-waiting = waiting
connecting-jump = Jump { $jump }
connecting-target = Target { $name }
connecting-via-jump = { $address } through the jump
failure-step-target = Target
failure-step-state = { $cause ->
    [timeout] timed out after { $seconds } s
    [refused] connection refused
    [auth] login refused
    [address] address not found
   *[other] failed at { $time }
}
tab-menu-reconnect = Reconnect
tab-menu-duplicate = Duplicate the session
tab-menu-save = Save to the catalog…
tab-menu-close-others = Close the others
tab-menu-window = Move to a new window
tab-menu-back = Back to the main window
tab-drag-new-window = Let go to open it in a window of its own
tabs-away = { $count ->
    [one] 1 session in another window
   *[other] { $count } sessions in other windows
}
tabs-away-title = In other windows
window-close-title = { $count ->
    [one] Close the session window?
   *[other] Close the window of { $count } sessions?
}
window-close-body = { $count ->
    [one] The session can go back to the main window, without reconnecting, or be disconnected.
   *[other] The sessions can go back to the main window, without reconnecting, or be disconnected.
}
window-close-all = { $count ->
    [one] Disconnect
   *[other] Disconnect all { $count }
}
quit-windows-title = Close trinect?
quit-windows-body = { $windows ->
    [one] A session window is open, with { $count ->
        [one] 1 session
       *[other] { $count } sessions
    }. Closing trinect disconnects every session.
   *[other] { $windows } session windows are open, with { $count } sessions. Closing trinect disconnects every session.
}
quit-windows-close = Close all
session-window-title = { $name }: trinect
app-catalog-file = File
quick-title = Quick connection to { $host }
quick-user = User
quick-auth = Authentication
quick-auth-password = Password
quick-auth-key = Key
quick-auth-agent = SSH agent
quick-password = Password
quick-key = Key file
quick-nothing-saved = Nothing here is saved. To keep it, use “Save to the catalog” after you log in.
quick-kind = Open
quick-kind-hint = What to open on this machine
quick-kind-shell = Terminal and files
quick-kind-screen = Screen
quick-kind-both = Both
quick-detect-testing = Testing ports { $ssh } (SSH) and { $vnc } (VNC)…
quick-detect-found = SSH on port { $ssh } { $ssh_state ->
        [open] answers
       *[closed] does not answer
    }, VNC on { $vnc } { $vnc_state ->
        [open] answers
       *[closed] does not answer
    }.
quick-vnc-port = VNC port
quick-vnc-password-hint = Leave it empty if the screen asks for no password.
quick-refused = { $host } refused the login of { $user }. Nothing was saved. Check it and try again.
close-title = Disconnect { $name }?
close-stops = Disconnecting stops:
close-no-ask = Do not ask again for this session
close-stay = Stay connected
browse = Browse…
browse-file-title = Choose a file
browse-save-title = Save as
browse-folder-title = Choose a folder
link-invalid = Link not recognized: { $link }
link-secret = The link carries "{ $param }". Passwords, keys and tokens do not go in links; nothing was opened.
link-bad-port = Invalid port in the link: { $port }
link-bad-services = Invalid services in the link: "{ $services }". Use ssh, sftp and vnc.
link-no-host = The link does not say which machine to open: host or id is missing.
link-unknown-id = The link's connection is not in the catalog.
link-review = Opened by a link: check { $host } and connect.
