# Settings screen, preference options and theme names.

settings-title = Settings
settings-language = Language
language-system = System default
language-pt-br = Português (Brasil)
language-en = English
settings-release-key = Release the captured keyboard

settings-appearance = Appearance
settings-app-theme = App theme
settings-terminal-theme = Terminal theme
settings-terminal-follow = Follow the app theme
settings-theme-copy = Copy
settings-theme-delete = Delete
settings-theme-name = Name
settings-theme-name-taken = name empty or already used
settings-theme-dark-base = Dark base
settings-theme-background = Background
settings-theme-surface = Windows and menus
settings-theme-text = Text
settings-theme-accent = Accent
settings-theme-normal-colors = Normal colors
settings-theme-bright-colors = Bright colors
settings-theme-cursor = Cursor
settings-theme-selection = Selection
settings-theme-hint = Built-in themes do not change: copy one to edit it. Changes apply at once, open sessions included.
theme-light = Light
theme-custom = Custom
theme-dark = Dark
theme-high-contrast = High contrast
theme-trinect-dark = { -app-name } dark
theme-trinect-light = { -app-name } light

settings-jpeg-quality = JPEG quality
settings-lossless = lossless
settings-jpeg-hint = 0 smallest, 9 best
settings-compression = Compression
settings-server-default = server default
settings-compression-hint = 0 fastest, 9 smallest
settings-auto-reconnect = Automatic reconnection
settings-auto-reconnect-hint = retry the VNC screen when the network drops
settings-machine-summary = Machine summary
settings-machine-summary-hint = show name, uptime and disk in the header after the SSH login
settings-open-many = Open all
settings-open-many-unit = connections without asking
settings-open-many-hint = Above this, "Open all" asks first with the count. 0 never asks. Sessions open in batches of { $batch }.

settings-thumbnail-quality = Wall screens
settings-thumbnail-params = JPEG { $jpeg }, compression { $compression }, up to { $width } px wide
quality-minimal = Minimal
quality-low = Low
quality-medium = Medium
quality-high = High

settings-known-hosts = known_hosts file
settings-new-host-key = New host key
settings-new-host-key-hint = With "Accept and record", the key of a machine never reached before goes into known_hosts without asking, and its fingerprint into the log. A key that differs from the recorded one always blocks the connection. A catalog group may set its own value.
host-keys-ask = Ask
host-keys-accept-new = Accept and record
settings-keys-dir = Keys folder
settings-keys-dir-hint = Keys with a relative path in the connections are looked up in the keys folder.

settings-terminal = Terminal
settings-font = Font
settings-default-font = Default (Hack)
settings-reading-fonts = reading the installed fonts
settings-font-count = { $count ->
    [one] 1 monospace font
   *[other] { $count } monospace fonts
}
settings-font-size = Size
settings-scrollback = Scrollback
settings-lines = lines
settings-terminal-hint = Font and scrollback also apply to open terminals.

settings-host-keys = Saved host keys
settings-host-keys-count = Saved host keys ({ $count })
settings-host-keys-filter = Filter by host
settings-host-keys-none = No key for that host.
settings-no-config-dir = No configuration folder: set HOME or APPDATA.
settings-no-host-keys = No saved keys yet. The first SSH connection, or VNC with RSA-AES, to each host asks and saves here.
settings-host = Host
settings-algorithm = Algorithm
settings-fingerprint = Fingerprint
settings-remove = Remove
settings-remove-hint = The next connection asks again
key-control-right = Right Ctrl

shortcut-search = Search the catalog or connect to a host
shortcut-new = New connection
shortcut-open = Open a connection from any tab
shortcut-sidebar = Sidebar: collapse in the catalog, show or hide in the session
shortcut-undo = Undo the last move, delete or import
shortcut-select-all = Select all visible
shortcut-edit = Edit the connection or rename the group
shortcut-cycle = Move the focus to the next column (with Shift, the previous one)
shortcut-group-general = General
shortcut-group-catalog = Catalog
shortcut-group-sessions = Sessions
settings-shortcuts = Shortcuts
settings-shortcut-record = Press the keys… Esc cancels
settings-shortcut-default = Default
settings-shortcut-reset-all = Restore all
settings-shortcut-swap = Swap
settings-shortcut-conflict = { $combo } already belongs to “{ $action }”.
settings-shortcut-release = { $combo } releases the captured keyboard; pick another.
settings-shortcut-fixed = { $combo } is fixed: it types, moves through lists or switches sessions.
settings-shortcut-system = { $combo } is reserved by the system: it may never reach { -app-name }.
settings-shortcut-ctrl-alt = With the VNC screen captured, { $combo } goes to the remote machine, not to { -app-name }.
settings-shortcut-fixed-note = Arrows, Enter, Esc, Delete and Ctrl+1 to 9 are fixed.
settings-theme-text-weak = Weak text
settings-theme-panel = Panel
settings-theme-contrast = Contrast
settings-theme-contrast-ok = Every pair is above its minimum.
settings-theme-contrast-fail = { $pair }: { $ratio } (minimum { $minimum })
settings-theme-export = Export TOML
settings-theme-exported = Theme saved to { $path }.
settings-theme-no-home = No home folder to save the theme in.
settings-theme-import = Import theme
settings-theme-import-hint = ~/theme.{ -app-name }-theme.toml
settings-theme-import-button = Import
settings-theme-imported = Colors of { $name } loaded. Save to apply them.
settings-theme-import-contrast = Theme refused: { $count ->
    [one] one pair falls
   *[other] { $count } pairs fall
} below the minimum contrast ({ $pairs }).
settings-pane-catalog = Catalog
settings-pane-session = Session
settings-pane-keyboard = Keyboard
settings-pane-about = About
settings-pane-updates = Updates
update-note = Version { $version }, { $format }. Versions come from the GitHub releases, and a package is used only once the release's signature checks out.
update-format-appimage = AppImage: the new version replaces the file
update-format-deb = .deb package: the package manager installs the new version
update-format-installer = Windows installer: the new installer runs over it
update-format-manual = .tar.gz, .zip or built from source: the new version is downloaded from the release page
update-check-at-start = Look for new versions at opening (once a day)
update-channel = Channel
update-channel-stable = Stable
update-channel-pre = Pre-release (stable ones included)
update-check-now = Check now
update-checking = Looking for new versions…
update-up-to-date = Version { $version } is the newest of the channel.
update-failed = Could not check or download: { $error }
update-available = Version { $version } available.
update-see = See
update-download-install = Download and install
update-download-deb = Download and check the .deb
update-open-page = Release page
update-manual = This format does not update itself: download the new package from the release page.
update-downloading = Downloading and checking version { $version }…
update-verified = Version { $version } downloaded; signature and SHA-256 checked.
update-deb-command = The .deb was saved in the downloads folder. Install it with:
update-copy-command = Copy the command
update-restart = Restart into the new version
update-run-installer = Open the installer and close trinect
update-bad-signature = the signature of SHA256SUMS.txt does not match trinect's key
update-not-listed = { $name } is not in the release
update-bad-hash = the SHA-256 of { $name } is not the release's
settings-privacy-note = On its own, the app reaches the network only to look for new versions on GitHub, once a day at opening (turned off in Updates); it does not test the catalog machines unless you ask. It opens the connections you ask for, tests the ports when you tell it to check and syncs the team catalog when you tell it to. Passwords stay in the system vault, never in the catalog or the preferences.
settings-diagnostics-note = Each run writes its log to trinect.log in this folder; the five before it stay as trinect.1.log to trinect.5.log, and a crash leaves its message and backtrace there. The detailed log, or RUST_LOG=debug, shows every step of the connections; RUST_LOG takes precedence over the option.
settings-diagnostics-verbose = Detailed connection log (applies from the next start)
settings-diagnostics-open = Open the logs folder
settings-about-description = Your remote access that brings VNC, SSH and SFTP together in one window.
settings-about-version = Version
settings-about-license = License
settings-about-repository = Repository
theme-editor-title = Custom theme
theme-editor-base = Base
theme-editor-base-dark = Dark
theme-editor-base-light = Light
theme-editor-group-surfaces = Background and surfaces
theme-editor-group-lines = Outlines
theme-editor-group-text = Text
theme-editor-group-accent = Accent
theme-editor-group-states = States
theme-editor-editing = Editing
theme-editor-save = Save
theme-editor-saved = Theme { $name } saved and applied.
theme-editor-contrast-ok = All { $count } pairs are above their minimum.
theme-editor-contrast-fails = { $count ->
    [one] 1 pair below its minimum
   *[other] { $count } pairs below their minimum
}
theme-editor-confirm = { $count ->
    [one] 1 pair stays below the minimum contrast. Save again to keep it anyway.
   *[other] { $count } pairs stay below the minimum contrast. Save again to keep them anyway.
}
theme-editor-preview-all = All
theme-editor-preview-branches = Branches
theme-editor-preview-servers = Servers
theme-editor-preview-new = New connection
theme-editor-preview-search = Search
theme-editor-preview-down = Down
theme-editor-preview-ssh = SSH only
theme-editor-preview-accent = Accent
settings-layout-title = Default layout
settings-layout-sftp-width = SFTP width
settings-layout-ssh-width = SSH width
settings-layout-hint = The VNC screen takes the rest of the width.
settings-narrow-title = Narrow window
settings-layout-sftp-height = SFTP height
settings-layout-ssh-height = SSH height
settings-narrow-hint = Without room for the columns side by side, they stack one under the other.
settings-layout-restore = Restore the default layout…
settings-layout-restore-text = SFTP at { $sftp } px, SSH at { $ssh } px, the three columns in view and factory heights when stacked.
settings-restore-title = Restore
settings-restore-button = Restore default settings…
settings-restore-reset = Back to the defaults: theme, language, shortcuts, layout, terminal, thumbnails, VNC and SSH.
settings-restore-kept = Kept as they are: catalog, passwords in the vault, known host keys, the colors of the Custom theme and the terminal themes you made.
settings-restore-confirm = Restore
settings-pane-commands = Commands
settings-commands-note = They appear in the Commands button of the terminal. Those of a group apply to its connections and its subgroups.
settings-commands-danger = When run, commands with sudo, rm, reboot, shutdown, mkfs, dd or systemctl restart always ask for confirmation.
settings-commands-filter = Filter by name or command
settings-commands-none = No command with this text.
settings-command-delete = Delete the command { $name }
settings-command-run = Run
settings-command-paste = Only paste at the prompt
settings-command-mode = When the command is picked
settings-command-confirm = Ask for confirmation
settings-command-confirm-hint = Ask for confirmation before running
settings-command-confirm-paste = Pasting does not run: you check before Enter
settings-command-confirm-always = Always asks: the command has { $words }
settings-command-add = Command
settings-command-new = New command
settings-command-deleted = Command { $name } deleted.
settings-command-name-hint = Name in the menu, such as Disk space
settings-command-line-hint = Command to send, such as df -h
settings-commands-vars = Variables filled in when sent: { "{date}" }, { "{host}" }, { "{name}" }, { "{group}" } and one per key=value tag of the connection, such as { "{store}" } from store=232.
settings-commands-import = Import
settings-commands-export = Export
settings-commands-file = TOML file of the command library
settings-commands-exported = { $count ->
    [one] 1 command exported to { $path }
   *[other] { $count } commands exported to { $path }
}
settings-commands-export-failed = export failed: { $error }
settings-commands-imported = { $count ->
    [0] No new command in { $path }
    [one] 1 command imported from { $path }
   *[other] { $count } commands imported from { $path }
}
settings-commands-import-failed = import failed: { $error }
settings-vault-title = Local password vault
settings-vault-state = State
settings-vault-absent = Passwords are kept in the system vault. Without Secret Service (minimal sessions, remote X), create a local vault here: a file sealed with a master password, asked again each time the app opens. Once created, the system vault is no longer used and its passwords are not copied.
settings-vault-locked = The local vault is locked: connections open without the saved passwords until you type the master password.
settings-vault-unlocked = Passwords kept in { $path }, sealed with the master password. Locking takes the key out of memory until the next password.
settings-vault-password = Master password
settings-vault-confirm = Repeat the password
settings-vault-create = Create local vault
settings-vault-unlock = Unlock
settings-vault-lock = Lock
settings-vault-short = The master password needs { $min } characters or more.
settings-vault-mismatch = The two passwords are not the same.
settings-vault-created = Local vault created and unlocked.
settings-vault-opened = Local vault unlocked.
settings-vault-closed = Local vault locked.
team-file-missing = file not found
team-file-busy = the team file changed during the sync several times in a row; sync again
team-local-unreadable = team { $team }: { $error }. Its connections are not saved nor synced until the file loads.
team-local-not-synced = { $team } was not synced: { $path } did not load, and syncing an empty copy would delete the team connections. Fix the file, or remove it to rebuild it from the last sync, and reopen Trinect.
team-git-missing = git is not installed: a team catalog from a repository uses the system git.
team-drop-group = Groups of your catalog do not go into the team catalog { $team }. Move the connections, one by one or picked.
team-drop-group-ro = Groups of your catalog do not go into the team catalog { $team }. Move the connections, one by one or picked, to a group of yours.
team-drop-ro = { $group } is read-only: it comes from the team catalog { $team }. Drop it in a group of yours, or ask who keeps that catalog to add the connection.
settings-team-note = A TOML file in a shared folder or a git repository. It shows in its own section of the sidebar. Passwords never go nor come: each person keeps their own in the system vault. It syncs only when you ask.
team-none = No team catalog.
team-kind-git = Git repository
team-kind-folder = Shared folder
team-kind-git-long = Git repository
team-kind-csv = CSV spreadsheet
team-kind-csv-long = Inventory CSV spreadsheet (read-only)
team-kind-url = Web address
team-kind-url-long = CSV or JSON list at an HTTPS address (read-only)
team-kind-command = Command
team-kind-command-long = CSV or JSON list printed by a command or script (read-only)
team-json-no-list = the JSON holds no list of machines (a list, or "connections", "hosts" or "machines")
team-command-timeout = the command ran past { $seconds } s and was stopped
team-command-failed = the command ended with code { $code }: { $error }
team-command-not-utf8 = the command's output is not UTF-8 text
team-preview-title = Update { $team }?
team-preview-added = { $count ->
    [one] 1 new connection
   *[other] { $count } new connections
}
team-preview-changed = { $count ->
    [one] 1 changed connection
   *[other] { $count } changed connections
}
team-preview-removed = { $count ->
    [one] 1 connection leaves the catalog
   *[other] { $count } connections leave the catalog
}
team-preview-apply = Apply
team-preview-skipped = Team update not applied; the catalog stayed as it was.
team-csv-no-host = no column of the sheet looks like the address (host, IP)
team-kind-folder-long = TOML file in a shared folder
team-mode-ro = Read-only
team-mode-rw = Can edit
team-syncing = Syncing…
team-syncing-short = syncing…
team-synced-at = Synced at { $at }
team-never-synced = Not synced yet
team-state = { $state } · { $count ->
    [0] 0 connections
    [one] 1 connection
   *[other] { $count } connections
}
team-sync = Sync
team-sync-now = Sync { $team } now
team-last-sync = Last sync
team-head = Team: { $team }
team-remove-hint = Remove { $team } (its connections leave this app; nothing changes at the source)
team-remove-text = { $count ->
    [0] The catalog leaves the sidebar.
    [one] The catalog and its connection leave the sidebar.
   *[other] The catalog and its { $count } connections leave the sidebar.
} Nothing changes at the source; you can add it again.
team-remove = Remove
team-add = Add team catalog…
team-add-legend = Add team catalog
team-name = Name
team-name-hint = E.g.: Support L1
team-source = Source
team-path = Path or URL
team-permission = Permission
team-add-sync = Add and sync
team-sync-failed = { $team } did not sync: { $error }
team-synced-none = { $team } synced at { $at }: no changes.
team-synced = { $team } synced at { $at }: { $received ->
    [0] nothing received
    [one] 1 connection received
   *[other] { $received } connections received
}{ $sent ->
    [yes] , your changes sent.
   *[no] .
}
team-ro-left-out = { $count ->
    [one] 1 from the team (read-only) was left out.
   *[other] { $count } from the team (read-only) were left out.
}
team-ro-connection = Read-only: copy it to your catalog to change it.
team-ro-group = Read-only: renaming, moving and deleting are up to who keeps the catalog.
team-copied-note = Copied from the team catalog { $team }.
team-conflict-title = Conflict in { $name }
team-conflict-text = You changed this connection and someone of the team { $team } did too, since the last sync.
team-conflict-mine = Your version
team-conflict-theirs = The team's
team-conflict-deleted = deleted
team-copy-to-mine = Copy to my catalog
team-use-theirs = Use the team's
team-keep-mine = Keep mine
team-menu-head = { $team }, read-only
team-copy-host = Copy host
team-copied-host = Copied: { $host }
team-view-data = View the data…
team-ro-menu-hint = To change it, copy it to your catalog.
team-copied-to-mine = { $name } copied to your catalog, in No group.
team-open-all = Open all ({ $count })
team-check-group = Check the group state ({ $count })
team-wall-group = Open the group wall
team-ro-short = Read-only.
team-rw-short = Can edit.
team-ro-group-hint = Renaming, moving and deleting are up to who keeps the catalog
team-rw-group-hint = Changes go to the team at the next sync
team-group-ro-hint = Read-only: comes from the team catalog
team-group-rw-hint = Team catalog: changes go to everyone at the sync
team-form-title = Team connection
team-form-ro = Read-only: comes from the team catalog { $team }. To change it, copy it to your catalog.
team-form-rw = Team catalog { $team }: what you save goes to everyone at the next sync. The password stays in your vault only.
settings-pane-connection = Connection
settings-reconnect = When the connection drops
settings-check-title = Machine state
settings-check-when = When
settings-check-manual-hint = Only when you ask: “Check all” in the “…” menu of the catalog or “Check state” in the group menu.
settings-check-what = What is tested
settings-check-what-text = It only opens and closes a TCP connection on the port of each checked service (through the jump host, if any). No data is sent.
settings-check-cost = Cost
settings-check-cost-text = { $count ->
    [0] No connection in the catalog.
    [one] 1 connection: about { $ports } port tests each check, up to { $parallel } at once.
   *[other] { $count } connections: about { $ports } port tests each check, up to { $parallel } at once.
}
settings-data-note = Groups, connections, tags, notes and commands. Passwords stay in the system vault, never in this file.
settings-open-folder = Open the folder
settings-export-toml = Export TOML…
settings-import-toml = Import TOML…
settings-import-other = Import from elsewhere
settings-import-ssh = Import from ~/.ssh/config…
settings-import-program = Import from another program…
settings-import-note = Shows a preview before importing. Passwords never come from the file.
settings-restore-button-title = Restore default settings
settings-layout-restore-title = Restore the default layout
settings-theme-import-toml = Import TOML theme…
settings-theme-custom-hint = Your theme: click to pick it and edit its colors
theme-copy-name = { $name } (copy)
theme-copy-name-n = { $name } (copy { $number })
settings-ui-scale = Interface size
settings-language-hint = The change applies right away.
settings-about-system = System
settings-privacy-title = No telemetry. { -app-name } sends no usage data.
settings-shortcut-search = Search action or key
settings-shortcut-none = No action with “{ $query }”.
settings-shortcut-back-to = Back to { $key }
settings-release-only = To release the keyboard, use one key alone among { $keys }.
settings-required = Fill in this field.
shortcut-settings = Settings
shortcut-detach = Move the tab to a window of its own
settings-pixels = px
# The terminal preview, cut at | into the parts painted in their colors.
settings-terminal-preview = admin@srv01|:|~|$ tail app.log  |WARN| |ERROR| |192.0.2.10
theme-editor-hex = Hex
theme-editor-preview-on = Online
settings-catalog-file = Catalog file
settings-team-title = Team catalogs
settings-about-files = Settings
settings-about-releases = Releases on GitHub
settings-about-third-party = Third-party licenses
settings-diagnostics-title = Diagnostics
