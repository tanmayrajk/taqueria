#!/usr/bin/env python3
"""Install or remove a Taqueria Linux bundle for the current user only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

BUNDLE = Path(__file__).resolve().parent


def xdg(name, fallback):
    path = Path(os.environ.get(name, ""))
    return path if path.is_absolute() else Path.home() / fallback


def digest(data):
    return hashlib.sha256(data).hexdigest()


def checksum(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_atomic(path, data, mode):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as file:
        temp = Path(file.name)
        try:
            file.write(data)
            file.close()
            temp.chmod(mode)
            temp.replace(path)
        finally:
            temp.unlink(missing_ok=True)


def check():
    missing = []
    if shutil.which("curl") is None:
        missing.append("curl")
    try:
        import gi
        gi.require_version("Gtk", "4.0")
        gi.require_version("WebKit", "6.0")
        from gi.repository import Gtk, WebKit  # noqa: F401
    except (ImportError, ValueError):
        missing.append("Python 3 with PyGObject, GTK 4 and WebKitGTK 6.0 introspection")
    if missing:
        raise ValueError("Missing runtime dependencies: " + "; ".join(missing))
    subprocess.run([str(BUNDLE / "taqueria"), "--version"], check=True)
    print("Linux runtime dependencies are available.")


def desktop(exe):
    # The freedesktop Exec grammar has two layers of escaping. Support ordinary
    # absolute paths including spaces; refuse shell and field-code metacharacters.
    if any(c in str(exe) for c in '\\"$`%\n\r\t'):
        raise ValueError("The executable path contains characters that cannot be used in this launcher")
    return (f'''[Desktop Entry]
Type=Application
Name=Taqueria
Comment=Native Instagram preview
Exec="{exe}"
Icon=taqueria
Terminal=false
Categories=Network;
StartupNotify=true
Actions=SharedShell;

[Desktop Action SharedShell]
Name=Open Classic/Ink (account actions enabled)
Exec="{exe}" --shared-shell --enable-actions
''').encode()


def install(bin_dir, data_dir, manifest, known):
    check()
    exe = bin_dir / "taqueria"
    targets = {
        exe: ((BUNDLE / "taqueria").read_bytes(), 0o755),
        data_dir / "applications/taqueria.desktop": (desktop(exe), 0o644),
        data_dir / "icons/hicolor/1024x1024/apps/taqueria.png": ((BUNDLE / "taqueria.png").read_bytes(), 0o644),
    }
    for path, (data, _) in targets.items():
        if path.is_symlink() or (path.exists() and (not path.is_file() or checksum(path) not in (known.get(str(path)), digest(data)))):
            raise ValueError(f"Refusing to replace an unrecognized file: {path}")
    for path, (data, mode) in targets.items():
        write_atomic(path, data, mode)
        known[str(path)] = digest(data)
        write_atomic(manifest, json.dumps(known).encode(), 0o600)
    print(f"Installed {exe} and the Taqueria app-menu entry (read-only by default).")


def remove_autostart_for(exe):
    entry = xdg("XDG_CONFIG_HOME", ".config") / "autostart/taqueria-shared-shell.desktop"
    if entry.is_symlink() or not entry.is_file() or entry.stat().st_size > 8192:
        return
    expected = (
        '# Managed by Taqueria\n[Desktop Entry]\nType=Application\nName=Taqueria\n'
        f'Exec="{exe}" --shared-shell --enable-actions\nIcon=taqueria\nTerminal=false\n'
    ).encode()
    if entry.read_bytes() == expected:
        entry.unlink(missing_ok=True)


def uninstall(manifest, known):
    for name, expected in list(known.items()):
        path = Path(name)
        if path.is_symlink() or (path.exists() and (not path.is_file() or checksum(path) != expected)):
            print(f"Keeping modified file: {path}", file=sys.stderr)
            continue
        path.unlink(missing_ok=True)
        if path.name == "taqueria":
            remove_autostart_for(path)
        known.pop(name)
    if known:
        write_atomic(manifest, json.dumps(known).encode(), 0o600)
    else:
        manifest.unlink(missing_ok=True)
    print("Uninstalled the unmodified app files. Sign-in profile and settings were not removed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("check", "install", "uninstall"))
    parser.add_argument("--bin-dir", type=Path, default=Path.home() / ".local/bin")
    args = parser.parse_args()
    if args.action == "check":
        check()
        return
    data_dir = xdg("XDG_DATA_HOME", ".local/share")
    manifest = xdg("XDG_STATE_HOME", ".local/state") / "taqueria/linux-install.json"
    known = json.loads(manifest.read_text()) if manifest.is_file() else {}
    if args.action == "install":
        install(args.bin_dir.expanduser().absolute(), data_dir, manifest, known)
    else:
        uninstall(manifest, known)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
