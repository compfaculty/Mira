"""Exercise the private license boundary without executing Cargo."""

from pathlib import Path
import tomllib
import unittest

from scripts import private_deny


class PrivatePolicyTests(unittest.TestCase):
    def setUp(self):
        self.member = dict(id="local", name="mira", source=None, publish=[],
                           manifest_path=str(Path("crates/mira/Cargo.toml").resolve()))
        self.external = dict(id="other", name="other", source="registry+example",
                             publish=None, manifest_path="/outside/Cargo.toml")
        self.graph = dict(workspace_members=["local"], packages=[self.member, self.external])

    def test_only_private_mode_skips_verified_members(self):
        policy = Path("deny.toml").read_text()
        self.assertNotIn("private", tomllib.loads(policy)["licenses"])
        private = tomllib.loads(private_deny.private_policy(self.graph, policy))
        self.assertEqual(private["licenses"].pop("private"), {"ignore": True})
        self.assertEqual(private, tomllib.loads(policy))

    def test_rejects_private_external_package(self):
        for source in (None, "git+example", "registry+example"):
            with self.subTest(source=source), self.assertRaises(ValueError):
                self.external.update(source=source, publish=[])
                private_deny.private_policy(self.graph, "")

    def test_rejects_changed_member_identity_or_publication(self):
        for change in (dict(source="registry+example"), dict(name="other"),
                       dict(manifest_path="/outside/Cargo.toml"), dict(publish=None),
                       dict(publish=["private"])):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.graph["packages"] = [self.member | change]
                private_deny.private_policy(self.graph, "")

    def test_rejects_unreviewed_workspace_member(self):
        self.external.update(source=None, publish=[])
        self.graph["workspace_members"].append("other")
        with self.assertRaises(ValueError):
            private_deny.private_policy(self.graph, "")

    def test_rejects_incomplete_metadata(self):
        self.graph["packages"] = [self.external]
        with self.assertRaises(ValueError):
            private_deny.private_policy(self.graph, "")
