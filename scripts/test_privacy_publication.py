"""Offline tests for publication approval, job ordering and registry byte verification."""
import hashlib
import io
import os
from pathlib import Path
import re
import tempfile
import unittest
from unittest import mock
import urllib.error
import urllib.request

import registry_readback as registry
import release_policy as policy


class ReleasePolicyTests(unittest.TestCase):
    tag = "v9.8.7"
    sha = "a" * 40

    def setUp(self):
        env = mock.patch.dict(os.environ, {
            "GITHUB_REF_NAME": self.tag, "GITHUB_REF": "refs/tags/" + self.tag,
            "GITHUB_SHA": self.sha, "OGREWM_RELEASE_APPROVAL": self.tag + "@" + self.sha,
        })
        env.start()
        self.addCleanup(env.stop)

    def test_approval_is_bound_to_the_full_revision_and_tag(self):
        policy.require_approval()
        for name, values in {
            "OGREWM_RELEASE_APPROVAL": ("", self.tag, self.sha, "*", self.tag + "@" + self.sha[:12]),
            "GITHUB_SHA": ("b" * 40, "", self.sha[:-1]),
            "GITHUB_REF_NAME": ("v9.8.8", self.tag + "-test", "main", ""),
        }.items():
            for value in values:
                with self.subTest(field=name), mock.patch.dict(os.environ, {name: value}):
                    with self.assertRaises(ValueError):
                        policy.require_approval()

    def test_cannot_repopulate_withdrawn_releases(self):
        for tag in ["v1.0.0", "v1.0.2", "v1.0.3", "v1.0.4", "v1.0.5", "v1.0.6"]:
            with mock.patch.dict(os.environ, GITHUB_REF_NAME=tag,
                                 OGREWM_RELEASE_APPROVAL=tag + "@" + self.sha):
                with self.assertRaises(ValueError):
                    policy.require_approval()

    @mock.patch.object(policy.subprocess, "check_output")
    def test_tag_must_still_point_at_the_checked_out_revision(self, git):
        other = "b" * 40
        ref = "refs/tags/" + self.tag
        lightweight = f"{self.sha}\t{ref}"
        annotated = f"{other}\t{ref}\n{self.sha}\t{ref}^{{}}"
        for refs in (lightweight, annotated):
            git.side_effect = [refs, self.sha]
            policy.verify_checkout()
            for wrong_refs, head in ((refs, other), (refs.replace(self.sha, other), self.sha),
                                     ("", self.sha), (refs.replace(ref, ref + "0"), self.sha)):
                git.side_effect = [wrong_refs, head]
                with self.assertRaises(ValueError):
                    policy.verify_checkout()
        with mock.patch.dict(os.environ, GITHUB_REF="refs/heads/" + self.tag):
            with self.assertRaises(ValueError):
                policy.verify_checkout()

    def test_release_graph_orders_guards_before_publication(self):
        text = (Path(__file__).resolve().parents[1] / ".github/workflows/release.yml").read_text()
        jobs = dict(re.findall(r"^  ([\w-]+):\n(.*?)(?=^  [\w-]+:|\Z)", text, re.M | re.S))
        github = jobs["create-github-release"]
        self.assertIn("needs: [release-gate]", github)
        self.assertLess(github.index("scripts/release_policy.py"), github.index("release-gate.py publish"))
        for name, targets in [("publish-web-npm", ["npm"]), ("publish-android-maven", ["maven"]),
                              ("publish-crates-io", ["ogre-core", "ogre-assets", "ogre-render"])]:
            job = jobs[name]
            self.assertIn("needs: [release-gate, create-github-release]", job)
            start = job.index("scripts/release_policy.py")
            self.assertIn("vars.OGREWM_RELEASE_APPROVAL", job[:start])
            for target in targets:
                command = {"npm": "npm publish", "maven": ":publishReleasePublicationToGitHubPackagesRepository"}
                publish = job.index(command.get(target, "cargo publish --locked -p " + target))
                self.assertLess(start, publish)
                self.assertTrue(job[:publish].splitlines()[-2].strip() == "python3 -B scripts/release_policy.py")
                readback = re.search(r"release-gate\.py readback \S+ " + re.escape(target) + r"$", job, re.M)
                self.assertIsNotNone(readback)
                self.assertLess(publish, readback.start())
                start = readback.end()


class Response(io.BytesIO):
    status = 200


class RegistryTests(unittest.TestCase):
    def setUp(self):
        self.request = urllib.request.Request("https://example.invalid/file")
        self.payload = b"synthetic registry candidate"
        self.digest = hashlib.sha256(self.payload).hexdigest()
        patcher = mock.patch.object(urllib.request, "build_opener")
        self.open = patcher.start().return_value.open
        self.addCleanup(patcher.stop)

    def verify(self):
        registry.verify_download(self.request, len(self.payload), self.digest)

    def test_bytes_checked_with_exact_size(self):
        self.open.return_value = Response(self.payload)
        self.verify()
        for wrong in (b"", self.payload[:-1], self.payload + b"!", b"!" * len(self.payload)):
            self.open.return_value = Response(wrong)
            with self.assertRaises(ValueError):
                self.verify()
        for n in (0, 512 * 1024**2 + 1):
            with self.assertRaises(ValueError):
                registry.verify_download(self.request, n, self.digest)

    @mock.patch.object(registry.time, "sleep")
    def test_transient_missing_retry_is_bounded_and_auth_errors_fail(self, sleep):
        def error(code):
            return urllib.error.HTTPError(self.request.full_url, code, "test", {}, None)
        self.open.side_effect = [error(404), Response(self.payload)]
        self.verify()
        sleep.assert_called_once()
        for code, tries in [(401, 1), (403, 1), (404, 5), (503, 5)]:
            self.open.reset_mock()
            self.open.side_effect = [error(code) for _ in range(tries)]
            with self.assertRaises(ValueError):
                self.verify()
            self.assertEqual(self.open.call_count, tries)

    @mock.patch.dict(os.environ, GITHUB_ACTOR="sample", GITHUB_TOKEN="synthetic",
                     GITHUB_REPOSITORY="Example/Project")
    def test_every_registry_and_maven_redirect_isolation(self):
        files = ["ogre-wm-sdk-9.8.7.tgz"]
        for name in ("ogre-core", "ogre-assets", "ogre-render"):
            files.append(f"crates/{name}-9.8.7.crate")
        for suffix in (".aar", ".module", ".pom", "-sources.jar"):
            files.append("maven/ogre-sdk-9.8.7" + suffix)
        manifest = {"tag": "v9.8.7", "sha256": dict.fromkeys(files, self.digest)}
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            for name in files:
                (path / name).parent.mkdir(exist_ok=True)
                (path / name).write_bytes(self.payload)
            self.open.side_effect = [Response(self.payload) for _ in files]
            for target in ("npm", "ogre-core", "ogre-assets", "ogre-render", "maven"):
                registry.verify_registry(path, manifest, target)
            with self.assertRaises(ValueError):
                registry.verify_registry(path, manifest, "other")
        requests = [call.args[0] for call in self.open.call_args_list]
        self.assertEqual(len(requests), len(files))
        self.assertEqual(requests[0].full_url, "https://registry.npmjs.org/@ogre-wm/sdk/-/sdk-9.8.7.tgz")
        self.assertEqual([r.host for r in requests[1:4]], ["static.crates.io"] * 3)
        for req in requests[:4]:
            self.assertFalse(req.has_header("Authorization"))
        for req in requests[4:]:
            self.assertEqual(req.host, "maven.pkg.github.com")
            self.assertTrue(req.has_header("Authorization"))
            redirect = registry.SecureRedirect()
            other = redirect.redirect_request(req, None, 302, "", {}, "https://example.invalid/other")
            self.assertFalse(other.has_header("Authorization"))
            with self.assertRaises(ValueError):
                redirect.redirect_request(req, None, 302, "", {}, "http://example.invalid/other")
