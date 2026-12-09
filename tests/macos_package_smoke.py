#!/usr/bin/env python3
"""Open the packaged macOS App and verify discovery and real CLI transfers.

Uses isolated profiles under ~/Documents/tmp/x-dota-spe and closes its App on exit.
This check needs a macOS GUI session and permission to access the local network.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--app", type=Path, default=Path("desktopApp/build/compose/binaries/main/app/X-Dota SPE.app"))
    parser.add_argument("--binary", type=Path, default=Path("target/release/x-dota-spe"))
    args = parser.parse_args()
    launcher = args.app.resolve() / "Contents/MacOS/X-Dota SPE"
    binary = args.binary.resolve()
    if not launcher.is_file() or not binary.is_file():
        parser.error("build first: bash scripts/build-macos.sh")
    base = Path.home() / "Documents/tmp/x-dota-spe"
    base.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="package-", dir=base) as temporary:
        root = Path(temporary)

        def command(profile, *arguments):
            return [str(binary), "--profile", str(root / profile), "--device-name", f"X-Dota package {profile}", "--json", *map(str, arguments)]

        def run(profile, *arguments):
            result = subprocess.run(command(profile, *arguments), text=True, capture_output=True, timeout=30)
            assert result.returncode == 0, result.stderr
            return json.loads(result.stdout) if result.stdout else None

        shared = root / "shared"
        shared.mkdir()
        native_temp = root / "native"
        native_temp.mkdir()
        share = run("app", "share", "add", shared, "--name", "Package check", "--writable")
        identity = run("app", "identity")
        client = run("cli", "identity")
        env = dict(os.environ)
        env["X_DOTA_SPE_PROFILE"] = str(root / "app")
        env["TMPDIR"] = str(native_temp)
        env["JAVA_TOOL_OPTIONS"] = f'{env.get("JAVA_TOOL_OPTIONS", "")} -Djna.tmpdir="{native_temp}" -Djava.io.tmpdir="{native_temp}"'
        app_log = root / "app.log"
        pairing = None
        with app_log.open("w") as log:
            app = subprocess.Popen([str(launcher)], env=env, stdout=log, stderr=subprocess.STDOUT)
            try:
                address = None
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    assert app.poll() is None, app_log.read_text()
                    listeners = subprocess.run(
                        ["/usr/sbin/lsof", "-nP", "-a", "-p", str(app.pid), "-iTCP", "-sTCP:LISTEN", "-Fn"],
                        capture_output=True, text=True, timeout=5,
                    )
                    for line in listeners.stdout.splitlines():
                        if line.startswith("n") and ":" in line:
                            candidate = f"127.0.0.1:{line.rsplit(':', 1)[1]}"
                            if run("cli", "inspect", candidate)["id"] == identity["id"]:
                                address = candidate
                                break
                    if address:
                        break
                    time.sleep(0.2)
                assert address, f"Packaged App did not start its service:\n{app_log.read_text()}"
                discovered = run("cli", "discover", "--seconds", "5")
                assert any(device["id"] == identity["id"] for device in discovered), discovered
                pairing = subprocess.Popen(command("cli", "pair", address, "--fingerprint", identity["fingerprint"]), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                for _ in range(100):
                    pending = run("app", "pending")
                    if pending:
                        run("app", "approve", pending[0]["id"], "--fingerprint", client["fingerprint"])
                        break
                    time.sleep(0.05)
                _, stderr = pairing.communicate(timeout=15)
                assert pairing.returncode == 0, stderr
                source = root / "打包检查.bin"
                payload = bytes(range(256)) * 8192
                source.write_bytes(payload)
                remote = ["--peer", identity["id"], "--address", address, "--share", share["id"]]
                run("cli", "upload", *remote, source)
                assert (shared / source.name).read_bytes() == payload
                download = root / "download"
                download.mkdir()
                run("cli", "download", *remote, "--output", download, source.name)
                assert (download / source.name).read_bytes() == payload
                assert app.poll() is None, app_log.read_text()
                print("PASS: packaged App startup, native loading, mDNS discovery, CLI pairing/upload/download")
            except BaseException:
                print(app_log.read_text())
                raise
            finally:
                if pairing and pairing.poll() is None:
                    pairing.kill()
                    pairing.communicate()
                if app.poll() is None:
                    app.terminate()
                try:
                    app.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


if __name__ == "__main__":
    main()
