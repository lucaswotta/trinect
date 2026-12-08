# OpenSSH server for the ignored tests in tests/openssh.rs. x11vnc listens
# only inside the container, so the VNC screen is reachable through the SSH
# tunnel alone. User ops, password secret; keys from tests/fixtures/keys.
FROM alpine:3.22
RUN apk add --no-cache openssh-server x11vnc xvfb xterm bash vim htop less ncurses-terminfo-base \
    && ssh-keygen -A \
    && adduser -D -s /bin/bash ops \
    && echo 'ops:secret' | chpasswd \
    && printf 'PasswordAuthentication yes\nKbdInteractiveAuthentication yes\nAllowTcpForwarding yes\nAcceptEnv LANG LC_*\n' \
       > /etc/ssh/sshd_config.d/trinect.conf
COPY --chown=ops:ops --chmod=600 authorized_keys /home/ops/.ssh/authorized_keys
RUN chmod 700 /home/ops/.ssh && chown ops:ops /home/ops/.ssh
CMD Xvfb :0 -screen 0 800x600x24 & \
    sleep 1; DISPLAY=:0 xterm -geometry 80x24+20+20 & \
    x11vnc -display :0 -localhost -forever -shared -nopw -quiet -bg; \
    exec /usr/sbin/sshd -D -e
