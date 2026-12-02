#!/usr/bin/env sh
set -eu

install_dir="${HOME:?HOME must be set}/.local/opt/global-eod-incident-system"
launcher="$HOME/.local/bin/global-eod-incident-system-server"

if [ -d "$install_dir" ]; then
    rm -rf -- "$install_dir"
fi
if [ -f "$launcher" ]; then
    rm -f -- "$launcher"
fi
echo "Removed the per-user Global EOD Incident System installation."
