"""Synthetic GitHub API and CLI checks. No publication or external requests."""
import contextlib
import copy
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest
from unittest import mock
import urllib.error
import urllib.request

SCRIPTS = Path(__file__).resolve().parent
if str(SCRIPTS) not in sys.path:
    sys.path.insert(0, str(SCRIPTS))
import test_privacy_gates as fixtures

gate = fixtures.release


class ReleaseAssetsTests(unittest.TestCase):
    def setUp(self):
        # Build the real staged tree once per test without contacting GitHub.
        f = fixtures.ReleaseGateTests()
        self.addCleanup(f.doCleanups)
        f.setUp()
        self.tag = f.tag
        self.path = f.output
        self.pin = gate.sha(f.ios)
        self.approval = f.tag + "@" + os.environ["GITHUB_SHA"]
        self.enterContext(mock.patch.dict(os.environ, {"OGREWM_RELEASE_APPROVAL": self.approval}))
        self.enterContext(mock.patch.object(gate, "swift_pin", return_value=self.pin))
        self.enterContext(mock.patch.object(gate.time, "sleep"))
        self.verify_checkout = self.enterContext(mock.patch.object(gate, "verify_checkout"))
        self.api = self.enterContext(mock.patch.object(gate, "api", side_effect=self.respond))
        f.gate()
        self.cli = self.enterContext(mock.patch.object(gate.subprocess, "run"))
        self.files = {n: (self.path / n).read_bytes() for n in gate.github_names(f.tag)}
        self.release = fixtures.synthetic_release(f.tag, self.files)
        self.downloaded = []
        self.published = None

    def respond(self, path, accept=None):
        if path == "releases/tags/" + self.tag:
            if self.published is None:
                raise urllib.error.HTTPError(path, 404, "not found", {}, None)
            data = self.published
        elif path == "releases?per_page=100":
            data = [] if self.published is None else [self.published]
        elif path == "releases/21/assets?per_page=5":
            data = self.published["assets"]
        elif path.startswith("releases/assets/"):
            self.assertEqual(accept, "application/octet-stream")
            ident = int(path.rsplit("/", 1)[1])
            name, = [a["name"] for a in self.release["assets"] if a["id"] == ident]
            self.downloaded.append(name)
            return io.BytesIO(self.files[name])
        else:
            self.fail("Unexpected API request")
        response = io.BytesIO(json.dumps(data).encode())
        response.headers = {}
        return response

    def test_unapproved_publication_stops_before_remote_access(self):
        for value in ("", self.tag, self.approval[:-1] + "b"):
            with mock.patch.dict(os.environ, {"OGREWM_RELEASE_APPROVAL": value}), self.assertRaises(ValueError):
                gate.publish(self.path)
        self.cli.assert_not_called()
        self.api.assert_not_called()

    def test_tag_changed_after_remote_reads_prevents_publication(self):
        self.verify_checkout.side_effect = ValueError("tag no longer matches")
        with self.assertRaises(ValueError):
            gate.publish(self.path)
        self.api.assert_called()
        self.verify_checkout.assert_called_once()
        self.cli.assert_not_called()

    def test_create_verifies_every_response_byte_and_rechecks_release(self):
        def create(command, **kwargs):
            self.verify_checkout.assert_called_once()
            self.assertEqual(command[:4], ["gh", "release", "create", self.tag])
            self.assertIn("--verify-tag", command)
            self.assertNotIn("--generate-notes", command)
            self.assertNotIn("--notes-from-tag", command)
            self.assertEqual(command[command.index("--notes") + 1], "OgreWM cross-platform SDK packages.")
            self.assertIn("github.com/example/project", command)
            self.assertNotIn("--clobber", command)
            self.assertEqual(kwargs["stderr"], subprocess.DEVNULL)
            self.published = self.release

        self.cli.side_effect = create
        gate.publish(self.path)
        self.cli.assert_called_once()
        self.assertCountEqual(self.downloaded, self.files)
        self.assertEqual(self.api.call_args_list[-1].args, ("releases/21/assets?per_page=5",))

    def stage_existing(self, retained):
        self.published = retained
        manifest = self.path / "manifest.json"
        data = json.loads(manifest.read_text())
        data["github"] = gate.check_inventory(retained, self.tag, data["sha256"], self.path)
        manifest.write_text(json.dumps(data))

    def test_existing_complete_release_is_read_back_without_writes(self):
        self.stage_existing(self.release)
        gate.publish(self.path)
        self.cli.assert_not_called()
        self.assertCountEqual(self.downloaded, self.files)
        self.published = None
        with self.assertRaises(gate.GateError):
            gate.publish(self.path)
        self.cli.assert_not_called()

    def test_upload_only_missing_and_never_overwrite(self):
        self.stage_existing(fixtures.synthetic_release(self.tag, {gate.IOS: self.files[gate.IOS]}))

        def upload(command, **kwargs):
            self.verify_checkout.assert_called_once()
            self.assertEqual(command[:4], ["gh", "release", "upload", self.tag])
            self.assertNotIn("--clobber", command)
            self.assertNotIn(str(self.path / gate.IOS), command)
            self.published = self.release

        self.cli.side_effect = upload
        gate.publish(self.path)
        self.cli.assert_called_once()
        self.assertCountEqual(self.downloaded, self.files)

    def test_property_inventory_mutations_fail_before_any_write(self):
        self.published = self.release
        # Even a valid release appearing after staging is a race.
        with self.assertRaises(gate.GateError):
            gate.publish(self.path)
        for change in ({"id": 0}, {"id": True}, {"draft": True}, {"prerelease": True},
                       {"tag_name": "v0.0.0"}, {"assets": None}):
            with self.subTest(change=change), self.assertRaises(gate.GateError):
                gate.find_assets({**self.release, **change}, self.tag)
        for i, item in enumerate(self.release["assets"]):
            sibling = self.release["assets"][i - 1]
            for change in ({"id": sibling["id"]}, {"id": -1}, {"name": sibling["name"]},
                           {"name": "extra"}, {"size": True}, {"size": gate.MAX_ASSET + 1},
                           {"state": "starter"}, {"digest": None}, {"digest": "sha256:bad"},
                           {"url": sibling["url"]}, {"browser_download_url": sibling["browser_download_url"]}):
                with self.subTest(index=i, field=next(iter(change))), self.assertRaises(gate.GateError):
                    mutated = copy.deepcopy(self.release)
                    mutated["assets"][i] = {**item, **change}
                    gate.find_assets(mutated, self.tag)
        self.cli.assert_not_called()

    def test_reject_hidden_asset_or_ambiguous_metadata(self):
        with mock.patch.object(gate, "metadata", side_effect=[self.release, self.release["assets"][:-1]]):
            with self.assertRaises(gate.GateError):
                gate.remote_release(self.tag)
        self.api.side_effect = None
        for encoded, headers in ((b'{"id":1,"id":2}', {}), (b'[]', {"Link": 'rel="next"'})):
            self.api.return_value = io.BytesIO(encoded)
            self.api.return_value.headers = headers
            with self.assertRaises(gate.GateError):
                gate.remote_release(self.tag)
        self.cli.assert_not_called()

    def test_missing_release_requires_independent_inventory(self):
        for ambiguous in (None, [{}], [self.release], [{**self.release, "draft": True}]):
            missing = urllib.error.HTTPError("fixture", 404, "", {}, None)
            with mock.patch.object(gate, "metadata", side_effect=[missing, ambiguous]):
                with self.assertRaises(gate.GateError):
                    gate.publish(self.path)
        self.cli.assert_not_called()

    def test_same_tag_draft_conflict_prevents_upload(self):
        retained = fixtures.synthetic_release(self.tag, {gate.IOS: self.files[gate.IOS]})
        self.stage_existing(retained)
        draft = {**self.release, "id": 32, "draft": True}
        read = gate.metadata

        def conflict(path):
            if path == "releases?per_page=100":
                return [retained, draft]
            return read(path)

        with mock.patch.object(gate, "metadata", side_effect=conflict):
            with self.assertRaises(gate.GateError):
                gate.publish(self.path)
        self.cli.assert_not_called()

    def test_property_incorrect_or_incomplete_download_blocks_success(self):
        for name, data in self.files.items():
            for bad in (data[:-1], data + b"!", bytes([data[0] ^ 1]) + data[1:]):
                with self.subTest(name=name), mock.patch.dict(self.files, {name: bad}):
                    self.published = self.release
                    with self.assertRaises(gate.GateError):
                        gate.verify_publication(self.path, gate.checked_manifest(self.path))
        self.cli.assert_not_called()

    def test_publication_retry_is_bounded_and_rechecks_identity(self):
        manifest = gate.checked_manifest(self.path)
        partial = {**self.release, "assets": self.release["assets"][:1]}
        with mock.patch.object(gate, "remote_release", return_value=partial) as fetch:
            with self.assertRaises(gate.GateError):
                gate.verify_publication(self.path, manifest)
            self.assertEqual(fetch.call_count, 4)
        reads = [None, partial, self.release, self.release]
        with mock.patch.object(gate, "remote_release", side_effect=reads):
            gate.verify_publication(self.path, manifest)
        changed = copy.deepcopy(self.release)
        changed["assets"][0]["id"] = 51
        changed["assets"][0]["url"] = "https://api.github.com/repos/example/project/releases/assets/51"
        for bad in (None, changed, {**self.release, "id": 22}, partial):
            with mock.patch.object(gate, "remote_release", side_effect=[self.release, bad]):
                with self.assertRaises(gate.GateError):
                    gate.verify_publication(self.path, manifest)
        self.cli.assert_not_called()

    def test_storage_redirect_cannot_receive_authorization(self):
        req = urllib.request.Request("https://api.github.com/",
                                    headers={"Authorization": "fixture", "Accept": "application/octet-stream"})
        req.add_unredirected_header("Authorization", "fixture")
        handler = gate.NoAuthRedirect()
        for denied in ("http://release-assets.githubusercontent.com/", "https://example.invalid/"):
            with self.assertRaises(gate.GateError):
                handler.redirect_request(req, None, 302, "", {}, denied)
        result = handler.redirect_request(req, None, 302, "", {}, "https://release-assets.githubusercontent.com/")
        self.assertIsNone(result.get_header("Authorization"))

    def test_cli_network_failure_redacts_and_readback_checks_manifest(self):
        self.api.side_effect = urllib.error.URLError("sensitive-fixture")
        output = io.StringIO()
        with mock.patch.object(sys, "argv", ["gate", "publish", str(self.path)]), contextlib.redirect_stdout(output):
            self.assertEqual(gate.main(), 1)
        self.assertNotIn("sensitive-fixture", output.getvalue())
        registry = mock.Mock()
        with mock.patch.dict(sys.modules, {"registry_readback": registry}):
            for target in ("npm", "ogre-core", "ogre-assets", "ogre-render", "maven"):
                with mock.patch.object(sys, "argv", ["gate", "readback", str(self.path), target]):
                    self.assertEqual(gate.main(), 0)
                registry.verify_registry.assert_called_with(self.path, gate.checked_manifest(self.path), target)
        self.cli.assert_not_called()


if __name__ == "__main__":
    unittest.main()
