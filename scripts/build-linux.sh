#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
rust_host="$(rustc -vV | sed -n 's/^host: //p')"

if [[ -z "$version" ]]; then
    echo "Could not read the package version from Cargo.toml." >&2
    exit 1
fi
if [[ "$rust_host" != *-unknown-linux-gnu && "$rust_host" != *-unknown-linux-musl ]]; then
    echo "A native Linux Rust toolchain is required; detected '$rust_host'." >&2
    exit 1
fi

cargo build --locked --release --manifest-path "$repo_root/Cargo.toml"

dist_dir="$repo_root/dist"
mkdir -p "$dist_dir"
stage_dir="$(mktemp -d "$dist_dir/.global-eod-incident-system-stage.XXXXXX")"
trap 'rm -rf -- "$stage_dir"' EXIT

artifact_name="global-eod-incident-system-$version-$rust_host"
archive_path="$dist_dir/$artifact_name.tar.gz"
rm -f -- "$archive_path"

mkdir -p "$stage_dir/migrations"
install -m 755 "$repo_root/target/release/global-eod-incident-system" "$stage_dir/global-eod-incident-system"
install -m 644 "$repo_root/migrations/0001_platform_core.sql" "$stage_dir/migrations/"
install -m 755 "$repo_root/scripts/linux/install.sh" "$stage_dir/install.sh"
install -m 755 "$repo_root/scripts/linux/uninstall.sh" "$stage_dir/uninstall.sh"
install -m 755 "$repo_root/scripts/linux/run.sh" "$stage_dir/run.sh"
install -m 644 "$repo_root/packaging/INSTALL.txt" "$stage_dir/INSTALL.txt"

tar -czf "$archive_path" -C "$stage_dir" .
echo "Created $archive_path"
