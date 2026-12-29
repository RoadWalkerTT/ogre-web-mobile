"""Authorize a single release tag and revision. Unset approval keeps publication on hold."""
import os
import re
import subprocess
import sys


# Never refill a withdrawn download slot at a historical pin.
WITHDRAWN = {"v1.0.0", "v1.0.2", "v1.0.3", "v1.0.4", "v1.0.5", "v1.0.6"}


def require_approval():
    tag = os.environ.get("GITHUB_REF_NAME", "")
    sha = os.environ.get("GITHUB_SHA", "")
    if (not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag)
            or not re.fullmatch("[0-9a-f]{40}", sha)
            or tag in WITHDRAWN
            or os.environ.get("OGREWM_RELEASE_APPROVAL") != f"{tag}@{sha}"):
        raise ValueError("Publication is on hold for this tag and revision.")


def verify_checkout():
    require_approval()
    tag_ref = "refs/tags/" + os.environ["GITHUB_REF_NAME"]
    if os.environ.get("GITHUB_REF") != tag_ref:
        raise ValueError("A tag ref is required.")

    def git(*args):
        return subprocess.check_output(
            ["git", *args], text=True, stderr=subprocess.DEVNULL, timeout=45
        ).strip()

    # Follow annotated tags to the commit, including on a delayed workflow rerun.
    remote = git("ls-remote", "--exit-code", "origin", tag_ref, tag_ref + "^{}")
    refs = {name: oid for oid, name in (line.split() for line in remote.splitlines())}
    if (tag_ref not in refs
            or refs.get(tag_ref + "^{}", refs[tag_ref]) != os.environ["GITHUB_SHA"]
            or git("rev-parse", "HEAD") != os.environ["GITHUB_SHA"]):
        raise ValueError("Release tag no longer matches the checked-out commit.")


if __name__ == "__main__":
    try:
        verify_checkout()
    except (ValueError, KeyError, OSError, subprocess.SubprocessError):
        sys.exit("Release paused. Check the exact tag, revision and repository approval.")
