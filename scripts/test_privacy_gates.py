import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest import mock
import zipfile

SCRIPTS=Path(__file__).resolve().parent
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
        for name,data in (("OgreWM-Web-SDK-Tarball/ogre-wm-sdk-9.8.7.tgz",b"fixture-sdk"),
                          ("OgreMobile-Android-AAR/ogre-sdk-release.aar",b"fixture-aar"),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7.aar",b"fixture-aar"),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7.pom",b"fixture-pom"),
                          ("OgreWM-Android-Maven/ogre-sdk-9.8.7-sources.jar",b"fixture-source")):
            p=self.inputs/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(data)
        for crate in ("ogre-core","ogre-assets","ogre-render"):
            p=self.inputs/"OgreWM-Rust-Crates"/f"{crate}-9.8.7.crate"
            p.parent.mkdir(exist_ok=True);p.write_bytes(b"fixture-crate")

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
        with self.assertRaises(release.GateError): self.gate(remote={"assets":[{"name":release.AAR,"digest":"sha256:"+"0"*64}]})
        self.output=Path(self.temp.name)/"verified2"
        (self.inputs/"OgreWM-Rust-Crates"/"ogre-render-9.8.7.crate").unlink()
        with self.assertRaises(release.GateError): self.gate()

    def test_pin_only_does_not_trust_existing_different_payload(self):
        malicious=zip_bytes({**self.ios_payload,"OgreMobile.xcframework/ios-arm64/libogre_mobile.a":b"other"})
        pin=hashlib.sha256(malicious).hexdigest()
        with self.assertRaises(release.GateError):
            self.gate(pin=pin,remote={"assets":[{"name":release.IOS,"digest":"sha256:"+pin}]},download=lambda asset,path:path.write_bytes(malicious))

    def test_existing_same_members_different_zip_metadata_is_safe(self):
        # Different zip order, same content, with matching pinned bytes.
        alternative=zip_bytes(dict(reversed(list(self.ios_payload.items()))))
        pin=hashlib.sha256(alternative).hexdigest()
        self.gate(pin=pin,remote={"assets":[{"name":release.IOS,"digest":"sha256:"+pin}]},download=lambda asset,path:path.write_bytes(alternative))
        self.assertEqual(release.sha(self.output/release.IOS),pin)
        with mock.patch.object(release,"swift_pin",return_value=pin):
            (self.output/"unexpected").mkdir()
            with self.assertRaises(release.GateError): release.checked_manifest(self.output)

if __name__=="__main__":
    unittest.main()
