#!/bin/sh
# Installs the .deb in a clean Debian or Ubuntu container with only what
# it declares, then opens the window on Xvfb: a library that winit loads
# at run time and the package does not depend on fails here.
# Usage: clean-install-test.sh <path of the .deb>
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends "$1" > /dev/null
apt-get install -y -qq --no-install-recommends xvfb procps > /dev/null
Xvfb :9 -screen 0 1280x800x24 > /dev/null 2>&1 &
sleep 2
HOME=/tmp/home DISPLAY=:9 WAYLAND_DISPLAY='' trinect > /tmp/trinect.log 2>&1 &
sleep 10
if ! pgrep -x trinect > /dev/null; then
    grep -vE '^ +[0-9]+: |^ +at ' /tmp/trinect.log | head -20
    exit 1
fi
echo "trinect opened its window"
