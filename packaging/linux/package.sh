#!/usr/bin/env bash
# Build a user-installable Linux archive. Pass an already built binary to skip compilation.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
case $# in
    0)
        cargo build --locked --release --target-dir "$root/target" -p app --features linux-feed
        binary=target/release/app
        ;;
    1) binary=$1 ;;
    *) printf 'Usage: %s [path-to-linux-feed-binary]\n' "$0" >&2; exit 2 ;;
esac
version=$("$binary" --version)
version=${version#taqueria }
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][a-zA-Z0-9.-]+)?$ ]] || { echo 'Not a Taqueria Linux binary' >&2; exit 1; }
name="taqueria-$version-linux-$(uname -m)"
staging=$(mktemp -d)
archive_tmp=
trap 'rm -rf -- "$staging"; if [[ -n $archive_tmp ]]; then rm -f -- "$archive_tmp"; fi' EXIT
mkdir -p "$staging/$name" target/dist
archive_tmp=$(mktemp "target/dist/.$name.XXXXXX")
install -m 755 -- "$binary" "$staging/$name/taqueria"
install -m 644 -- assets/brand/logo.png "$staging/$name/taqueria.png"
install -m 644 -- packaging/linux/install.py LICENSE "$staging/$name/"
install -m 644 -- packaging/linux/README.txt "$staging/$name/README.txt"
tar -C "$staging" -czf "$archive_tmp" "$name"
chmod 644 "$archive_tmp"
mv -f -- "$archive_tmp" "target/dist/$name.tar.gz"
archive_tmp=
printf '%s\n' "$root/target/dist/$name.tar.gz"
