"""Exercise the private license boundary without executing Cargo."""

import tomllib

import pytest

from python.mira_tools.checks import private_deny
from python.mira_tools.paths import ROOT


@pytest.fixture
def graph():
    member = dict(id="local", name="mira", source=None, publish=[],
                  manifest_path=str(ROOT / "crates/mira/Cargo.toml"))
    external = dict(id="other", name="other", source="registry+example",
                    publish=None, manifest_path="/outside/Cargo.toml")
    return dict(workspace_members=["local"], packages=[member, external])


def test_only_private_mode_skips_verified_members(graph):
    policy = (ROOT / "deny.toml").read_text()
    assert "private" not in tomllib.loads(policy)["licenses"]
    private = tomllib.loads(private_deny.private_policy(graph, policy))
    assert private["licenses"].pop("private") == {"ignore": True}
    assert private == tomllib.loads(policy)


@pytest.mark.parametrize("source", [None, "git+example", "registry+example"])
def test_rejects_private_external_package(graph, source):
    graph["packages"][1].update(source=source, publish=[])
    with pytest.raises(ValueError):
        private_deny.private_policy(graph, "")


@pytest.mark.parametrize("change", [
    dict(source="registry+example"), dict(name="other"),
    dict(manifest_path="/outside/Cargo.toml"), dict(publish=None), dict(publish=["private"]),
])
def test_rejects_changed_member_identity_or_publication(graph, change):
    graph["packages"] = [graph["packages"][0] | change]
    with pytest.raises(ValueError):
        private_deny.private_policy(graph, "")


def test_rejects_unreviewed_workspace_member(graph):
    graph["packages"][1].update(source=None, publish=[])
    graph["workspace_members"].append("other")
    with pytest.raises(ValueError):
        private_deny.private_policy(graph, "")


def test_rejects_incomplete_metadata(graph):
    graph["packages"].pop(0)
    with pytest.raises(ValueError):
        private_deny.private_policy(graph, "")
