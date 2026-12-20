# catalog

## Start screen (catalog_view.rs)
catalog-search-hint = Search or connect to user@host
catalog-search-tooltip = Space-separated terms must all match; #linux looks only at tags. user@host, host or host:port offers to connect without saving.
catalog-clear-search = Clear the search
catalog-settings = Settings
catalog-more = Import, export, check and where the catalog is kept
catalog-import = Import TOML catalog…
catalog-export = Export catalog…
catalog-view = Grid with the last screen of each connection, or compact list
catalog-view-grid = Grid
catalog-view-list = List
catalog-tile-open = Open
catalog-tile-no-snapshot = No screen kept
catalog-tile-no-snapshot-note = The screen is kept when the session closes
catalog-tile-no-snapshot-short = no screen kept
catalog-tile-no-screen = terminal and files, no screen
catalog-tile-not-now = { $when }, not the screen now
catalog-tile-snapshot-hint = The grid shows the last screen kept, not the screen now
catalog-snapshot-today = screen from today { $time }
catalog-snapshot-yesterday = screen from yesterday { $time }
catalog-snapshot-day = screen from { $day } { $time }
catalog-new-connection = New connection
catalog-new-hint = New connection ({ $key })
catalog-all-connections = All connections
catalog-favorites = Favorites
catalog-recent = Recent
catalog-ungrouped = No group
catalog-ungrouped-hint = Connections outside any group
catalog-groups = Groups
catalog-rail-hint = Collapse the sidebar (Ctrl+B)
catalog-rail-open-hint = Open the sidebar (Ctrl+B)
catalog-count = { $count ->
    [1] 1 connection
   *[other] { $count } connections
}
catalog-shown-of-total = { $shown } of { $total }
catalog-connect-to = Connect to { $address } without saving
catalog-connect-to-note = nothing here is saved
catalog-quick-no-match = No catalog connection matches “{ $query }”. To keep it after getting in, use “Save to the catalog” in the session header.
catalog-nothing-found = No connection with “{ $query }”
catalog-nothing-found-hint = The search looks at name, host, group and tags. Several terms must all match; #tag looks only at tags.
catalog-empty-title = No connections here
catalog-empty-first = Add the first machine or bring in the ones already in your{" "}
catalog-empty-favorites = Star a connection to see it here.
catalog-empty-recent = Connections you open show up here.
catalog-empty-group = This group is empty. Add a connection to it or drag one here.
catalog-pick-all = Select every visible one (Ctrl+A)
catalog-sort-by = Sort by { $column }
catalog-column-name = Name
catalog-column-host = Host
catalog-column-group = Group
catalog-column-state = State
catalog-column-tags = Tags
catalog-column-services = Services
catalog-column-last-used = Last used
catalog-state-connected = Session open
catalog-state-connecting = Connecting
catalog-state-failed = Did not connect
catalog-last-now = now
catalog-last-minutes = { $count } min ago
catalog-last-hours = { $count } h ago
catalog-last-days = { $count ->
    [one] yesterday
   *[other] { $count } days ago
}
catalog-picked = { $count } selected
catalog-open-many = Open { $count }
catalog-clear-picked = Clear the selection (Esc)
catalog-favorite = Add to favorites
catalog-unfavorite = Remove from favorites
catalog-rename = Rename
catalog-group-color = Color…
catalog-group-view-only = Open in View only
catalog-group-view-only-parent = Inherited from the group above.
catalog-hint-search = Esc clears the search
catalog-status-picked = { $count } selected
catalog-status-found = { $shown } of { $total } with “{ $query }”
catalog-status-one = { $name } · { $host } · last opened { $last }
catalog-last-never = never
catalog-hint-many = Esc clears the selection · Delete deletes
catalog-hint-quick = Enter connects without saving · Esc clears the search
catalog-new-folder = New group
catalog-new-subfolder = New subgroup
catalog-delete-folder = Delete group…
catalog-open = Open
catalog-edit = Edit…
catalog-duplicate = Duplicate
catalog-move-to-folder = Move to group
catalog-delete = Delete…
catalog-root = No group
catalog-wordmark = { -app-name }

## Validation (catalog.rs)
catalog-missing-host = enter a host
catalog-missing-service = Check at least one service.
catalog-missing-ssh-user = enter the SSH user
catalog-invalid-port = invalid { $service } port: { $text }

## Connection editor (connection_form.rs)
catalog-form-new = New connection
catalog-form-edit = Edit connection
catalog-form-save = Save
catalog-form-cancel = Cancel
catalog-form-saved-hint = leave blank to keep the saved one
catalog-form-name = Name
catalog-form-host = Host
catalog-form-host-hint = 192.0.2.10, srv01.example.lan or user@host:port
catalog-form-tags = Tags
catalog-form-tags-hint = comma separated
catalog-form-port = Port
catalog-form-password = Password
catalog-form-tunnel-disabled = Unavailable: the tunnel uses the SSH connection; check SFTP or SSH in General. Without the tunnel, the screen is encrypted only if the VNC server uses VeNCrypt X509 or RSA-AES.
catalog-form-user = User
catalog-form-key-file = Private key
catalog-form-key-file-hint = optional; the SSH agent is tried first
catalog-form-passphrase = Key passphrase

## Quick connect and command line (form.rs)
form-usage = usage: { -app-name } [--ssh USER] [--ssh-port PORT] [--ssh-key FILE] [ADDRESS]
form-missing-value = { $option } needs a value
form-unknown-option = unknown option: { $arg }
form-extra-argument = extra argument: { $arg }
form-vnc-password = VNC password
form-ssh-port = SSH port

## VNC address (address.rs)
address-missing = enter an address
address-unclosed-bracket = IPv6 bracket not closed
address-empty-host = empty host
address-invalid-port = invalid port: { $port }
address-invalid-display = invalid display: { $display }
address-invalid = invalid address: { $input }

## Vault (vault.rs)
vault-error = system vault: { $error }
vault-error-unavailable = system vault unavailable ({ $error }); without Secret Service, create the local vault in Settings › Connection
local-vault-locked = local vault locked: type the master password in Settings › Connection
local-vault-wrong-password = wrong master password, or the local vault file was changed
local-vault-damaged = the local vault file could not be read
local-vault-replaced = the local vault was made again in another window: lock and unlock it with the new master password
local-vault-exists = a local vault already exists at { $path }
local-vault-random = the system gave no random numbers to seal the local vault
local-vault-no-folder = no configuration folder for the local vault

## Connection editor in sections
editor-pane-general = General
editor-pane-ssh = SSH and SFTP
editor-name-hint = Left empty, the host is used
editor-group = Group
editor-no-group = (no group)
editor-notes = Notes
editor-notes-hint = E.g.: restart only off peak
editor-services = Services of this machine
editor-service-sftp = files
editor-service-vnc = screen
editor-service-ssh = terminal
editor-detect-tunnel = The VNC port did not answer directly, but the screen may still open through the SSH tunnel; that only shows on connecting. If it does not open, the session goes on with the terminal and the files.
editor-detect-no-ssh = Without SSH this machine has neither SFTP nor a terminal: check only VNC.
editor-password-vault = It stays in the system vault. Left blank, the password is asked on connecting, with the choice to keep it or not.
editor-services-note = Each checked service becomes a session column and a section on the left. SFTP and the terminal share one SSH connection. Passwords stay in the system vault, never in the catalog.
editor-ssh-off = Check SSH or SFTP in General to use these fields.
editor-vnc-off = Check VNC in General to use these fields.
editor-auth = Authentication
editor-auth-key = Key
editor-auth-agent = SSH agent
editor-key-file = Key file
editor-key-passphrase = Key passphrase
editor-passphrase-hint = leave blank if the key has no passphrase
editor-agent-note = Uses the keys loaded in the system SSH agent (SSH_AUTH_SOCK). No password or key is stored in { -app-name }.
editor-tunnel = Tunnel
editor-view-only = Open in
editor-view-only-group = As the group
editor-view-only-control = Control
editor-view-only-on = View only
editor-tunnel-check = Carry the screen over SSH (recommended)
editor-tunnel-hint = The screen goes encrypted inside the SSH connection.
editor-missing-host = Enter the IP or the machine name.
editor-missing-key = Enter the key file.
editor-invalid-port = Invalid port: use 1 to 65535.
editor-unsaved = There are unsaved changes.
editor-discard = Discard
editor-keep-editing = Keep editing
editor-test = Test connection
editor-save-connect = Save and connect
editor-close = Close (Esc)
editor-test-missing-host = Enter the IP or the machine name to test.
editor-test-testing = testing…
editor-test-answered = answered, { $server }
editor-test-tunnel = through the tunnel: tested on connect
editor-test-closed = port closed
editor-test-timeout = no answer in { $seconds } s
editor-test-silent = connected, but no greeting
editor-test-no-host = host not found
editor-test-not-service = answered, but it is not { $service }
editor-test-no-security = answered, { $server }, but offers no authentication { -app-name } uses (types { $types })
editor-test-refused = answered, { $server }, but refused: { $reason }
editor-test-cut = answered, { $server }, but closed the connection during negotiation
editor-key-file-hint = ~/.ssh/id_ed25519
catalog-via-hint = Goes through the jump { $label } ({ $host }:{ $port })
catalog-via-tile = Goes through the jump { $label }
editor-pane-ports = Ports
editor-jump = Jump host
editor-jump-direct = None: direct connection
editor-jump-other = Other: user@host:port
editor-jump-invalid = Use user@host:port.
editor-jump-other-hint = user@host:port
editor-jump-hint-catalog = Jump login: the one of { $name }. SSH, SFTP and the VNC tunnel go through it; if it drops, the session drops too.
editor-jump-hint-other = The jump logs in with the SSH agent or the keys in ~/.ssh.
editor-tunnel-hint-jump = The screen travels encrypted in the SSH connection, through the jump.
editor-ports-note = Forwards go through the SSH connection and the jump, if any. Those checked in “On connect” start by themselves; the others, from the Ports button of the session.
editor-forwards-empty = None. E.g.: Local -L 15432 → 127.0.0.1:5432 to reach the server's PostgreSQL from here.
editor-forwards-legend = Local -L: the listening port is on this computer and the target is seen from the server. Remote -R: the other way round.
editor-forward-add = Forward
editor-forward-type = Type
editor-forward-listen = Listen
editor-forward-host = Target
editor-forward-auto = On connect
editor-forward-start = Start
editor-forward-local = Local -L
editor-forward-remote = Remote -R
editor-forward-remove = Remove forward { $number }
editor-forward-invalid = Forward { $number }: fill in the listening port, the target and the port (1 to 65535).

## Import from another program and Several connections
catalog-import-other = Import from another program…
catalog-import-ssh = Import from ~/.ssh/config…
catalog-bulk = Several connections…
import-title = Import from another program
import-step-source = Source
import-step-columns = Columns
import-step-preview = Preview
import-step-summary = Summary
import-source-ssh-config = ~/.ssh/config
import-source-ssh-config-what = OpenSSH hosts
import-source-remmina = Remmina
import-source-remmina-what = .remmina files
import-source-mremoteng = mRemoteNG
import-source-mremoteng-what = confCons.xml
import-source-putty = PuTTY
import-source-putty-what = saved sessions
import-source-mobaxterm = MobaXterm
import-source-mobaxterm-what = MobaXterm.ini or .mxtsessions
import-source-csv = CSV spreadsheet
import-source-csv-what = one row per machine
import-from-ssh-config = from ~/.ssh/config
import-from-remmina = from Remmina
import-from-mremoteng = from mRemoteNG
import-from-putty = from PuTTY
import-from-mobaxterm = from MobaXterm
import-from-csv = from the CSV spreadsheet
import-path = File or folder
import-path-hint = Default path to read { $from }. Nothing is written before the preview.
import-template = Download CSV template
import-template-saved = Template saved to { $path }.
import-next-columns = Next: columns
import-next-preview = Next: preview
import-back = Back
import-columns-note = Tell what each column of the spreadsheet is. Separator found: { $separator }; { $count ->
    [one] 1 row
   *[other] { $count } rows
} after the header.
import-columns-need-host = Pick the column that holds the host.
import-field-ignore = (ignore)
import-field-name = Name
import-field-host = Host
import-field-port = Port
import-field-user = User
import-field-group = Group
import-field-tags = Tags
import-field-services = Services
import-read-note = { $total ->
    [one] 1 entry read
   *[other] { $total } entries read
} from { $path }: { $new } new, { $duplicates } already in the catalog, { $ignored } ignored.
import-destination = Groups in
import-top = Top of the catalog
import-duplicates = Duplicates
import-dup-skip = Skip
import-dup-update = Update
import-dup-copy = Import as a copy
import-dup-all-skip = Skip all
import-dup-all-update = Update all
import-dup-all-copy = Import all as copies
import-merged = joined SSH and VNC
import-new = new
import-row-check = Import { $name }
import-new-group = (new)
import-exists = already there
import-exists-hint = Already there: { $name } (same host and port)
import-ignored = Ignored ({ $count })
import-why-unsupported = { $protocol } is not supported: { -app-name } opens VNC, SSH and SFTP.
import-why-wildcard = Wildcard: applies to several hosts, not a machine.
import-why-defaults = PuTTY default settings, not a machine.
import-why-no-host = No address.
import-passwords = Passwords are not imported: they are asked when connecting and kept in the vault.
import-run = Import { $count }
import-done-added = { $count ->
    [one] 1 connection imported
   *[other] { $count } connections imported
} in { $groups }
import-done-updated = { $count } updated
import-done-skipped = { $count } skipped (duplicate or unchecked)
import-done-ignored = { $count } ignored (RDP, Telnet and others without support)
import-undo = Undo the import
import-show = Show the imported
import-copy-name = { $name } (imported)
import-notes = Imported { $from }.
import-read-failed = Could not read: { $error }
import-nothing = No entry found in { $path }.
import-mremoteng-encrypted = the file is fully encrypted; in mRemoteNG turn off “Encrypt complete connection file” and save again
import-undone = Import undone.
import-applied = { $added ->
    [one] 1 connection imported
   *[other] { $added } connections imported
}{ $updated ->
    [0] {""}
    [one] {" "}and 1 updated
   *[other] {" "}and { $updated } updated
} { $from }.
bulk-title = Several connections
bulk-range = IP range
bulk-to = to
bulk-name = Name
bulk-start = {"{n}"} starts at
bulk-group = Group
bulk-services = Services
bulk-user = User
bulk-user-hint = password asked when connecting
bulk-tags = Tags
bulk-tags-hint = comma separated
bulk-error-network = Use two IPs of the same /24 network, as 192.0.2.201 and 192.0.2.220.
bulk-error-order = The last IP must come after the first.
bulk-error-too-many = At most 254 connections at once.
bulk-error-service = Check at least one service.
bulk-summary = { $total ->
    [1] 1 address
   *[other] { $total } addresses
}: { $new ->
    [1] 1 new connection
   *[other] { $new } new connections
}{ $duplicates ->
    [0] {""}
    [1] , 1 already in the catalog is left out
   *[other] , { $duplicates } already in the catalog are left out
}.
bulk-exists = already there: { $name }
bulk-create = Create { $count }
bulk-created = { $count ->
    [one] 1 connection created
   *[other] { $count } connections created
} in { $group }.
catalog-state-checking = Checking
catalog-state-up = Up
catalog-state-ssh-only = Only SSH answers
catalog-state-down = Down
catalog-state-unchecked = Not checked
catalog-state-filter = State:
catalog-state-filter-hint = Filter by state: { $state }
catalog-state-show = Show
catalog-state-all = All states
catalog-state-all-short = all
catalog-state-up-short = up
catalog-state-ssh-short = SSH only
catalog-state-down-short = down
catalog-state-unchecked-short = not checked
catalog-check-all = Check all
catalog-check-all-hint = Tests the ports of every connection, up to { $max } at a time
catalog-check-all-title = Check { $count } connections?
catalog-check-all-text = Opens and closes a TCP connection to each machine of the catalog, up to { $max } at a time. No data is sent.
catalog-check-all-yes = Check { $count }
catalog-check-screens = Check all and update the pictures
catalog-check-screen = Check and update the picture
catalog-check-group-screens = Check and update the pictures ({ $count })
catalog-check-screens-text = Each VNC screen that answers opens a read-only session to keep the picture of its card. A screen that fails keeps its previous picture.
catalog-check-group = Check state
catalog-check-group-hint = Tests the ports of each connection in this group, up to { $max } at a time
catalog-check-progress = Checking { $done } of { $total }, up to { $max } at a time
catalog-check-cancel = Cancel
catalog-checked-at = Checked at { $time }
catalog-sum-up = { $count } up
catalog-sum-ssh = { $count } SSH only
catalog-sum-down = { $count } down
## Catálogo como o mockup
catalog-connect-before = Connect to{" "}
catalog-connect-after = {" "}without saving
catalog-connect-key = Enter
catalog-empty-filter = No connection in this state. Change the state filter to see the others.
catalog-found-elsewhere = { $count ->
    [one] 1 connection with this text is outside this filter, in another group or state.
   *[other] { $count } connections with this text are outside this filter, in other groups or states.
}
catalog-see-elsewhere = { $count ->
    [one] See 1 in the whole catalog
   *[other] See { $count } in the whole catalog
}
catalog-services-hint = What the three bars mean
catalog-services-legend = Three bars, always in the order SFTP · VNC · SSH. Full: the connection has the service. Outline: it has not.
catalog-services-all = SFTP, VNC and SSH
catalog-services-no-screen = SFTP and SSH, no screen
catalog-services-screen = VNC only (screen)
catalog-services-text = Services, in the order of the bars: SFTP { $sftp }, VNC { $vnc }, SSH { $ssh }
catalog-service-yes = yes
catalog-service-no = no
catalog-hint-open = Enter opens
catalog-hint-edit = { $key } edits
catalog-hint-find = { $key } searches or connects
catalog-hint-help = { $key } shortcuts
catalog-delete-folder-hint = { $count ->
    [one] It has 1 connection, which goes
   *[other] It has { $count } connections, which go
} to the group you choose
catalog-move-to-group = Move to group
catalog-move-many = Move { $count } to
catalog-move-search = Search groups
catalog-move-none = No group found
catalog-key-enter = Enter
catalog-key-delete = Delete
catalog-check-cancel-menu = Cancel the check
catalog-where = Where the catalog is kept
catalog-where-failed = The catalog folder did not open ({ $error }). The catalog is kept in { $path }.
catalog-where-nowhere = No configuration folder: the catalog is not saved.
catalog-new-one = One connection
catalog-new-other = Several connections or import
catalog-term-tag = tag
catalog-term-tag-hint = Only in the tags
catalog-term-hint = Name, host, group or tag
catalog-term-drop = Take this term out
catalog-groups-drop-hint = Drop here to take out of the group
catalog-group-rename-hint = Double click or F2 renames
catalog-group-name-hint = Group name
catalog-group-name-slash = The group name cannot have a /.
catalog-group-exists = The group { $name } already exists.
catalog-settings-hint = Settings ({ $key })
catalog-has-notes = Has notes
catalog-tile-last = last use { $when }
catalog-batch-more = Tags and favorites
catalog-check-picked-hint = Checks the whole group { $group }
catalog-tags = Tags…
catalog-tags-title = { $count ->
    [one] Tags of 1 connection
   *[other] Tags of { $count } connections
}
catalog-tags-add = Add
catalog-tags-remove = Take from all
catalog-tags-count = { $with } of { $total }
catalog-tags-apply = Apply
catalog-tags-changed = { $count ->
    [one] Tags of 1 connection updated.
   *[other] Tags of { $count } connections updated.
}
catalog-moved-one = { $name } moved to { $folder }.
catalog-moved-out = { $name } is in no group now.
catalog-color-changed = Color of { $group } changed.
catalog-group-deleted-moved = Group { $name } deleted; { $count ->
    [one] 1 connection went
   *[other] { $count } connections went
} to { $folder }.
catalog-delete-group-title = Delete group
catalog-delete-group-title-named = Delete { $name }
catalog-delete-group-empty = Delete the group “{ $name }”? It is empty.
catalog-delete-group-has = The group has { $count ->
    [one] 1 connection
   *[other] { $count } connections
}.
catalog-delete-group-has-subgroups = The group has { $count ->
    [one] 1 connection
   *[other] { $count } connections
} and { $subgroups ->
    [one] 1 subgroup
   *[other] { $subgroups } subgroups
}, which go with it.
catalog-delete-group-move-to = Move to
catalog-delete-group-undo = It can be undone right after, from the notice or with Ctrl+Z.
catalog-delete-group-confirm = Delete
catalog-delete-group-confirm-move = Delete and move { $count }
catalog-open-many-title = Open { $count } connections?
catalog-open-many-text = { $count } sessions will open, { $batch } connecting at a time. The notice in the status bar shows the progress and has "Stop".
catalog-open-many-yes = Open { $count }
catalog-down-title = { $name } was down
catalog-down-title-many = { $count } were down
catalog-down-port = port { $port }
catalog-down-and = {" "}and{" "}
catalog-down-one-before = In the check of { $time }, { $ports } of{" "}
catalog-down-one-after = { $count ->
   *[other] {" "}did not answer.
}
catalog-down-many = In the last check these did not answer: { $names }.
catalog-down-wait = {" "}Connecting now should take { $seconds } s and fail.
catalog-down-checking = Checking { $count ->
    [one] 1 connection
   *[other] { $count } connections
}…
catalog-down-still = { $count ->
    [one] It is
   *[other] They are
} still down at { $time }: { $names }.
catalog-down-recheck = Check again
catalog-down-open-up = { $count ->
    [one] Open only the one that is up
   *[other] Open only the { $count } that are up
}
catalog-down-try = Try anyway
catalog-form-copy = Edit the copy
color-title = Color of { $group }
color-area = Saturation and brightness
color-area-hint = Arrows: left and right change the saturation; up and down, the brightness
color-hue = Hue
color-hex = Hexadecimal
color-hex-hint = Use 6 hexadecimal digits, as #2f6f6b.
color-suggestions = Suggestions
color-suggestion = Suggestion { $color }
color-where = Where the color shows (at least 3:1 for a marker)
color-on-side-light = Sidebar, light theme
color-on-side-dark = Sidebar, dark theme
color-on-section-light = Catalog section, light
color-on-section-dark = Catalog section, dark
color-ratio = { $whole }.{ $tenth }:1
color-below = { $ratio } · below 3:1; suggestion
color-text-over = Text over the color
color-text-chosen = { $color }, { $ratio } (chosen by itself)
color-black = black
color-white = white
color-use = Use this color
sheet-title = Keyboard shortcuts
sheet-help = Shortcut sheet
sheet-group-vnc = VNC screen
sheet-release = Release the captured keyboard
sheet-group-fixed = Fixed
sheet-fixed-arrows-key = Arrows, Home and End
sheet-fixed-arrows = Walk the catalog and the group tree
sheet-fixed-enter = Open the selected one
sheet-fixed-esc = Close a window or menu; clear the selection and the search
sheet-fixed-delete = Delete the selected one
sheet-fixed-numbers-key = Ctrl+1 to Ctrl+9
sheet-fixed-numbers = Go to session N (hold Ctrl to see the number)
sheet-fixed-click-key = Ctrl+click and Shift+click
sheet-fixed-click = Add to the selection and select a range
sheet-fixed-find = Search the terminal history
sheet-fixed-ip-key = Ctrl+click on an IP
sheet-fixed-ip = Quick connection to that host, in the terminal
sheet-group-services = Services symbol
sheet-about = About { -app-name }
sheet-guide = How to use
sheet-guide-url = https://github.com/lucaswotta/trinect/blob/main/docs/how-to-use.md
sheet-change = Change the shortcuts…
catalog-open-screen = Open only the screen
catalog-open-terminal = Open only the terminal
catalog-open-files = Open only the files
catalog-empty-first-end = .
## Importar do ~/.ssh/config (ssh_import_view.rs)
ssh-import-title = Import from ~/.ssh/config
ssh-import-note = Read from ~/.ssh/config. The connections come in with SSH and SFTP checked; a password never comes from the file.
ssh-import-group = Destination group
ssh-import-group-default = Imported from SSH
ssh-import-run = Import { $count }
ssh-import-known = Already in the catalog as { $name }.
ssh-import-source = ~/.ssh/config
ssh-import-done = { $count ->
    [1] 1 connection imported
   *[other] { $count } connections imported
} to { $group }.
catalog-inherit-credentials = Use the group credentials
catalog-inherit-credentials-hint = The SSH login, and the SSH and VNC passwords they lack, come from the default credentials of their groups.
catalog-inherit-credentials-done = { $count ->
    [0] The picked connections already use the group credentials.
    [one] 1 connection now uses the group credentials.
   *[other] { $count } connections now use the group credentials.
}
group-credential-menu = Group default credentials…
group-credential-title = Default credentials of { $group }
group-credential-note = They apply to the connections that inherit, in this group and its subgroups. Each connection can override them.
group-credential-count = { $count ->
    [one] 1 connection inherits.
   *[other] { $count } connections inherit.
}
group-credential-password-hint = kept in the system vault
group-credential-agent = Uses the keys loaded in the system SSH agent.
group-credential-vnc-password = VNC password
group-credential-vnc-note = Used by the connections that inherit and have no VNC password of their own. Blank keeps the saved one.
group-credential-forwards = Forwards
group-credential-forwards-hint = -L 15432 → 127.0.0.1:5432
group-credential-forwards-note = One per line. They apply to every connection in the group and its subgroups, besides each one's own forwards, and start on connect.
group-credential-forward-invalid = Line { $line }: use -L or -R, the listening port and target:port (1 to 65535).
group-credential-no-jump = None
group-credential-remove = Remove
group-credential-saved = Default credentials saved. { $count ->
    [0] No connection inherits them.
    [one] 1 connection inherits them.
   *[other] { $count } connections inherit them.
}
group-credential-removed = Default credentials removed; the connections use their own.
editor-inherit-from = Inherited from{" "}
editor-inherit-own = Own credential; { $group } has default credentials.
editor-inherit-override = Override
editor-inherit-back = Inherit again
editor-inherit-password = password in the vault
editor-inherit-key = key { $path }
editor-inherit-agent = SSH agent
editor-inherit-via = via { $name }
editor-vnc-inherit = Inherit the credentials of { $group }
editor-vnc-user-hint = only if the server asks for one (RealVNC with system login, a macOS account in Screen Sharing, UltraVNC with MS-Logon, the latter only through an SSH tunnel)
editor-vnc-ca = CA certificate
editor-vnc-ca-hint = PEM file, only for VeNCrypt X509 servers
editor-vnc-inherited = Blank uses the VNC password of { $group }, if it has one.
editor-vnc-own = Does not inherit: { $group } has default credentials.
editor-key-pick = Choose…
editor-key-pick-none = No key with a .pub in ~/.ssh
import-separator-semicolon = semicolon
import-separator-comma = comma
import-separator-tab = tab
import-destination-hint = Each folder of the source becomes a group in here; a group of yours with the same name is reused
import-ignored-show = Show the entries
import-passwords-legend = Passwords
import-done-no-passwords = No password imported: asked when connecting
bulk-credential = Credential
