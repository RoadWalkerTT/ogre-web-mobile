#!/usr/bin/env python3
"""Offline, redacted privacy/secret guard for source, Git metadata and release archives.

No credential validation, network calls or raw matched values. This is a conservative
pattern-based guard, not proof that a repository or artifact contains no sensitive data.
"""
import argparse
import bz2
import io
import lzma
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import tarfile
import zipfile
import zlib

MAX_MEMBER = 512 * 1024 * 1024
MAX_TOTAL = 2 * 1024 * 1024 * 1024
MAX_DEPTH = 8
MAX_ENTRIES = 10000
ZIP_TYPES = (".zip", ".jar", ".aar", ".apk", ".ipa")
TAR_TYPES = (".tar", ".gz", ".tgz", ".crate", ".bz2", ".xz")
# Known CI and documentation placeholders; do not add real developer identities.
# Match ASCII text within UTF-16LE/BE at either byte alignment. Bound long runs
# and retain enough overlap for the longest credential pattern to cross a window.
WIDE_TEXT = re.compile(rb"[\x20-\x7e](?:\x00[\x20-\x7e]){4,2047}")
HOME_ALLOW = {b"runner", b"runneradmin", b"user", b"username", b"yourname", b"your-user", b"example"}
HOME_RE = re.compile(rb"(?:/Users/|/home/|[A-Za-z]:[\\/]Users[\\/])([A-Za-z0-9_.-]{1,80})[/\\]")
# Consumer mailboxes in content are distinct from company/public contact addresses.
CONSUMER_EMAIL = re.compile(rb"(?i)(?<=[A-Z0-9.!#$%&'*+/=?^_`{|}~-])@(?:gmail\.com|googlemail\.com|hotmail\.[a-z.]+|outlook\.com|live\.[a-z.]+|yahoo\.[a-z.]+|icloud\.com|me\.com|mac\.com|aol\.com|protonmail\.com|proton\.me|qq\.com|163\.com|126\.com)(?![A-Z0-9.-])")
PRIVATE_KEY = re.compile(rb"-----BEGIN (?:RSA |EC |DSA |OPENSSH |ENCRYPTED )?PRIVATE KEY-----")
TOKEN = re.compile(rb"(?<![A-Za-z0-9_])(?:gh[pousr]_[A-Za-z0-9]{30,255}|github_pat_[A-Za-z0-9_]{40,255}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[A-Za-z0-9-]{16,255}|sk-(?:proj-|svcacct-)?[A-Za-z0-9_-]{20,255})(?![A-Za-z0-9_])")
CREDENTIAL_URL = re.compile(rb"(?i)(?:https?|postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis)://[A-Za-z0-9._%+-]+:[^\s/@<>]{4,256}@")
META_LINE = re.compile(rb"^(?:author|committer|tagger) .+ <([^<>]+)> [0-9]+ [+-][0-9]{4}$", re.M)
NOREPLY = re.compile(rb"(?:[A-Za-z0-9+_.-]+@users\.noreply\.github\.com|noreply@github\.com)", re.I)

class Scan:
    def __init__(self):
        self.findings = {}
        self.total = 0
        self.objects = 0

    def finding(self, category):
        self.findings[category] = self.findings.get(category, 0) + 1

    def content(self, data):
        self.patterns(data)
        if b"\0" not in data:
            return
        pos = 0
        while match := WIDE_TEXT.search(data, pos):
            self.patterns(match[0][::2])
            pos = match.end()
            if match.end() - match.start() == 4095:
                pos -= 1023

    def patterns(self, data):
        for match in HOME_RE.finditer(data):
            if match[1].lower() not in HOME_ALLOW:
                self.finding("non-CI home directory")
        for pattern, category in ((CONSUMER_EMAIL,"consumer email"), (PRIVATE_KEY,"private key"),
                                  (TOKEN,"recognizable token"), (CREDENTIAL_URL,"credential URL")):
            for _ in pattern.finditer(data):
                self.finding(category)

    def member(self, name, size, seen):
        if size < 0 or size > MAX_MEMBER or self.total + size > MAX_TOTAL or len(seen) >= MAX_ENTRIES:
            raise ValueError("archive member limit")
        # A root ./ is common in tarballs. Reject alternate spellings and aliases.
        path = name.removeprefix("./").removesuffix("/")
        if (not path or "\\" in name or "\0" in name or ":" in name
                or any(part in ("", ".", "..") for part in path.split("/")) or path in seen):
            raise ValueError("unsafe or duplicate archive path")
        seen.add(path)
        self.content(name.encode("utf-8", "surrogateescape"))

    def zip_payload(self, data, depth):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            # The end-of-central-directory record is 22 bytes plus its comment.
            end = len(data) - 22 - len(z.comment)
            first = min((i.header_offset for i in z.infolist()), default=z.start_dir)
            if first != 0 or data[end:end+4] != b"PK\x05\x06":
                raise ValueError("unexpected leading or trailing zip data")
            self.content(z.comment)
            seen = set()
            for item in z.infolist():
                self.member(item.orig_filename, item.file_size, seen)
                mode = stat.S_IFMT(item.external_attr >> 16)
                if (item.flag_bits & 1 or item.filename != item.orig_filename
                        or mode not in (0, stat.S_IFDIR if item.is_dir() else stat.S_IFREG)
                        or (item.is_dir() and item.file_size)):
                    raise ValueError("unsupported zip member")
                self.content(item.comment)
                self.content(item.extra)
                # ZipInfo.extra comes from the directory. The local header may
                # store a different extra field, even for the same file bytes.
                offset = item.header_offset
                name_len, extra_len = struct.unpack_from("<HH", data, offset + 26)
                start = offset + 30 + name_len
                if start + extra_len + item.compress_size > z.start_dir:
                    raise ValueError("invalid zip member bounds")
                local_extra = data[start:start+extra_len]
                if local_extra != item.extra:
                    self.content(local_extra)
                # Also validate local names and CRCs on empty directory entries.
                content = z.read(item)
                if len(content) != item.file_size:
                    raise ValueError("invalid zip member size")
                if not item.is_dir():
                    self.payload(content, depth+1, item.filename)

    def decompress_tar(self, data):
        # Bound expansion before the tar parser handles PAX and GNU long names.
        limit = min(MAX_MEMBER, MAX_TOTAL - self.total)
        if data.startswith(b"\x1f\x8b"):
            decoder = zlib.decompressobj(16 + zlib.MAX_WBITS)
        elif data.startswith(b"BZh"):
            decoder = bz2.BZ2Decompressor()
        else:
            decoder = lzma.LZMADecompressor(memlimit=MAX_MEMBER)
        raw = decoder.decompress(data, limit + 1)
        if len(raw) > limit or not decoder.eof or decoder.unused_data:
            raise ValueError("oversized, truncated or concatenated tar stream")
        # Charge the whole expanded stream, including PAX records and padding.
        self.total += len(raw)
        if data.startswith(b"\x1f\x8b"):
            # zlib has validated the header. Inspect its optional FEXTRA, FNAME
            # and FCOMMENT fields separately from the compressed tar payload.
            pos = 10
            if data[3] & 4:
                size = int.from_bytes(data[pos:pos+2], "little")
                self.content(data[pos+2:pos+2+size])
                pos += 2 + size
            for flag in (8, 16):
                if data[3] & flag:
                    end = data.index(b"\0", pos)
                    self.content(data[pos:end])
                    pos = end + 1
        return raw

    def tar_payload(self, data, depth):
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as t:
            seen = set()
            end = 0
            for item in t:
                # Include the raw headers so ownership, long names, repeated
                # PAX fields and values overridden by later headers are covered.
                self.content(data[end:item.offset_data])
                end = item.offset_data + item.size
                if end > len(data) or item.issparse() or not (item.isdir() or item.isfile()):
                    raise ValueError("unsupported tar member")
                if item.isdir() and item.size:
                    raise ValueError("unexpected tar directory payload")
                if item.isdir() and item.name == ".":
                    if seen:
                        raise ValueError("unexpected tar root directory")
                    seen.add(".")
                    continue
                self.member(item.name, item.size, seen)
                if not item.isdir():
                    f = t.extractfile(item)
                    if f is None:
                        raise ValueError("tar member unreadable")
                    self.payload(f.read(), depth+1, item.name)
            if data[end:].strip(b"\0"):
                raise ValueError("unexpected trailing tar data")

    def payload(self, data, depth=0, name=""):
        self.objects += 1
        self.total += len(data)
        if depth > MAX_DEPTH or len(data) > MAX_MEMBER or self.total > MAX_TOTAL:
            raise ValueError("archive scan size/depth limit")
        name = name.lower()
        is_zip = data.startswith((b"PK\x03\x04", b"PK\x05\x06"))
        compressed = data.startswith((b"\x1f\x8b", b"BZh", b"\xfd7zXZ\x00"))
        is_tar = compressed or data[257:262] == b"ustar"
        if ((name.endswith(ZIP_TYPES) and not is_zip) or (name.endswith(TAR_TYPES) and not is_tar)
                or name.endswith((".7z", ".rar", ".zst"))
                or (name.endswith((".tgz", ".crate", ".gz")) and not data.startswith(b"\x1f\x8b"))
                or data.startswith((b"7z\xbc\xaf\x27\x1c", b"Rar!\x1a\x07", b"\x28\xb5\x2f\xfd"))):
            raise ValueError("unrecognized or unsupported archive")
        if is_zip:
            self.zip_payload(data, depth)
        elif is_tar:
            self.tar_payload(self.decompress_tar(data) if compressed else data, depth)
        else:
            self.content(data)

    def path(self, path):
        if path.is_symlink():
            self.content(os.fsencode(os.readlink(path)))
        elif path.is_dir():
            for child in sorted(path.iterdir()):
                self.content(os.fsencode(child.name))
                self.path(child)
        elif path.is_file():
            if path.stat().st_size > MAX_MEMBER:
                raise ValueError("file scan member limit")
            self.payload(path.read_bytes(), name=path.name)
        else:
            raise ValueError("file missing or unsupported")

    def metadata(self, raw):
        headers, _, message=raw.partition(b"\n\n")
        matches=list(META_LINE.finditer(headers))
        if not matches:
            self.finding("missing Git identity")
        for match in matches:
            if not NOREPLY.fullmatch(match[1]):
                self.finding("non-noreply Git identity")
        self.payload(message)

def git(*args):
    return subprocess.run(["git", *args], check=True, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL).stdout

def source(scan, revision):
    # Also scan the paths, including paths of historical files in --history mode.
    for item in git("ls-tree", "-rz", revision).split(b"\0"):
        if not item:
            continue
        desc, name=item.split(b"\t", 1)
        mode, kind, oid=desc.split()
        scan.content(name)
        if kind==b"blob":
            scan.payload(git("cat-file", "blob", oid.decode()), name=os.fsdecode(name))
        elif kind==b"commit":
            scan.finding("unscanned submodule")

def history(scan):
    seen=set()
    for path in set(git("log","--all","--format=","--name-only","-z","--diff-filter=ACDMRTUXB").split(b"\0")):
        if path:
            scan.content(path)
    for oid in git("rev-list", "--all", "--objects", "--no-object-names").splitlines():
        if oid in seen:
            continue
        seen.add(oid)
        kind=git("cat-file","-t",oid.decode()).strip()
        if kind==b"blob":
            scan.payload(git("cat-file","blob",oid.decode()))
        elif kind in (b"commit", b"tag"):
            scan.metadata(git("cat-file",kind.decode(),oid.decode()))
    for tag in git("for-each-ref","--format=%(objecttype) %(objectname)","refs/tags").splitlines():
        kind, oid=tag.split()
        if kind==b"tag" and oid not in seen:
            scan.metadata(git("cat-file","tag",oid.decode()))

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("paths", nargs="*", type=Path)
    p.add_argument("--source", metavar="REV", help="scan exact tracked source snapshot")
    p.add_argument("--commits", metavar="RANGE", help="scan author/committer metadata and messages of new commits")
    p.add_argument("--tag", help="scan the annotated release tag, if present")
    p.add_argument("--history", action="store_true", help="scan all commits/objects reachable from locally fetched refs")
    args=p.parse_args()
    if not (args.paths or args.source or args.commits or args.tag or args.history):
        p.error("specify a source, history, commit range, tag or artifact")
    scan=Scan()
    try:
        if args.source: source(scan, args.source)
        if args.commits:
            for oid in git("rev-list",args.commits).splitlines():
                scan.metadata(git("cat-file","commit",oid.decode()))
        if args.tag and git("cat-file","-t",f"refs/tags/{args.tag}").strip()==b"tag":
            scan.metadata(git("cat-file","tag",f"refs/tags/{args.tag}"))
        if args.history: history(scan)
        for path in args.paths: scan.path(path)
    except (OSError, ValueError, RuntimeError, EOFError, OverflowError, struct.error, zlib.error,
            lzma.LZMAError, subprocess.SubprocessError, tarfile.TarError, zipfile.BadZipFile):
        print("Privacy guard failed closed: unreadable input, Git error or unsupported archive.", file=sys.stderr)
        return 1
    print(f"Privacy guard scanned {scan.objects} payloads.")
    for category,count in sorted(scan.findings.items()):
        print(f"  {category}: {count} matches (values redacted)")
    if scan.findings:
        print("Privacy guard failed; investigate privately before publishing.",file=sys.stderr)
        return 1
    print("Privacy guard passed (recognized patterns only).")
    return 0

if __name__=="__main__":
    raise SystemExit(main())
