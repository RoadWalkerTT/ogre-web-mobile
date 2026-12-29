import hashlib
import importlib.util
import io
from itertools import permutations, product
import json
import os
import re
import shutil
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
import zipfile

SCRIPTS=Path(__file__).resolve().parent
if str(SCRIPTS) not in sys.path:
    sys.path.insert(0,str(SCRIPTS))
def load(name,filename):
    spec=importlib.util.spec_from_file_location(name,SCRIPTS/filename)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module
privacy=load("privacy_scan_test","privacy-scan.py")
release=load("release_gate_test","release-gate.py")

def zip_bytes(files):
    b=io.BytesIO()
    with zipfile.ZipFile(b,"w") as z:
        for n,data in files.items(): z.writestr(n,data)
    return b.getvalue()

def tar_gz_bytes(name,data):
    b=io.BytesIO()
    with tarfile.open(fileobj=b,mode="w:gz") as t:
        entry=tarfile.TarInfo(name)
        entry.size=len(data)
        t.addfile(entry,io.BytesIO(data))
    return b.getvalue()

def synthetic_release(tag,files):
    assets=[]
    for ident,(name,payload) in enumerate(sorted(files.items()),1):
        assets.append({"name":name,"id":ident,"state":"uploaded","size":len(payload),
            "digest":"sha256:"+hashlib.sha256(payload).hexdigest(),
            "url":f"https://api.github.com/repos/example/project/releases/assets/{ident}",
            "browser_download_url":f"https://github.com/example/project/releases/download/{tag}/{name}"})
    return {"tag_name":tag,"id":21,"draft":False,"prerelease":False,"assets":assets}

def synthetic_home():
    # Generated only in memory. Do not commit example strings matching the gate.
    return b"/"+b"Users"+b"/"+b"synthetic-identity"+b"/.cargo/registry/src"

class PrivacyTests(unittest.TestCase):
    def test_home_email_token_and_ci_allowlist(self):
        s=privacy.Scan()
        s.content(b"/"+b"home/runner/work/public")
        self.assertFalse(s.findings)
        s.content(synthetic_home()+b" "+b"sample"+b"@"+b"gmail"+b".com"+b" "+b"ghp"+b"_"+b"Z"*36)
        self.assertEqual(s.findings,{"non-CI home directory":1,"consumer email":1,"recognizable token":1})

    def test_nested_jar_tar_zip(self):
        buffer=io.BytesIO()
        payload=zip_bytes({"nested.jar":zip_bytes({"synthetic.dat":synthetic_home()})})
        with tarfile.open(fileobj=buffer,mode="w:gz") as t:
            info=tarfile.TarInfo("package/sdk.zip");info.size=len(payload)
            t.addfile(info,io.BytesIO(payload))
        s=privacy.Scan();s.payload(buffer.getvalue())
        self.assertEqual(s.findings,{"non-CI home directory":1})

    def test_identity_metadata_redacted(self):
        s=privacy.Scan()
        s.metadata(b"author Alias <alias"+b"@users.noreply.github.com> 0 +0000\ncommitter GitHub <noreply"+b"@github.com> 0 +0000\n\nmessage")
        self.assertFalse(s.findings)
        s.metadata(b"tagger Alias <alias"+b"@"+b"gmail"+b".com> 0 +0000\n\nmessage")
        self.assertEqual(s.findings,{"non-noreply Git identity":1})

    def test_cli_failure_does_not_print_value(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td)/"fixture.bin";p.write_bytes(synthetic_home())
            r=subprocess.run(["python3",str(SCRIPTS/"privacy-scan.py"),str(p)],capture_output=True)
            self.assertEqual(r.returncode,1)
            self.assertNotIn(synthetic_home(),r.stdout+r.stderr)
            self.assertIn(b"redacted",r.stdout)


    def test_property_canary_is_detected_through_every_nesting_order(self):
        def wrap(data, kind):
            if kind == "zip":
                return zip_bytes({"part": data})
            raw = io.BytesIO()
            with tarfile.open(fileobj=raw, mode="w:gz") as tar:
                item = tarfile.TarInfo("part")
                item.size = len(data)
                tar.addfile(item, io.BytesIO(data))
            return raw.getvalue()

        for depth in range(5):
            for order in product(("zip", "tar"), repeat=depth):
                for sensitive in (True, False):
                    with self.subTest(order=order, sensitive=sensitive):
                        data = synthetic_home() if sensitive else b"public"
                        for kind in order:
                            data = wrap(data, kind)
                        scan = privacy.Scan()
                        scan.payload(data)
                        self.assertEqual(scan.objects, depth + 1)
                        self.assertEqual(scan.findings, {"non-CI home directory": 1} if sensitive else {})

    def test_property_history_covers_every_local_ref_and_deduplicates_shared_objects(self):
        # The primary branch is clean throughout. A checkout unable to see
        # the PR refs cannot establish that remote history is clean.
        with tempfile.TemporaryDirectory() as directory:
            env = {"PATH": os.environ["PATH"], "HOME": directory, "GIT_CONFIG_NOSYSTEM": "1"}
            for role in ("AUTHOR", "COMMITTER"):
                env["GIT_" + role + "_NAME"] = "Fixture"
                env["GIT_" + role + "_EMAIL"] = "fixture" + "@users.noreply.github.com"

            def git(*args, data=b""):
                return subprocess.run(["git", *args], cwd=directory, env=env, input=data,
                                      capture_output=True, check=True).stdout.strip().decode()

            def commit(data):
                blob = git("hash-object", "-w", "--stdin", data=data)
                tree = git("mktree", data=f"100644 blob {blob}\tfile\n".encode())
                return git("commit-tree", tree, "-m", "Synthetic fixture")

            git("init", "--bare", "--initial-branch=main")
            git("update-ref", "refs/heads/main", commit(b"public"))
            refs = ["refs/pull/1/head", "refs/pull/2/merge", "refs/tags/snapshot",
                    "refs/heads/other", "refs/remotes/origin/candidate"]

            def check_count(index):
                result = subprocess.run(
                    ["python3", "-B", str(SCRIPTS / "privacy-scan.py"), "--history"],
                    cwd=directory, env=env, capture_output=True)
                self.assertEqual(result.returncode, int(index > 0))
                self.assertNotIn(synthetic_home(), result.stdout + result.stderr)
                if index:
                    self.assertIn(f"non-CI home directory: {index} matches".encode(), result.stdout)

            check_count(0)
            for index, ref in enumerate(refs, 1):
                with self.subTest(ref=ref):
                    oid = commit(synthetic_home() + str(index).encode())
                    git("update-ref", ref, oid)
                    # Check coverage before the alias could mask a missed ref.
                    check_count(index)
                    git("update-ref", f"refs/pull/{index + 10}/head", oid)
                    check_count(index)


class RustflagsShellTests(unittest.TestCase):
    def run_flags(self, overrides=None, extra=()):
        # Run the platform's actual Bash under strict mode. Override only
        # when reproducing a historical shell version locally.
        shell=os.environ.get("OGRE_TEST_BASH", "/bin/bash")
        env={"PATH": os.environ["PATH"], "HOME": "/build-home",
             "ROOT_DIR": "/project", "CARGO_HOME": "/cargo-input",
             "RUSTUP_HOME": "/rustup-input", "CARGO_TARGET_DIR": "/target-input"}
        env.update(overrides or {})
        result=subprocess.run([shell,"-c",
            'set -euo pipefail; source "$1"; shift; '
            'ogre_privacy_rustflags aarch64-apple-ios "$@"; '
            'printf "%s" "$CARGO_ENCODED_RUSTFLAGS"',
            "privacy-test",str(SCRIPTS/"privacy-rustflags.sh"),*extra],
            env=env,capture_output=True,check=True)
        return result.stdout.decode().split(chr(31))

    def test_unset_empty_and_whitespace_only_flags_under_nounset(self):
        for overrides in ({}, {"RUSTFLAGS":""}, {"RUSTFLAGS":"  	  "}):
            with self.subTest(overrides=overrides):
                flags=self.run_flags(overrides)
                self.assertIn("--remap-path-prefix=/build-home=/build-home",flags)
                self.assertIn("--remap-path-prefix=/project=/ogre-src",flags)
                self.assertTrue(all(flags))

    def test_preserve_configured_flags_and_append_linker_option(self):
        cases=({"RUSTFLAGS":"-C opt-level=2"},
               {"CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS":"-C opt-level=2"},
               {"CARGO_ENCODED_RUSTFLAGS":"-C"+chr(31)+"opt-level=2"})
        for overrides in cases:
            with self.subTest(overrides=overrides):
                flags=self.run_flags(overrides,("-C","link-arg=-Wl,-z,max-page-size=16384"))
                self.assertEqual(flags[:2],["-C","opt-level=2"])
                self.assertEqual(flags[-2:],["-C","link-arg=-Wl,-z,max-page-size=16384"])

    def test_remap_flags_preserve_spaces_in_paths(self):
        flags=self.run_flags({"ROOT_DIR":"/project with spaces"})
        self.assertIn("--remap-path-prefix=/project with spaces=/ogre-src",flags)



    def test_property_strict_shell_preserves_precedence_and_spaces(self):
        target = "CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS"
        for encoded, generic, platform in product((False, True), repeat=3):
            for separator in (" ", "  ", "\t"):
                env = {"ROOT_DIR": "/fixture path/tree"}
                if platform:
                    env[target] = "-C" + separator + "opt-level=1"
                if generic:
                    env["RUSTFLAGS"] = "-C" + separator + "opt-level=2"
                if encoded:
                    env["CARGO_ENCODED_RUSTFLAGS"] = "-C" + chr(31) + "opt-level=3"
                with self.subTest(encoded=encoded, generic=generic, platform=platform, separator=separator):
                    flags = self.run_flags(env)
                    level = 3 if encoded else 2 if generic else 1 if platform else 0
                    self.assertEqual([x for x in flags if not x.startswith("--remap-path-prefix=")],
                                     ["-C", f"opt-level={level}"] if level else [])
                    self.assertIn("--remap-path-prefix=/fixture path/tree=/ogre-src", flags)


class VersionSyncTests(unittest.TestCase):
    def test_property_release_versions_agree_across_targets_and_lockfiles(self):
        project = SCRIPTS.parent
        android = Path("apps/mobile-shell/android")
        packages = [Path("package.json"), Path("packages/sdk/package.json"), Path("apps/web-demo/package.json")]
        crates = [p.relative_to(project) for p in (project / "crates").glob("*/Cargo.toml")]
        manifests = [Path("Cargo.toml"), Path("Cargo.lock"), Path("package-lock.json"),
                     android / "app/build.gradle.kts", android / "ogre-sdk/build.gradle.kts", *packages, *crates]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for rel in [Path("scripts/sync-version.sh"), *manifests]:
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(project / rel, root / rel)
            # Vary each semver component independently. Reapply the last
            # version to verify that a second sync leaves the bytes intact.
            versions = [(2, 0, 0), (2, 18, 0), (2, 18, 37), (2, 18, 37)]
            for i, (major, minor, patch) in enumerate(versions):
                version = f"{major}.{minor}.{patch}"
                with self.subTest(version=version, iteration=i):
                    before = [(root / f).read_bytes() for f in manifests]
                    subprocess.run(["bash", "scripts/sync-version.sh", version], cwd=root,
                                   check=True, capture_output=True)
                    if i and versions[i] == versions[i - 1]:
                        for f, previous in zip(manifests, before):
                            self.assertTrue(previous == (root / f).read_bytes(), str(f))
                    cargo = (root / "Cargo.toml").read_text()
                    self.assertIn(f'[workspace.package]\nversion = "{version}"', cargo)
                    for rel in crates:
                        # Match every section, including target-specific overrides with features.
                        pins = re.findall(r'^ogre-[\w-]+ = \{ version = "([^"]+)"', (root / rel).read_text(), re.M)
                        self.assertTrue(all(pin == version for pin in pins), str(rel))
                    versions_in_lock = re.findall(r'name = "ogre-[\w-]+"\nversion = "([^"]+)"', (root / "Cargo.lock").read_text())
                    self.assertEqual(versions_in_lock, [version] * len(crates))
                    lock = json.loads((root / "package-lock.json").read_text())
                    self.assertEqual(lock["version"], version)
                    for rel in packages:
                        key = "" if rel.parent == Path(".") else rel.parent.as_posix()
                        for data in (json.loads((root / rel).read_text()), lock["packages"][key]):
                            self.assertEqual(data["version"], version)
                            if key == "apps/web-demo":
                                self.assertEqual(data["dependencies"]["@ogre-wm/sdk"], version)
                    app = (root / android / "app/build.gradle.kts").read_text()
                    self.assertIn(f'versionName = "{version}"', app)
                    self.assertIn(f"versionCode = {major * 10000 + minor * 100 + patch}", app)
                    self.assertIn(f'version = "{version}"', (root / android / "ogre-sdk/build.gradle.kts").read_text())


class ReleaseGateTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root=Path(self.temp.name);self.inputs=self.root/"inputs";self.output=self.root/"verified"
        self.tag="v9.8.7"
        self.env=mock.patch.dict(os.environ,{"GITHUB_REF_NAME":self.tag,"GITHUB_SHA":"a"*40,"GITHUB_REPOSITORY":"example/project"})
        self.env.start();self.addCleanup(self.env.stop)
        self.ios_payload={"OgreMobile.xcframework/Info.plist":b"plist",
          "OgreMobile.xcframework/ios-arm64/libogre_mobile.a":b"archive1",
          "OgreMobile.xcframework/ios-arm64-simulator/libogre_mobile.a":b"archive2"}
        self.ios=self.inputs/"OgreMobile-iOS-XCFramework"/release.IOS
        self.ios.parent.mkdir(parents=True)
        self.ios.write_bytes(zip_bytes(self.ios_payload))
        (self.ios.parent/(release.IOS+".sha256")).write_text(f"{release.sha(self.ios)}  {release.IOS}\n")
        jar=zip_bytes({"fixture.txt":b"fixture-source"})
        self.aar=zip_bytes({"classes.jar":jar})
        sdk=tar_gz_bytes("package/index.js",b"fixture-sdk")
        for name,data in (("OgreWM-Web-SDK-Tarball/ogre-wm-sdk-9.8.7.tgz",sdk),
                          ("OgreMobile-Android-AAR/ogre-sdk-release.aar",self.aar),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7.aar",self.aar),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7.pom",b"fixture-pom"),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7-sources.jar",jar)):
            p=self.inputs/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(data)
        for crate in ("ogre-core","ogre-assets","ogre-render"):
            p=self.inputs/"OgreWM-Rust-Crates"/f"{crate}-9.8.7.crate"
            p.parent.mkdir(exist_ok=True);p.write_bytes(tar_gz_bytes(crate+"/src/lib.rs",b"fixture-crate"))

    def gate(self,pin=None,remote=None,download=None):
        # Real scanner runs on the synthetic inputs. Fake the remote API only.
        with mock.patch.object(release,"swift_pin",return_value=pin or release.sha(self.ios)), mock.patch.object(release,"remote_release",return_value=remote), mock.patch.object(release,"download",side_effect=download):
            release.gate(self.inputs,self.output)

    def test_verified_manifest_and_mutation(self):
        self.gate()
        with mock.patch.object(release,"swift_pin",return_value=release.sha(self.ios)):
            self.assertEqual(release.checked_manifest(self.output)["tag"],self.tag)
            (self.output/release.AAR).write_bytes(b"mutated")
            with self.assertRaises(release.GateError): release.checked_manifest(self.output)

    def test_missing_candidate_and_existing_overwrite_fail(self):
        with self.assertRaises(release.GateError): self.gate(remote=synthetic_release(self.tag,{release.AAR:b"other"}))
        self.output=Path(self.temp.name)/"verified2"
        (self.inputs/"OgreWM-Rust-Crates"/"ogre-render-9.8.7.crate").unlink()
        with self.assertRaises(release.GateError): self.gate()

    def test_pin_only_does_not_trust_existing_different_payload(self):
        malicious=zip_bytes({**self.ios_payload,"OgreMobile.xcframework/ios-arm64/libogre_mobile.a":b"other"})
        pin=hashlib.sha256(malicious).hexdigest()
        with self.assertRaises(release.GateError):
            self.gate(pin=pin,remote=synthetic_release(self.tag,{release.IOS:malicious}),download=lambda asset,path:path.write_bytes(malicious))

    def test_existing_same_members_different_zip_metadata_is_safe(self):
        # Different zip order, same content, with matching pinned bytes.
        alternative=zip_bytes(dict(reversed(list(self.ios_payload.items()))))
        pin=hashlib.sha256(alternative).hexdigest()
        self.gate(pin=pin,remote=synthetic_release(self.tag,{release.IOS:alternative}),download=lambda asset,path:path.write_bytes(alternative))
        self.assertEqual(release.sha(self.output/release.IOS),pin)
        with mock.patch.object(release,"swift_pin",return_value=pin):
            (self.output/"unexpected").mkdir()
            with self.assertRaises(release.GateError): release.checked_manifest(self.output)


    def test_property_all_verified_assets_and_source_fields_are_bound(self):
        self.gate()
        with mock.patch.object(release, "swift_pin", return_value=release.sha(self.ios)):
            manifest = release.checked_manifest(self.output)
            for name in manifest["sha256"]:
                path = self.output / name
                original = path.read_bytes()
                with self.subTest(member=name):
                    try:
                        path.write_bytes(original + b"changed")
                        with self.assertRaises(release.GateError):
                            release.checked_manifest(self.output)
                    finally:
                        path.write_bytes(original)
            for key, value in (("GITHUB_REF_NAME", "v1.2.3"), ("GITHUB_SHA", "b" * 40)):
                with mock.patch.dict(os.environ, {key: value}), self.assertRaises(release.GateError):
                    release.checked_manifest(self.output)
            self.assertEqual(release.checked_manifest(self.output), manifest)

    def test_property_swiftpm_zip_order_can_change_but_contents_cannot(self):
        for order in permutations(self.ios_payload):
            with self.subTest(order=order):
                path = self.root / "alternative.zip"
                path.write_bytes(zip_bytes({key: self.ios_payload[key] for key in order}))
                self.assertEqual(release.entries(path), release.entries(self.ios))
                path.write_bytes(zip_bytes({"nested/" + key: self.ios_payload[key] for key in order}))
                with self.assertRaises(release.GateError):
                    release.entries(path)


if __name__=="__main__":
    unittest.main()
