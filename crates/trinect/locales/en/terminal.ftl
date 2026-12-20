# terminal
terminal-tab-title = { $number } { $title }
terminal-tab-closed = { $title } (closed)
terminal-close-tab = Close the terminal
terminal-new-tab = New terminal on the same connection
terminal-log = Log
terminal-log-recording = Recording to { $path }. Click to stop.
terminal-log-hint = Record the output of this terminal to a text file
terminal-search = search
terminal-search-shortcut = Ctrl+Shift+F
terminal-no-tabs = Use + in the bar to open one.
terminal-opening = Opening the terminal…
terminal-no-log-dir = no data folder for the log
terminal-log-not-created = log not created in { $dir }: { $error }
terminal-log-interrupted = Log stopped ({ $path }): { $error }
terminal-log-header = # { -app-name }: { $name }, started { $stamp } UTC
terminal-not-opened = Terminal not opened: { $error }
terminal-connection-lost = Connection lost: { $error }
terminal-shell-exited-code = Shell exited (code { $code })
terminal-shell-exited = Shell exited
terminal-link-hint-url = Ctrl+click opens { $url } in the browser
terminal-link-hint-host = Ctrl+click offers a quick connection to { $host }
terminal-search-hint = Search history
terminal-search-previous = Previous (Shift+Enter)
terminal-search-next = Next (Enter)
terminal-search-close = Close search (Esc)
terminal-search-not-found = no matches
terminal-quick-connect = Quick connection to { $host }
terminal-copy = Copy
terminal-more-tabs = { $count ->
    [one] 1 more terminal
   *[other] { $count } more terminals
}

## Run on several machines
multi-title = Run on several machines
multi-group-menu = Run on several…
multi-session-lost = dropped
multi-step-targets = Targets
multi-step-command = Command
multi-step-review = Review
multi-step-result = Result
multi-pick-in = Pick from
multi-source-sessions = Open sessions
multi-source-groups = Groups
multi-all-open = All open
multi-all-groups = All in the groups
multi-groups-filter = Filter groups
multi-groups-all = Mark all
multi-groups-none = Unmark all
multi-groups-marked = { $count ->
    [0] no group marked
    [one] 1 group marked
   *[other] { $count } groups marked
}
multi-none = None
multi-no-ssh = No connection with SSH here.
multi-picked = { $count ->
    [0] No machine picked
    [one] 1 machine picked
   *[other] { $count } machines picked
}
multi-picked-outside = , { $count } outside this list
multi-only-ssh = . Only connections with SSH are listed.
multi-ended-hint = The session { $reason }: it is left out
multi-channel-note = The command runs on a channel of its own on each machine; it does not touch the terminal of any open session.
multi-placeholder = E.g.: df -h /
multi-danger-note = sudo, rm, reboot and the like ask for confirmation in the review.
multi-danger-bold = Dangerous command: has{" "}
multi-danger-step2 = . In the review, you will type the number of machines to confirm.
multi-danger-review = . It can stop services, erase data or restart the machines.
multi-saved = Saved commands
multi-next-command = Next: command
multi-next-review = Next: review
multi-run = { $count ->
    [one] Run on 1 machine
   *[other] Run on { $count } machines
}
multi-back = Back
multi-other-command = Another command
multi-review-run = Will run{" "}
multi-review-as = {" "}as{" "}
multi-review-on = {" "}on{" "}
multi-review-names-more = { $names } and { $count } more
multi-review-show-all = See all
multi-review-hide-all = Hide the list
multi-trust-new-keys = Accept and record the host keys of machines never reached, for this run only
multi-trust-new-keys-hint = The "New host key" setting does not change. Each recorded key goes to the log; a key that differs from the recorded one still blocks.
multi-machines = { $count ->
    [one] 1 machine
   *[other] { $count } machines
}
multi-order = Order
multi-serial = In series
multi-parallel = In parallel
multi-stop-on-fail = Stop at the first failure
multi-timeout = Time limit per machine
multi-serial-hint = One machine at a time, in the order of the list.
multi-parallel-hint = All at once, up to { $max } at a time; a failure stops none of the others.
multi-confirm = Confirm
multi-type-count = Type { $count }
multi-type-hint = Type { $count }, the number of machines, to enable the button.
multi-sudo-legend = sudo password
multi-sudo-password = Password
multi-nopasswd = The machines ask for no password (NOPASSWD)
multi-sudo-hint = Answered on each machine only when sudo asks, as { $users }. Never kept.
multi-mode-serial = in series
multi-mode-parallel = in parallel
multi-waiting = waiting
multi-connecting = connecting
multi-running = running
multi-ok = exit 0
multi-failed-code = failed, exit { $code }
multi-failed-nocode = failed, no exit status
multi-failed-timeout = failed, timed out
multi-interrupted = interrupted, may have gone on in the machine
multi-output-cut = Output cut: the first { $kb } KB were left out.
multi-skipped = not run
multi-show-output = Show the output
multi-hide-output = Hide the output
multi-progress = Running: { $done } of { $total } done.
multi-summary = { $ok } ok, { $failed } failed
multi-summary-skipped = , { $count } not run
multi-retry = Retry the failed ones
multi-copy-report = Copy report
multi-report-copied = Report copied: one line per machine with output and time.
multi-stop-question = { $count ->
    [one] 1 machine is still running. Stop?
   *[other] { $count } machines are still running. Stop?
}
multi-keep-running = Keep running
multi-stop = Stop
multi-no-ssh-login = The connection has no SSH login.
multi-kind = What to do
multi-kind-command = Run a command
multi-kind-fetch = Download a file
multi-fetch-note = The path goes through the shell of each machine: $(date +%F) or * reach the log of the day. Every file found is downloaded.
multi-fetch-placeholder = E.g.: /var/log/pdv/$(date +%Y%m%d).log
multi-fetch-to = Download to
multi-fetch-pick = Pick folder…
multi-fetch-layout = Each machine writes to <group>/<name>/ in the folder, with the SHA-256 of each file in the result; a file already there stays, and the new one gets a number.
multi-fetch-run = { $count ->
    [one] Download from 1 machine
   *[other] Download from { $count } machines
}
multi-fetch-none = No file at { $path }.
multi-review-fetch = Will download{" "}
multi-review-fetch-to = To { $folder }, in a <group>/<name> folder per machine.
multi-error-with-vault = { $error } ({ $vault })
terminal-commands = Commands
terminal-commands-hint = Saved commands
terminal-commands-all = All connections
terminal-commands-paste = pastes: { $command }
terminal-commands-paste-hint = Pastes at the prompt without running: { $command }
terminal-commands-none = No commands for this connection.
terminal-commands-edit = Edit commands…
terminal-multi = On several…
terminal-multi-hint = Run a command on several machines, with a review before sending
terminal-confirm-title = Confirm the command
terminal-confirm-question = Run { $command } on { $name }?
terminal-confirm-marked = This command is marked to ask for confirmation.
terminal-confirm-contains = Contains{" "}
terminal-confirm-danger = : it may stop the service, delete data or restart the machine.
terminal-confirm-run = Run on { $name }
terminal-tab-shell = shell
terminal-tab-hint = Terminal { $number }: { $title }
terminal-column-more = More actions of this column
terminal-log-recording-label = Recording
terminal-log-start = Record log
terminal-log-stop = Stop recording the log
terminal-log-saved = Log saved to { $path }
terminal-search-button = Search the history ({ $key })
terminal-no-tabs-title = No terminal open
terminal-search-placeholder = Search the history of this terminal
terminal-search-count = { $index } of { $total }
terminal-paste = Paste
terminal-select-all = Select all
terminal-clear = Clear
terminal-log-start-menu = Record log
ssh-error-key = key: { $error }
ssh-error-key-needs-passphrase = the private key needs a passphrase
ssh-error-timeout = timed out connecting to { $address }
ssh-error-host-key-changed = the host key of { $host } changed: offered { $offered }, recorded { $recorded }; connection refused
ssh-error-host-key-rejected = host key of { $host } refused
ssh-error-host-certificate = host certificates are not supported
ssh-error-no-known-hosts = no known_hosts file: set HOME or APPDATA
ssh-error-refused = the server refused to open { $what }
ssh-error-jump = jump { $via }: { $error }
ssh-error-port-in-use = port { $port } already in use
ssh-error-auth-failed = authentication refused for { $user }; tried: { $tried }
ssh-attempt-agent-not-set = SSH_AUTH_SOCK not set
ssh-attempt-agent-unavailable = agent unavailable ({ $reason })
ssh-attempt-key-unreadable = key { $path } not read: { $reason }
ssh-attempt-key-refused = key { $path } refused
ssh-attempt-password-refused = password refused
ssh-attempt-keyboard-interactive-refused = keyboard-interactive refused
ssh-attempt-agent-keys-refused = no agent key accepted
ssh-attempt-ended-by-server = the server closed the connection: too many attempts (MaxAuthTries)
ssh-attempt-no-credentials = no credentials given
