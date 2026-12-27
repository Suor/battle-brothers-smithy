"""Release the programs on GitHub, as the version in Cargo.toml.

release.py check: whether there is what to release, before a long build.
release.py publish [--dry-run] FILE...
"""
import ipaddress, os, re, socket, subprocess, sys, tomllib
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent
NOTES = """Linux: `smithy`, make it executable and run. Windows 7 and newer: `smithy.exe`.

A mod launcher for Battle Brothers. The game itself is needed.
"""


def ask(*command):
    return subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def is_public(address):
    url = urlsplit(address)
    host = (url.hostname or "").rstrip(".")
    # Funnel gives a tailnet's name public addresses
    if url.scheme != "https" or not host or host.endswith(".ts.net"):
        return False
    found = {info[4][0] for info in socket.getaddrinfo(host, None)}
    return all(ipaddress.ip_address(ip).is_global for ip in found)


def private_in(program, address, home):
    """What a program has that mustn't be given away. None of it is shown: it may get to a log."""
    wrong = []
    if address.encode() not in program:
        wrong.append("another address of the catalog than in BBM_CATALOG")
    if re.search(rb"[a-z0-9-]\.ts\.net\b", program):
        wrong.append("a Tailscale name")
    if home.encode() in program:
        wrong.append("paths of the home directory")
    return wrong


def check():
    # .cargo/config.toml has a private one, that in the environment goes over it
    address = os.environ.get("BBM_CATALOG", "")
    if not address:
        sys.exit("Give the public address of the catalog in BBM_CATALOG")
    if not is_public(address):
        sys.exit("The address in BBM_CATALOG isn't a public https one")
    if ask("git", "status", "--porcelain", "-uno", "--", ".", ":!mods"):
        sys.exit("There are uncommitted changes")
    tag = "v" + tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    if ask("git", "ls-remote", "origin", f"refs/tags/{tag}"):
        sys.exit(f"{tag} is released already, raise the version in Cargo.toml")
    return address, tag


def publish(files, dry):
    address, tag = check()
    for file in files:
        if wrong := private_in(Path(file).read_bytes(), address, str(Path.home())):
            sys.exit(f"{file} has " + ", ".join(wrong))
    # GitHub makes the tag; it refuses a commit that isn't pushed
    command = ["gh", "release", "create", tag, "--target", ask("git", "rev-parse", "HEAD").strip(),
               "--title", tag, "--notes", NOTES, *files]
    if dry:
        print("Would run:", *command)
    else:
        subprocess.run(command, cwd=ROOT, check=True)


if __name__ == "__main__":
    args = [arg for arg in sys.argv[2:] if arg != "--dry-run"]
    if sys.argv[1] == "check":
        check()
    else:
        publish(args, "--dry-run" in sys.argv)
