#!/usr/bin/env python3
"""Exercise the real CLI using two isolated profiles and real mTLS over loopback."""
import argparse
import hashlib
import json
from pathlib import Path
import selectors
import signal
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=Path("target/release/x-dota-spe"))
    args = parser.parse_args()
    binary = args.binary.resolve()
    if not binary.is_file():
        parser.error("build the CLI first: bash scripts/rust.sh build --release --workspace")
    base = Path("target/test-data")
    base.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="cli-", dir=base) as temporary:
        root = Path(temporary).resolve()
        services = []
        pairing = None

        def command(profile, *arguments):
            return [str(binary), "--profile", str(root / profile), "--device-name", profile, "--json", *map(str, arguments)]

        def run(profile, *arguments, success=True):
            result = subprocess.run(command(profile, *arguments), text=True, capture_output=True, timeout=30)
            assert (result.returncode == 0) == success, result.stderr
            return json.loads(result.stdout) if result.stdout else None

        def serve(profile):
            process = subprocess.Popen(command(profile, "serve", "--bind", "127.0.0.1:0"), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            services.append(process)
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ)
                assert selector.select(15), "service startup timed out"
            line = process.stdout.readline()
            assert line, f"service failed: {process.stderr.read()}"
            return json.loads(line)

        try:
            shared = root / "shared"
            downloaded = root / "downloads"
            shared.mkdir()
            downloaded.mkdir()
            payload = root / "中文 file.bin"
            payload.write_bytes(b"x-dota-spe\0" * 200000)
            (shared / "empty.txt").write_bytes(b"")
            share = run("B", "share", "add", shared, "--name", "Shared", "--writable")
            a = serve("A")
            b = serve("B")
            address = f"127.0.0.1:{b['port']}"
            assert run("A", "inspect", address)["id"] == b["identity"]["id"]
            pairing = subprocess.Popen(command("A", "pair", address, "--fingerprint", b["identity"]["fingerprint"]), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            for _ in range(100):
                pending = run("B", "pending")
                if pending:
                    run("B", "approve", pending[0]["id"], "--fingerprint", a["identity"]["fingerprint"])
                    break
                time.sleep(0.05)
            stdout, stderr = pairing.communicate(timeout=15)
            assert pairing.returncode == 0, stderr
            assert json.loads(stdout)["identity"]["id"] == b["identity"]["id"]
            remote = ["--peer", b["identity"]["id"], "--address", address, "--share", share["id"]]
            run("A", "upload", *remote, payload)
            run("A", "download", *remote, "--output", downloaded, payload.name, "empty.txt")
            assert hashlib.sha256(payload.read_bytes()).digest() == hashlib.sha256((downloaded / payload.name).read_bytes()).digest()
            assert (downloaded / "empty.txt").stat().st_size == 0
            run("A", "upload", *remote, payload, success=False)
            run("B", "unpair", a["identity"]["id"])
            run("A", "ls", *remote, success=False)
            print("PASS: real CLI pairing, Unicode/multiple/empty-file transfer, conflict protection, revocation")
        finally:
            if pairing and pairing.poll() is None:
                pairing.kill()
                pairing.communicate()
            for process in services:
                if process.poll() is None:
                    process.send_signal(signal.SIGINT)
                try:
                    process.communicate(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.communicate()


if __name__ == "__main__":
    main()
