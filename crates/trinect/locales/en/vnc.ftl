# vnc
vnc-retrying = Trying again…
vnc-font-not-read = font { $path } not read: { $error }
vnc-username-required = the server asks for a user name and password. Fill in the user under Edit > VNC
vnc-proprietary-security = the server only accepts RealVNC's own authentication (types { $types }), which { -app-name } does not implement. Turn on “VNC password” in RealVNC Server's authentication or open it in RealVNC Viewer
vnc-server-key-rejected = RSA key of VNC server { $host } turned down
vnc-server-key-changed = the RSA key of VNC server { $host } changed since the last connection; connection refused
vnc-server-key-untrusted = the RSA key of the VNC server changed during the session; connection closed
vnc-cut-text-too-long = The remote machine copied { $size } MB of text, more than the 1 MB the clipboard takes from VNC. The local clipboard kept what it had.
vnc-error-connection-refused = the machine refused the connection: no VNC server listens on this port. Check the VNC port under Edit > VNC
vnc-error-closed = the VNC server closed the connection
vnc-error-io = connection error: { $error }
vnc-error-not-rfb = the service on this port is not a VNC server (it answered “{ $greeting }”). Check the VNC port under Edit > VNC
vnc-error-refused = the VNC server refused the connection: { $reason }
vnc-error-no-security = the server offers no authentication { -app-name } supports (types { $types })
vnc-error-password-required = the server asks for a password. Save the VNC password under Edit > VNC
vnc-error-auth-failed = VNC password refused
vnc-error-auth-failed-reason = the server refused the login: { $reason }
vnc-error-credential-too-long = the VNC user name or password is too long for the server's security type: RSA-AES takes up to 255 bytes each, MS-Logon II up to 255 bytes of user name and 63 of password, Apple Remote Desktop up to 63 each
vnc-error-tls = TLS failure: { $detail }
vnc-error-ca-required = the server only accepts VeNCrypt with an X509 certificate. Fill in the CA certificate under Edit > VNC
vnc-error-invalid-ca = the CA certificate set under Edit > VNC could not be read: { $detail }
vnc-error-certificate-rejected = the server certificate is not signed by the configured CA or is for another name ({ $detail }); connection refused
vnc-error-plain-without-ca = the server only offers TLSPlain, which would send the password to a server whose certificate is not checked. Fill in the CA certificate under Edit > VNC to use X509Plain
vnc-error-anonymous-tls = the server asks for anonymous TLS for { $subtype }, which { -app-name } does not implement. Give the server an X509 certificate and fill in its CA under Edit > VNC, or use the SSH tunnel
vnc-error-timeout = the VNC server stopped responding
vnc-error-protocol = the VNC server sent data outside the protocol ({ $detail })
vnc-error-rsa-aes-withdrawn = the server, whose RSA-AES key is saved, no longer offers RSA-AES (it offered types { $types }); someone may be answering in its place, and no password was sent. If the change on the server was intended, remove its key under Settings > Saved host keys
vnc-error-encryption-withdrawn = on reconnecting, the server no longer offered the encrypted security the session opened with; someone may be answering in its place. The session was closed without sending the password
vnc-error-ms-logon-without-tunnel = the server only offers MS-Logon II, whose key exchange lets anyone in the path read the Windows account. Connect through an SSH tunnel to use it; nothing was sent
# wall
wall-batch = Open in the wall
wall-batch-hint = Watch the screens live, up to { $max }
wall-no-vnc = None of the picked ones has a screen (VNC).
wall-already-in = Those screens are already on the wall.
wall-down-at = down at { $at }
wall-ask-title = Open in the wall
wall-ask-add-title = Add to the wall
wall-ask-note = Each checked screen opens a live VNC connection, view only. Everything disconnects when the wall closes. The wall shows up to { $max } screens.
wall-ask-note-add = Each checked screen opens a live VNC connection, view only. Everything disconnects when the wall closes. { $room } more fit (limit { $max }).
wall-ask-filter = Filter by name, address or tag
wall-ask-no-match = No screen matches this filter.
wall-ask-check-all = Check all
wall-ask-check-all-hint = Checks the shown ones, in order, up to the limit of { $max } screens
wall-ask-check-up = Only the ones up
wall-ask-check-up-hint = Checks only the ones that answered at the last check
wall-ask-range-hint = Shift+click checks or unchecks the range since the last click
wall-ask-uncheck-all = Uncheck all
wall-ask-uncheck-all-hint = Unchecks the shown ones
wall-ask-limited = Not all fit: the first ones are checked up to the limit of { $max } screens.
wall-ask-skipped = { $count ->
    [one] 1 without a screen (SSH only) or already on the wall was left out.
   *[other] { $count } without a screen (SSH only) or already on the wall were left out.
}
wall-ask-over = { $total } screens go past the limit of { $max }. Uncheck { $extra }.
wall-ask-cost = { $total ->
    [one] 1 connection open
   *[other] { $total } connections open
} at the same time, { $rate } frame/s each: about { $kb } KB/s of network.
wall-ask-down = { $count ->
    [one] 1 checked was down or did not connect: its screen may show “No response”.
   *[other] { $count } checked were down or did not connect: their screens may show “No response”.
}
wall-ask-open-none = Open
wall-ask-open = Open { $count ->
    [one] 1 screen
   *[other] { $count } screens
}
wall-ask-add = Add { $count ->
    [one] 1 screen
   *[other] { $count } screens
}
wall-half = 0.5
wall-rate = { $rate } frame/s
wall-rate-label = Rate
wall-head-summary = { $summary } · limit { $max }
wall-head-hint = Each screen is a VNC connection open only to watch
wall-cost-short = about { $kb } KB/s
wall-cost-hint = Estimate with an average JPEG of { $kb } KB per frame
wall-cost-total = about { $kb } KB/s, { $total } KB/s across all walls
wall-name = Wall { $number }
wall-ask-target = Destination
wall-ask-target-new = New wall
wall-ask-target-open = { $name }, { $room } more fit
wall-add-screen = Screen
wall-add-title = Add to the wall
wall-all-in = Every screen is already on the wall.
wall-full = The wall is at its limit of { $max } screens
wall-close = Close the wall
wall-close-hint = { $count ->
    [one] Disconnects the screen
   *[other] Disconnects the { $count } screens
}
wall-closed = Wall closed: { $count ->
    [one] 1 screen disconnected.
   *[other] { $count } screens disconnected.
}
wall-screens = { $count ->
    [one] 1 screen
   *[other] { $count } screens
}
wall-live-count = { $count } live
wall-connecting-count = { $count } connecting
wall-failed-count = { $count } failed
wall-tab = { $name } · { $count }
wall-tab-hint = { $name }: { $summary }
wall-tab-close = { $count ->
    [one] Close the wall and disconnect the screen
   *[other] Close the wall and disconnect the { $count } screens
}
wall-status = { $name }: { $summary }
wall-state-connecting = Connecting
wall-state-live = Live · { $rate } f/s
wall-state-failed = Failed
wall-connecting = Connecting…
wall-reason-vnc-no-reply = VNC server not answering
wall-reason-closed = Connection closed by the VNC server
wall-reason-password-missing = No VNC password saved
wall-reason-password-refused = VNC password refused
wall-reason-group-password-refused = Group VNC password refused
wall-reason-ssh-login = SSH login refused
wall-reason-host-key = Host key refused or changed
wall-reason-no-route = No route to the host
wall-reason-other = Could not connect
wall-retry-in = Trying again in { $seconds } s ({ $attempt } of { $max })
wall-retry = Try again
wall-cell-hint = { $name } · { $host } · double click opens the full session
wall-focus = Enlarge in the wall
wall-unfocus = Back to the wall
wall-open = Open the full session of { $name } (double click)
wall-remove = Take { $name } off the wall (disconnects this screen)
wall-ssh-error = SSH: { $error }
wall-closed-by-server = Connection closed by the server
wall-error-with-vault = { $error } ({ $vault })

vnc-files-hint = Files of the remote computer: send and download over VNC
vnc-files-menu = Files of the remote computer
vnc-files-title = Files
vnc-files-title-via = Files ({ $channel })
vnc-files-close = Close the files panel
vnc-files-unsupported = This VNC server does not take files. Only UltraVNC and TightVNC move files over VNC; for the others, use the SFTP of an SSH connection.
vnc-files-refused = The VNC server has file transfer turned off, or the session logged in view only. Turn transfer on in the server's options or use the SFTP of an SSH connection.
vnc-files-no-folders = { $count ->
    [one] The folder { $name } was not sent: VNC sends files, not folders. Use SFTP for folders.
   *[other] { $count } folders were not sent: VNC sends files, not folders. Use SFTP for folders.
}
vnc-files-drop = Drop to send to { $folder }
vnc-files-drop-sftp = Drop to send over SFTP to { $folder }
vnc-files-via-sftp = This VNC server does not take files. What is dropped or pasted on the screen goes over the SFTP of this connection to { $folder }.
vnc-files-send = Send files…
vnc-files-send-hint = Files can also be dragged onto the screen or pasted with Ctrl+V
vnc-files-send-title = Send to { $folder }
vnc-files-up = Up one folder
vnc-files-refresh = Refresh
vnc-files-home = the server's Desktop
vnc-files-drives = Drives
vnc-files-empty = Empty folder
vnc-files-list-failed = Could not open the folder: { $error }
vnc-files-open-hint = Open the folder
vnc-files-download-hint = Download to the downloads folder
vnc-files-transfers = Transfers
vnc-files-clear = Clear
vnc-files-sent = Sent to { $folder }
vnc-files-received = Done, { $size } in the downloads folder
vnc-files-rejected = the server refused the file
vnc-files-inaccessible = the server does not let this folder be read
vnc-files-lost = the VNC connection dropped
vnc-files-no-answer = the server did not answer
vnc-files-too-large = the folder has too many items to list
