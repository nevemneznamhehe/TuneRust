import hashlib
import os
import platform
import sys
import urllib.request
from pathlib import Path

RELEASE_TAG = "2026.12.12"
RELEASE_BASE = f"https://github.com/yt-dlp/yt-dlp/releases/download/{RELEASE_TAG}"
APP_ROOT = Path(__file__).resolve().parent.parent
BINARY_DIRECTORY = APP_ROOT / "src-tauri" / "resources" / "bin"


def asset_name() -> str:
    machine = platform.machine().lower()
    if sys.platform.startswith("win"):
        if machine in ("amd64", "x86_64"):
            return "yt-dlp.exe"
        if machine in ("arm64", "aarch64"):
            return "yt-dlp_arm64.exe"
    elif sys.platform.startswith("linux"):
        if machine in ("x86_64", "amd64"):
            return "yt-dlp_linux"
        if machine in ("aarch64", "arm64"):
            return "yt-dlp_linux_aarch64"
    raise RuntimeError(f"No bundled yt-dlp binary is available for {sys.platform}/{machine}.")


def fetch_bytes(url: str) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": "TuneRust build helper"})
    with urllib.request.urlopen(request, timeout=60) as response:
        if response.status != 200:
            raise RuntimeError(f"Could not download yt-dlp asset ({response.status}): {url}")
        return response.read()


def main() -> None:
    asset = asset_name()
    executable_name = "yt-dlp.exe" if sys.platform.startswith("win") else "yt-dlp"
    executable_path = BINARY_DIRECTORY / executable_name
    version_path = BINARY_DIRECTORY / "yt-dlp.version"

    try:
        installed_version, expected_hash = version_path.read_text(encoding="utf-8").strip().split()
        existing_binary = executable_path.read_bytes()
        actual_hash = hashlib.sha256(existing_binary).hexdigest()
        if installed_version == RELEASE_TAG and actual_hash == expected_hash:
            return
    except (OSError, ValueError):
        # Download the pinned release when the app has no bundled copy yet.
        pass

    checksums = fetch_bytes(f"{RELEASE_BASE}/SHA2-256SUMS").decode("utf-8")
    checksum = None
    for line in checksums.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and parts[1].lstrip("*") == asset:
            checksum = parts[0].lower()
            break
    if not checksum or len(checksum) != 64 or any(c not in "0123456789abcdef" for c in checksum):
        raise RuntimeError(f"No SHA-256 checksum found for yt-dlp {RELEASE_TAG} ({asset}).")

    binary = fetch_bytes(f"{RELEASE_BASE}/{asset}")
    actual_hash = hashlib.sha256(binary).hexdigest()
    if actual_hash != checksum:
        raise RuntimeError(f"SHA-256 verification failed for yt-dlp {RELEASE_TAG} ({asset}).")

    BINARY_DIRECTORY.mkdir(parents=True, exist_ok=True)
    temporary_path = executable_path.with_name(executable_path.name + ".download")
    temporary_path.write_bytes(binary)
    os.replace(temporary_path, executable_path)
    if not sys.platform.startswith("win"):
        executable_path.chmod(0o755)
    version_path.write_text(f"{RELEASE_TAG} {actual_hash}\n", encoding="utf-8")
    print(f"Installed verified yt-dlp {RELEASE_TAG} for {sys.platform}/{platform.machine().lower()}.")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(f"Could not prepare yt-dlp: {error}", file=sys.stderr)
        sys.exit(1)
