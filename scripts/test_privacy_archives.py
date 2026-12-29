"""Synthetic regression tests. No real identities or packaged product data."""
import bz2
import gzip
import importlib.util
import io
import lzma
from pathlib import Path
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
import zipfile


SCRIPT = Path(__file__).with_name("privacy-scan.py")
spec = importlib.util.spec_from_file_location("privacy_archives", SCRIPT)
privacy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(privacy)

CANARY = b"/" + b"Us" + b"ers" + b"/synthetic-fixture/src"


def zipped(name="part", data=b"public", *, comment=b"", extra=b"", note=b"", mode=0):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.comment = comment
        item = zipfile.ZipInfo(name)
        item.comment = note
        item.extra = extra
        item.external_attr = mode << 16
        z.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED)
    return buf.getvalue()


def tarred(name="package/file", data=b"public", **attributes):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as t:
        item = tarfile.TarInfo(name)
        item.size = len(data)
        for key, value in attributes.items():
            setattr(item, key, value)
        t.addfile(item, io.BytesIO(data))
    return buf.getvalue()


class ArchivePrivacyTests(unittest.TestCase):
    def detected(self, data):
        scan = privacy.Scan()
        scan.payload(data)
        self.assertIn("non-CI home directory", scan.findings)

    def rejected(self, data):
        with self.assertRaises((ValueError, zipfile.BadZipFile, tarfile.TarError)):
            privacy.Scan().payload(data)

    def test_wide_binary_strings_and_nested_metadata(self):
        for codec in ("utf-16-le", "utf-16-be"):
            for width in (0, 2038):
                marker = (("x" * width) + CANARY.decode()).encode(codec)
                with self.subTest(codec=codec, width=width):
                    self.detected(b"\xff" + marker + b"\x00")
                    self.detected(zipped("child.jar", zipped(note=marker)))
                    self.detected(zipped(comment=marker))
            scan = privacy.Scan()
            scan.content(("gh" + "p_" + "0"*36).encode(codec))
            self.assertIn("recognizable token", scan.findings)
            clean = privacy.Scan()
            clean.content(("/" + "home/runner/work/public").encode(codec))
            self.assertFalse(clean.findings)

    def test_nested_zip_metadata_including_local_and_central_extra_fields(self):
        extra = struct.pack("<HH", 0xCAFE, len(CANARY)) + CANARY
        clean = b"x" * len(CANARY)
        both = zipped(extra=extra)
        self.assertEqual(both.count(CANARY), 2)
        for location, sample in (
            ("archive", zipped(comment=CANARY)),
            ("member", zipped(note=CANARY)),
            ("directory", zipped("folder/", b"", note=CANARY)),
            ("central only", both.replace(CANARY, clean, 1)),
            ("local only", clean.join(both.rsplit(CANARY, 1))),
        ):
            with self.subTest(location=location):
                self.detected(gzip.compress(tarred("package/classes.jar", sample)))

    def test_tar_ownership_and_pax_metadata(self):
        value = CANARY.decode()
        for field in ({"uname": value}, {"gname": value},
                      {"pax_headers": {"comment": value}},
                      {"pax_headers": {value: "example"}}):
            with self.subTest(field=next(iter(field))):
                self.detected(zipped("example.crate", gzip.compress(tarred(**field))))

    def test_gzip_extra_original_name_and_comment(self):
        gz = gzip.compress(tarred(), mtime=0)
        for flag, value in [(4, struct.pack("<H", len(CANARY)) + CANARY),
                            (8, CANARY + b"\0"), (16, CANARY + b"\0")]:
            with self.subTest(flag=flag):
                self.detected(gz[:3] + bytes([flag]) + gz[4:10] + value + gz[10:])

    def test_unsafe_and_duplicate_member_names(self):
        for name in ("../x", "a/../x", "/part", "C:/file", "a\\..\\x", "a//x", "a/./x"):
            for make in (zipped, tarred):
                with self.subTest(archive=make.__name__, name=name):
                    self.rejected(make(name))
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z:
            z.writestr("./part", b"first")
            z.writestr("part", b"second")
        self.rejected(buf.getvalue())
        self.rejected(zipped("fileXsuffix").replace(b"fileXsuffix", b"file\0suffix"))

    def test_symlinks_and_special_entries_fail_closed(self):
        for mode in (stat.S_IFLNK, stat.S_IFIFO):
            self.rejected(zipped(data=b"../part", mode=mode))
        for kind in (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.FIFOTYPE):
            self.rejected(tarred(data=b"", type=kind, linkname="../part"))
        self.rejected(zipped("folder/", data=b"hidden"))

    def test_refuse_concatenation_and_trailing_payloads(self):
        gz = gzip.compress(tarred())
        for sample in (gz + gz, gz + b"extra", tarred() + b"extra",
                       zipped() + b"extra", zipped(data=CANARY) + zipped()):
            self.rejected(sample)

    def test_depth_and_total_limits(self):
        with mock.patch.object(privacy, "MAX_DEPTH", 1):
            self.rejected(zipped(data=zipped()))
        with mock.patch.object(privacy, "MAX_TOTAL", 1024):
            self.rejected(gzip.compress(tarred(data=b"x" * 4096)))

        # Repeated tiny compressed members can otherwise bypass the aggregate
        # budget when most of the expansion is tar headers and padding.
        with mock.patch.object(privacy, "MAX_TOTAL", 15000):
            scan = privacy.Scan()
            scan.payload(gzip.compress(tarred()))
            with self.assertRaises(ValueError):
                scan.payload(gzip.compress(tarred()))

    def test_valid_release_formats(self):
        for wrap in (gzip.compress, bz2.compress, lzma.compress, bytes):
            with self.subTest(wrapper=wrap.__name__):
                scan = privacy.Scan()
                scan.payload(wrap(tarred("./package/sdk.aar", zipped("classes.jar", zipped()))))
                self.assertEqual(scan.objects, 4)
                self.assertFalse(scan.findings)

    def test_corrupt_disguised_and_unsupported_archives_have_redacted_errors(self):
        gz = gzip.compress(tarred())
        for name, sample in (("test.jar", b"plain"), ("test.crate", zipped()),
                             ("nested.zip", zipped("test.aar", b"not an archive")),
                             ("test.7z", b"fixture"), ("test.tgz", gz[:-4]),
                             ("test.tgz", gz[:10] + b"invalid"), ("test.zip", zipped()[:40])):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp) / name
                path.write_bytes(sample)
                result = subprocess.run([sys.executable, "-B", str(SCRIPT), str(path)], capture_output=True)
                self.assertEqual(result.returncode, 1)
                self.assertIn(b"failed closed", result.stderr)
                self.assertNotIn(b"Traceback", result.stderr)
                self.assertNotIn(name.encode(), result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
