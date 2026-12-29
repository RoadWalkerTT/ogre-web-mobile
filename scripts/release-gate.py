#!/usr/bin/env python3
"""Stage byte-verified public release assets before any registry publication.

The existing remote SwiftPM ZIP is never trusted on checksum alone. Any retained
ZIP must match the tested CI archive member-for-member (ignoring ZIP metadata),
and itself pass the same privacy guard. No release assets are overwritten.
"""
import argparse
import contextlib
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile

from release_policy import require_approval, verify_checkout

ROOT=Path(__file__).resolve().parent.parent
IOS="OgreMobile.xcframework.zip"
AAR="ogre-sdk-release.aar"
MAX_ASSET=512*1024*1024

class GateError(ValueError):
    """Only fixed non-sensitive messages may use this exception."""

def sha(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def entries(path):
    with zipfile.ZipFile(path) as z:
        d={}
        for i in z.infolist():
            normalized=i.filename.rstrip("/")
            if not normalized or normalized.startswith("/") or ".." in normalized.split("/") or "\\" in normalized:
                raise GateError("unsafe XCFramework entry")
            if i.is_dir(): continue
            # xcframework consists of normal files, not links or device entries.
            mode=(i.external_attr >> 16)&0o170000
            if mode not in (0,0o100000): raise GateError("unsupported XCFramework entry type")
            if normalized in d: raise GateError("duplicate XCFramework entry")
            with z.open(i) as f:
                d[normalized]=hashlib.file_digest(f,"sha256").hexdigest()
        prefix="OgreMobile.xcframework/"
        required={prefix+"Info.plist",prefix+"ios-arm64/libogre_mobile.a",prefix+"ios-arm64-simulator/libogre_mobile.a"}
        if not required.issubset(d) or not all(n.startswith(prefix) for n in d):
            raise GateError("XCFramework device and simulator slices required")
        return d

def single(p, pattern):
    matches=list(p.glob(pattern))
    if len(matches)!=1 or not matches[0].is_file():
        raise GateError("expected exactly one build artifact")
    return matches[0]

class NoAuthRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self,req,fp,code,msg,headers,newurl):
        target=urllib.parse.urlparse(newurl)
        if (req.get_header("Accept")!="application/octet-stream" or target.scheme!="https"
                or target.netloc not in {"release-assets.githubusercontent.com","objects.githubusercontent.com"}):
            raise GateError("unexpected release redirect")
        redirected=super().redirect_request(req,fp,code,msg,headers,newurl)
        if redirected is not None:
            # Never forward GH_TOKEN to signed asset storage.
            redirected.remove_header("Authorization")
        return redirected

def repository():
    repo=os.environ["GITHUB_REPOSITORY"]
    if not re.fullmatch(r"[A-Za-z0-9_-]+/[A-Za-z0-9_-][A-Za-z0-9_.-]*",repo):
        raise GateError("invalid repository")
    return repo

def api(path, accept="application/vnd.github+json"):
    req=urllib.request.Request(f"https://api.github.com/repos/{repository()}/{path}",headers={
        "Accept": accept, "X-GitHub-Api-Version":"2022-11-28", "User-Agent":"ogre-release-gate"})
    req.add_unredirected_header("Authorization",f"Bearer {os.environ['GH_TOKEN']}")
    return urllib.request.build_opener(NoAuthRedirect()).open(req,timeout=90)

def unique_fields(pairs):
    fields=dict(pairs)
    if len(fields)!=len(pairs): raise GateError("duplicate JSON field")
    return fields

def metadata(path):
    with api(path) as response:
        data=response.read(2*1024*1024+1)
        if len(data)>2*1024*1024 or 'rel="next"' in response.headers.get("Link",""):
            raise GateError("incomplete release metadata")
        return json.loads(data,object_pairs_hook=unique_fields)

def github_names(tag):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+",tag): raise GateError("unsupported release tag")
    return {IOS,IOS+".sha256",AAR,f"ogre-wm-sdk-{tag[1:]}.tgz"}

def positive_id(value):
    return type(value) is int and value>0

def find_assets(release,tag):
    if release is None: return {}
    if (not isinstance(release,dict) or not positive_id(release.get("id"))
            or release.get("tag_name")!=tag or release.get("draft") is not False
            or release.get("prerelease") is not False or not isinstance(release.get("assets"),list)):
        raise GateError("unexpected remote release identity or state")
    allowed=github_names(tag)
    assets={}
    ids=set()
    for a in release["assets"]:
        if not isinstance(a,dict): raise GateError("invalid remote asset metadata")
        name=a.get("name")
        ident=a.get("id")
        if (not isinstance(name,str) or name not in allowed or name in assets
                or not positive_id(ident) or ident in ids):
            raise GateError("unknown or duplicate remote release asset")
        if (a.get("state")!="uploaded" or not positive_id(a.get("size")) or a["size"]>MAX_ASSET
                or not isinstance(a.get("digest"),str) or not re.fullmatch("sha256:[0-9a-f]{64}",a["digest"])
                or a.get("url")!=f"https://api.github.com/repos/{repository()}/releases/assets/{ident}"
                or a.get("browser_download_url")!=f"https://github.com/{repository()}/releases/download/{tag}/{name}"):
            raise GateError("invalid remote asset metadata")
        ids.add(ident)
        assets[name]=a
    return assets

def check_release_slot(tag,expected_id=None):
    # The tag endpoint can miss drafts. Check the write token's release list
    # before the CLI selects a destination by tag.
    releases=metadata("releases?per_page=100")
    if not isinstance(releases,list) or any(
            not isinstance(r,dict) or not positive_id(r.get("id"))
            or not isinstance(r.get("tag_name"),str) for r in releases):
        raise GateError("invalid release inventory")
    matches=[r for r in releases if r["tag_name"]==tag]
    if expected_id is None:
        if matches: raise GateError("release tag is already in use")
    elif len(matches)!=1 or matches[0]["id"]!=expected_id or matches[0].get("draft") is not False:
        raise GateError("ambiguous release inventory")

def remote_release(tag):
    github_names(tag)
    try:
        release=metadata(f"releases/tags/{tag}")
    except urllib.error.HTTPError as e:
        if e.code!=404: raise
        # Do not mistake a hidden or unavailable repo for a missing release.
        check_release_slot(tag)
        return None
    if release is None: raise GateError("missing release metadata")
    assets=find_assets(release,tag)
    # Cross-check GitHub's embedded list against the dedicated inventory.
    # Five entries already exceed our four approved names.
    listed=metadata(f"releases/{release['id']}/assets?per_page=5")
    current=find_assets({**release,"assets":listed},tag)
    if set(assets)!=set(current) or any(assets[n][k]!=current[n][k] for n in assets for k in ("id","size","digest")):
        raise GateError("inconsistent remote release inventory")
    return release

def download(asset,path=None):
    """Compare the actual bytes with the advertised digest, optionally staging the SwiftPM pin."""
    ident,size=asset["id"],asset["size"]
    if not positive_id(ident) or not positive_id(size) or size>MAX_ASSET:
        raise GateError("invalid remote download identity or size")
    digest=hashlib.sha256()
    remaining=size
    with api(f"releases/assets/{ident}","application/octet-stream") as response:
        with path.open("xb") if path is not None else contextlib.nullcontext() as stream:
            while chunk:=response.read(min(remaining+1,1024*1024)):
                remaining-=len(chunk)
                if remaining<0: raise GateError("release download too large")
                digest.update(chunk)
                if stream is not None: stream.write(chunk)
    if remaining or "sha256:"+digest.hexdigest()!=asset.get("digest"):
        raise GateError("remote asset bytes do not match metadata")

def swift_pin(tag):
    package=(ROOT/"Package.swift").read_text()
    pins=re.findall(r'checksum:\s*"([0-9a-f]{64})"',package)
    urls=re.findall(r'url:\s*"([^"]+)"',package)
    expected=f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases/download/{tag}/{IOS}"
    if len(pins)!=1 or urls!=[expected]: raise GateError("missing or incorrect SwiftPM release pin or URL")
    return pins[0]

def manifest_files(path):
    files={}
    for p in path.rglob("*"):
        if p.is_symlink() or not (p.is_file() or p.is_dir()):
            raise GateError("unsupported release manifest entry")
        if p.is_file():
            name=p.relative_to(path).as_posix()
            if not re.fullmatch(r"(?:maven/|crates/)?[A-Za-z0-9_.-]+",name):
                raise GateError("unexpected release manifest file path")
            if name!="manifest.json":
                files[name]=sha(p)
        elif p.relative_to(path).as_posix() not in {"maven","crates"}:
            raise GateError("unexpected release manifest directory")
    return files

def require_assets(names,tag):
    version=tag[1:]
    github=github_names(tag)
    crates={f"crates/{c}-{version}.crate" for c in ("ogre-core","ogre-assets","ogre-render")}
    maven={f"maven/ogre-sdk-{version}{suffix}" for suffix in (".aar",".pom","-sources.jar")}
    if not (github|crates|maven).issubset(names):
        raise GateError("missing required release asset")
    optional={f"maven/ogre-sdk-{version}.module"}
    if names-(github|crates|maven|optional):
        raise GateError("unexpected verified release asset")
    return github

def checked_manifest(path):
    if path.is_symlink() or not path.is_dir() or (path/"manifest.json").is_symlink():
        raise GateError("invalid manifest directory")
    data=json.loads((path/"manifest.json").read_text(),object_pairs_hook=unique_fields)
    if not isinstance(data,dict) or set(data)!={"sha","tag","sha256","github"}:
        raise GateError("invalid release manifest")
    if data["sha"]!=os.environ["GITHUB_SHA"] or data["tag"]!=os.environ["GITHUB_REF_NAME"]:
        raise GateError("verified manifest source mismatch")
    if not isinstance(data["sha256"],dict):
        raise GateError("invalid manifest hashes")
    require_assets(set(data["sha256"]),data["tag"])
    baseline=data["github"]
    if baseline is not None:
        if (not isinstance(baseline,dict) or set(baseline)!={"id","assets"}
                or not positive_id(baseline["id"]) or not isinstance(baseline["assets"],dict)
                or not set(baseline["assets"]).issubset(github_names(data["tag"]))
                or not all(positive_id(i) for i in baseline["assets"].values())
                or len(set(baseline["assets"].values()))!=len(baseline["assets"])):
            raise GateError("invalid GitHub release baseline")
    if manifest_files(path)!=data["sha256"]:
        raise GateError("manifest file checksum mismatch")
    if sha(path/IOS)!=swift_pin(data["tag"]):
        raise GateError("verified manifest SwiftPM pin mismatch")
    return data

def stage_candidates(inputs,output,version):
    for c in ("ogre-core","ogre-assets","ogre-render"):
        src=single(inputs/"OgreWM-Rust-Crates",f"{c}-{version}.crate")
        (output/"crates").mkdir(exist_ok=True)
        shutil.copyfile(src,output/"crates"/src.name)
    (output/"maven").mkdir()
    maven=inputs/"OgreWM-Android-Maven"
    for suffix in (".aar",".pom","-sources.jar",".module"):
        name=f"ogre-sdk-{version}{suffix}"
        src=maven/name
        if suffix==".module" and not src.exists(): continue
        if not src.is_file(): raise GateError("required Maven staged asset missing")
        shutil.copyfile(src,output/"maven"/name)
    if sha(output/"maven"/f"ogre-sdk-{version}.aar")!=sha(output/AAR):
        raise GateError("staged Maven AAR differs from tested AAR")

def verify_rebuilt(path,maven=None,crates=None):
    data=checked_manifest(path)
    for dirname,folder in (("maven",maven),("crates",crates)):
        if folder is None: continue
        for name,digest in data["sha256"].items():
            if name.startswith(dirname+"/"):
                rebuilt=folder/Path(name).name
                if not rebuilt.is_file() or sha(rebuilt)!=digest:
                    raise GateError("rebuilt registry candidate differs from verified release")
    print("Registry candidates match verified manifest.")

def gate(inputs,output):
    tag=os.environ["GITHUB_REF_NAME"]
    github_names(tag)
    version=tag[1:]
    pin=swift_pin(tag)
    output.mkdir(parents=True,exist_ok=False)
    sdk=single(inputs/"OgreWM-Web-SDK-Tarball",f"ogre-wm-sdk-{version}.tgz")
    aar=single(inputs/"OgreMobile-Android-AAR",AAR)
    current=single(inputs/"OgreMobile-iOS-XCFramework",IOS)
    current_checksum=single(inputs/"OgreMobile-iOS-XCFramework",IOS+".sha256")
    if current_checksum.read_text().split()!=[sha(current),IOS]:
        raise GateError("CI XCFramework checksum file mismatch")
    # Fail early on sensitive data in any current build inputs, including JNI and
    # Rust source packages if present. No paths or matched secrets are logged.
    subprocess.run(["python3",str(ROOT/"scripts/privacy-scan.py"),str(inputs)],check=True)
    release=remote_release(tag)
    remote=find_assets(release,tag)
    dest=output/IOS
    if sha(current)==pin:
        shutil.copyfile(current,dest)
    elif IOS in remote and remote[IOS].get("digest")=="sha256:"+pin:
        download(remote[IOS],dest)
        if entries(dest)!=entries(current):
            raise GateError("pre-existing SwiftPM archive differs from tested CI payload; prepare a new CI-built release")
    else:
        raise GateError("SwiftPM pin does not match verified CI archive; prepare a clean candidate before tagging")
    if sha(dest)!=pin:
        raise GateError("staged SwiftPM ZIP does not match pin")
    entries(dest)
    shutil.copyfile(sdk,output/sdk.name)
    shutil.copyfile(aar,output/AAR)
    (output/(IOS+".sha256")).write_text(f"{pin}  {IOS}\n")
    stage_candidates(inputs,output,version)
    subprocess.run(["python3",str(ROOT/"scripts/privacy-scan.py"),str(output)],check=True)
    hashes=manifest_files(output)
    require_assets(set(hashes),tag)
    baseline=check_inventory(release,tag,hashes,output)
    manifest={"sha":os.environ["GITHUB_SHA"],"tag":tag,"sha256":hashes,"github":baseline}
    (output/"manifest.json").write_text(json.dumps(manifest,sort_keys=True)+"\n")
    print("Release privacy, exact SHA-256, SwiftPM and immutable-asset gate passed.")

def check_inventory(release,tag,hashes,path):
    if release is None: return None
    assets=find_assets(release,tag)
    for name,a in assets.items():
        if a["digest"]!="sha256:"+hashes[name] or a["size"]!=(path/name).stat().st_size:
            raise GateError("existing release asset differs; refusing overwrite")
    return {"id":release["id"],"assets":{name:a["id"] for name,a in assets.items()}}

def verify_publication(path,manifest):
    tag=manifest["tag"]
    expected=github_names(tag)
    baseline=manifest["github"]
    # Retry only incomplete reads. Never repeat a write, accept a replacement
    # release or let a previously verified asset disappear or change identity.
    for delay in (0,1,2,4):
        if delay: time.sleep(delay)
        release=remote_release(tag)
        current=check_inventory(release,tag,manifest["sha256"],path)
        if baseline is not None and (current is None or current["id"]!=baseline["id"]
                or not (baseline["assets"].items() <= current["assets"].items())):
            raise GateError("release or asset identity changed during publication")
        baseline=current
        if current is not None and set(current["assets"])==expected: break
    else:
        raise GateError("published GitHub release is incomplete")
    # Each response is bounded and streamed into SHA-256. Metadata alone
    # cannot attest that the actual downloadable bytes match the manifest.
    for asset in find_assets(release,tag).values():
        download(asset)
    if check_inventory(remote_release(tag),tag,manifest["sha256"],path)!=current:
        raise GateError("release changed during verification")

def publish(path):
    require_approval()
    manifest=checked_manifest(path)
    tag=manifest["tag"]
    release=remote_release(tag)
    if check_inventory(release,tag,manifest["sha256"],path)!=manifest["github"]:
        raise GateError("release changed since verification")
    remote=find_assets(release,tag)
    missing=[str(path/name) for name in sorted(github_names(tag)-remote.keys())]
    if missing:
        command=["gh","release","upload" if release else "create",tag,*missing,
                 "--repo","github.com/"+repository()]
        if release:
            check_release_slot(tag,release["id"])
        else:
            # Keep unchecked PR titles and tag annotations out of public notes.
            command.extend(["--verify-tag","--notes","OgreWM cross-platform SDK packages.",
                            "--title",f"OgreWM {tag}"])
        verify_checkout()
        subprocess.run(command,check=True,timeout=600,stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    verify_publication(path,manifest)
    print("All four GitHub release assets downloaded and verified against the manifest.")

def main():
    parser=argparse.ArgumentParser()
    sub=parser.add_subparsers(dest="command",required=True)
    g=sub.add_parser("gate");g.add_argument("inputs",type=Path);g.add_argument("output",type=Path)
    for cmd in ["verify","publish"]:
        p=sub.add_parser(cmd); p.add_argument("path",type=Path)
        if cmd=="verify":
            p.add_argument("--maven",type=Path)
            p.add_argument("--crates",type=Path)
    r=sub.add_parser("readback")
    r.add_argument("path",type=Path)
    r.add_argument("target",choices=["npm","ogre-core","ogre-assets","ogre-render","maven"])
    args=parser.parse_args()
    try:
        if args.command=="gate": gate(args.inputs,args.output)
        elif args.command=="verify": verify_rebuilt(args.path,args.maven,args.crates)
        elif args.command=="readback":
            from registry_readback import verify_registry
            verify_registry(args.path,checked_manifest(args.path),args.target)
        else: publish(args.path)
    except (ValueError, TypeError, KeyError, OSError, http.client.HTTPException,
            subprocess.SubprocessError, zipfile.BadZipFile) as exc:
        # Keep network, path and subprocess errors redacted; explicit gate failures
        # are safe fixed strings, not actual input data.
        if isinstance(exc,GateError):
            print("Release gate: "+str(exc))
        else: print("Release gate failed closed (input, network or command error).")
        return 1
    return 0

if __name__=="__main__": raise SystemExit(main())
