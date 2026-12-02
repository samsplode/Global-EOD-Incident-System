#!/usr/bin/env sh
set -eu

script_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
install_dir="${HOME:?HOME must be set}/.local/opt/global-eod-incident-system"
bin_dir="$HOME/.local/bin"

for required in global-eod-incident-system run.sh uninstall.sh INSTALL.txt migrations/0001_platform_core.sql; do
    if [ ! -f "$script_dir/$required" ]; then
        echo "Installer package is missing '$required'." >&2
        exit 1
    fi
done

mkdir -p "$install_dir/migrations" "$bin_dir"
install -m 755 "$script_dir/global-eod-incident-system" "$install_dir/global-eod-incident-system"
install -m 755 "$script_dir/run.sh" "$install_dir/run.sh"
install -m 755 "$script_dir/uninstall.sh" "$install_dir/uninstall.sh"
install -m 644 "$script_dir/INSTALL.txt" "$install_dir/INSTALL.txt"
install -m 644 "$script_dir/migrations/0001_platform_core.sql" "$install_dir/migrations/0001_platform_core.sql"

cat > "$bin_dir/global-eod-incident-system-server" <<'LAUNCHER'
#!/usr/bin/env sh
exec "$HOME/.local/opt/global-eod-incident-system/run.sh" "$@"
LAUNCHER
chmod 755 "$bin_dir/global-eod-incident-system-server"

echo "Installed Global EOD Incident System to $install_dir"
echo "Ensure $bin_dir is on PATH, set BOOTSTRAP_ADMIN_USERNAME and BOOTSTRAP_ADMIN_PASSWORD (12+ characters) on first startup, then run: global-eod-incident-system-server"
