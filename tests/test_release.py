import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import release


@pytest.mark.parametrize("address, public", [
    ("https://8.8.8.8/launcher", True),
    ("http://8.8.8.8/launcher", False),
    ("https://100.64.0.1/launcher", False),
    ("https://192.168.0.1/launcher", False),
    ("https://[::1]/launcher", False),
    ("https://localhost/launcher", False),
    ("https://some.tailnet.TS.net.:10000/launcher", False),
])
def test_is_public(address, public):
    assert release.is_public(address) == public


def test_private_in():
    ours = "https://catalog.example/launcher"
    assert release.private_in(b"..https://catalog.example/launcher..", ours, "/home/me") == []
    assert release.private_in(b"https://a.b.ts.net/x /home/me/.cargo", ours, "/home/me") == [
        "another address of the catalog than in BBM_CATALOG", "a Tailscale name",
        "paths of the home directory"]
