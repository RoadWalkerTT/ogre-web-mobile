"""Check published registry bytes against the tested manifest without logging URLs."""
import base64
import hashlib
import os
import re
import time
import urllib.error
import urllib.parse
import urllib.request


class SecureRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        dest = urllib.parse.urlsplit(newurl)
        if dest.scheme != "https" or not dest.hostname or dest.username is not None:
            raise ValueError("Unsafe registry redirect")
        # urllib does not copy unredirected headers (including Maven credentials).
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def verify_download(request, size, digest):
    if not 0 < size <= 512 * 1024 * 1024:
        raise ValueError("Invalid registry candidate size")
    opener = urllib.request.build_opener(SecureRedirect())
    for attempt in range(5):
        try:
            with opener.open(request, timeout=60) as response:
                if response.status != 200:
                    raise ValueError("Unexpected registry response")
                actual = hashlib.sha256()
                remaining = size
                while chunk := response.read(min(remaining + 1, 1024 * 1024)):
                    remaining -= len(chunk)
                    if remaining < 0:
                        raise ValueError("Oversized registry download")
                    actual.update(chunk)
                if remaining or actual.hexdigest() != digest:
                    raise ValueError("Published registry bytes differ from approved candidate")
                return
        except urllib.error.HTTPError as error:
            error.close()
            if error.code not in (404, 429, 500, 502, 503, 504):
                break
        except (urllib.error.URLError, TimeoutError):
            pass
        if attempt < 4:
            time.sleep(5 * 2**attempt)
    raise ValueError("Could not verify registry publication")


def verify_registry(path, manifest, target):
    """Called with checked_manifest output, just after the corresponding publish."""
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", manifest["tag"]):
        raise ValueError("Invalid version")
    version = manifest["tag"][1:]
    if target == "npm":
        files = {f"ogre-wm-sdk-{version}.tgz":
                 f"https://registry.npmjs.org/@ogre-wm/sdk/-/sdk-{version}.tgz"}
    elif target in ("ogre-core", "ogre-assets", "ogre-render"):
        name = f"{target}-{version}.crate"
        files = {"crates/" + name: f"https://static.crates.io/crates/{target}/{name}"}
    elif target == "maven":
        repo = os.environ["GITHUB_REPOSITORY"].lower()
        if not re.fullmatch(r"[a-z0-9_-]+/[a-z0-9_.-]+", repo):
            raise ValueError("Invalid Maven repository")
        root = f"https://maven.pkg.github.com/{repo}/org/ogrewm/ogre-sdk/{version}/"
        files = {key: root + key[len("maven/"):] for key in manifest["sha256"]
                 if key.startswith("maven/")}
        if not files:
            raise ValueError("No Maven candidates")
    else:
        raise ValueError("Unknown registry target")

    for key, url in files.items():
        request = urllib.request.Request(url, headers={"User-Agent": "ogre-release-gate"})
        if target == "maven":
            actor, token = os.environ["GITHUB_ACTOR"], os.environ["GITHUB_TOKEN"]
            if not actor or not token:
                raise ValueError("Missing Maven credentials")
            auth = base64.b64encode(f"{actor}:{token}".encode()).decode("ascii")
            request.add_unredirected_header("Authorization", "Basic " + auth)
        verify_download(request, (path / key).stat().st_size, manifest["sha256"][key])
    print(f"Verified {len(files)} published registry file(s) against the release manifest.")
