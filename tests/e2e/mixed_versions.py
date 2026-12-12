"""Exercise Linux acd and acd-inbox builds in both directions. No provider needed."""
import argparse
from contextlib import ExitStack
from itertools import permutations
import json
import os
from pathlib import Path
import socket
import stat
import subprocess
import tempfile
import time


def stop(child):
    child.terminate()
    try:
        child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait()


def check(server, client, demo):
    print(f"daemon {server.name}, inbox {client.name}", flush=True)
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(dir="/tmp")))
        config = home / "acd"
        env = dict(HOME=str(home), PATH=os.defpath, XDG_RUNTIME_DIR=str(home),
                   ACD_CONFIG_DIR=str(config))

        def start(binary, command, ready=None):
            child = subprocess.Popen([binary, command], env=env, stdout=subprocess.PIPE)
            stack.callback(stop, child)
            deadline = time.monotonic() + 10
            # Both services bind before chmod. The demo requires a private socket.
            while ready and not (ready.is_socket() and stat.S_IMODE(ready.stat().st_mode) == 0o600):
                if child.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(f"{command} did not prepare {ready.name} with mode 0600")
                time.sleep(0.05)
            return child

        acd = server / "acd"
        subprocess.run([acd, "init"], env=env, stdout=subprocess.DEVNULL, check=True, timeout=10)
        (config / "config.toml").write_text(
            'listen = ["loopback"]\nport = 0\nhook_port = 0\n[t3]\nenabled = false\n'
        )
        start(acd, "run", config / "hook.sock")
        endpoint = home / "acd-inbox.sock"
        start(client / "acd-inbox", "serve", endpoint)
        sock = stack.enter_context(socket.socket(socket.AF_UNIX))
        sock.settimeout(10)
        sock.connect(str(endpoint))
        frames = stack.enter_context(sock.makefile("rb"))
        producer = start(demo / "acd", "demo")
        deadline = time.monotonic() + 15
        for line in frames:
            if time.monotonic() > deadline:
                raise TimeoutError("no answerable demo")
            msg = json.loads(line)
            if msg["type"] != "view":
                continue
            cards = [c for c in msg["view"]["cards"] if c["answerable"]]
            if not cards:
                continue
            card, = cards
            request = card["agent"]["pending"]
            if request["answer_path"] != "external" or request["title"] != "Pick a sample colour":
                raise RuntimeError("unexpected request")
            pick = dict(type="pick", id="compat", card=card["key"], request=request["id"],
                        revision=request["revision"], option="green")
            sock.sendall(json.dumps(pick).encode() + b"\n")
            output, _ = producer.communicate(timeout=10)
            if producer.returncode or b"Demo received Green.\nReceipt accepted by acd." not in output:
                raise RuntimeError("missing producer receipt")
            print("Green received and acknowledged", flush=True)
            return
        raise RuntimeError("inbox disconnected before a decision")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="directory with acd (including demo) and acd-inbox")
    parser.add_argument("previous", type=Path, nargs="+", help="directories with previous binary pairs")
    args = parser.parse_args()
    for server, client in permutations([args.candidate, *args.previous], 2):
        check(server.resolve(), client.resolve(), args.candidate.resolve())
