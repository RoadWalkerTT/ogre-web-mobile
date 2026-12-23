#!/usr/bin/env python3
"""Stage byte-verified public release assets before any registry publication.

The existing remote SwiftPM ZIP is never trusted on checksum alone. Any retained
ZIP must match the tested CI archive member-for-member (ignoring ZIP metadata),
and itself pass the same privacy guard. No release assets are overwritten.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import urllib.error
import urllib.parse
import urllib.request
import zipfile

ROOT=Path(__file__).resolve().parent.parent
IOS="OgreMobile.xcframework.zip"
AAR="ogre-sdk-release.aar"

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
        if urllib.parse.urlparse(newurl).scheme != "https":
            raise GateError("insecure release API redirect")
        redirected=super().redirect_request(req,fp,code,msg,headers,newurl)
        if redirected is not None:
            # Asset API may redirect to signed storage; never forward GH_TOKEN.
            if urllib.parse.urlparse(newurl).netloc!=urllib.parse.urlparse(req.full_url).netloc:
                redirected.remove_header("Authorization")
                redirected.unredirected_hdrs.pop("Authorization",None)
        return redirected

def api(path, accept="application/vnd.github+json"):
    repo=os.environ["GITHUB_REPOSITORY"]
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+",repo): raise GateError("invalid repository")
    req=urllib.request.Request(f"https://api.github.com/repos/{repo}/{path}",headers={
        "Accept": accept, "X-GitHub-Api-Version":"2022-11-28",
        "User-Agent":"ogre-release-gate","Authorization":f"Bearer {os.environ['GH_TOKEN']}"})
    return urllib.request.build_opener(NoAuthRedirect()).open(req,timeout=90)

def remote_release(tag):
    try:
        with api("releases/tags/"+urllib.parse.quote(tag,safe="")) as r:
            data=json.load(r)
    except urllib.error.HTTPError as e:
        if e.code==404: return None
        raise
    if data.get("tag_name")!=tag: raise GateError("release tag mismatch")
    return data

def find_assets(release):
    assets={}
    if release:
        for a in release["assets"]:
            if a["name"] in assets: raise GateError("duplicate remote release asset")
            assets[a["name"]]=a
    return assets

def download(asset, path):
    id=asset["id"]
    if not isinstance(id,int): raise GateError("invalid release asset identity")
    size=asset["size"]
    if not isinstance(size,int) or size<1 or size>512*1024*1024:
        raise GateError("release asset size outside limit")
    with api(f"releases/assets/{id}","application/octet-stream") as r, path.open("wb") as f:
        remaining=size
        while chunk:=r.read(min(remaining+1,1024*1024)):
            remaining-=len(chunk)
            if remaining<0: raise GateError("release download too large")
            f.write(chunk)
    if path.stat().st_size!=asset["size"] or "sha256:"+sha(path)!=asset.get("digest"):
        raise GateError("remote asset bytes do not match metadata")

def swift_pin(tag):
    package=(ROOT/"Package.swift").read_text()
    pins=re.findall(r'checksum:\s*"([0-9a-f]{64})"',package)
    urls=re.findall(r'url:\s*"([^"]+)"',package)
    expected=f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases/download/{tag}/{IOS}"
    if len(pins)!=1 or expected not in urls: raise GateError("missing or incorrect SwiftPM release pin or URL")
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
    github={IOS, IOS+".sha256", AAR, f"ogre-wm-sdk-{version}.tgz"}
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
    data=json.loads((path/"manifest.json").read_text())
    if data["sha"]!=os.environ["GITHUB_SHA"] or data["tag"]!=os.environ["GITHUB_REF_NAME"]:
        raise GateError("verified manifest source mismatch")
    if not isinstance(data["sha256"],dict):
        raise GateError("invalid manifest hashes")
    require_assets(set(data["sha256"]),data["tag"])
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
    if not re.fullmatch(r"v\d+\.\d+\.\d+",tag): raise GateError("unsupported release tag")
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
    remote=find_assets(remote_release(tag))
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
    github=require_assets(set(hashes),tag)
    for name in github:
        digest=hashes[name]
        if name in remote and remote[name].get("digest")!="sha256:"+digest:
            raise GateError("existing release asset differs; refusing overwrite")
    (output/"manifest.json").write_text(json.dumps({"sha":os.environ["GITHUB_SHA"],"tag":tag,"sha256":hashes},sort_keys=True)+"\n")
    print("Release privacy, exact SHA-256, SwiftPM and immutable-asset gate passed.")

def publish(path):
    manifest=checked_manifest(path)
    tag=manifest["tag"]
    release=remote_release(tag)
    remote=find_assets(release)
    missing=[]
    for name in sorted(require_assets(set(manifest["sha256"]),tag)):
        digest=manifest["sha256"][name]
        if name not in remote: missing.append(str(path/name))
        elif remote[name].get("digest")!="sha256:"+digest:
            raise GateError("existing release asset differs; refusing overwrite")
    if release:
        if missing:
            subprocess.run(["gh","release","upload",tag,*missing], check=True)
    else:
        subprocess.run(["gh","release","create",tag,*missing,"--verify-tag","--generate-notes","--title",f"OgreWM {tag}"],check=True)
    print("GitHub release assets verified; no existing asset overwritten.")

def main():
    parser=argparse.ArgumentParser()
    sub=parser.add_subparsers(dest="command",required=True)
    g=sub.add_parser("gate");g.add_argument("inputs",type=Path);g.add_argument("output",type=Path)
    for cmd in ["verify","publish"]:
        p=sub.add_parser(cmd); p.add_argument("path",type=Path)
        if cmd=="verify":
            p.add_argument("--maven",type=Path)
            p.add_argument("--crates",type=Path)
    args=parser.parse_args()
    try:
        if args.command=="gate": gate(args.inputs,args.output)
        elif args.command=="verify": verify_rebuilt(args.path,args.maven,args.crates)
        else: publish(args.path)
    except (ValueError, KeyError, OSError, subprocess.SubprocessError, zipfile.BadZipFile) as exc:
        # Keep network, path and subprocess errors redacted; explicit gate failures
        # are safe fixed strings, not actual input data.
        if isinstance(exc,GateError):
            print("Release gate: "+str(exc))
        else: print("Release gate failed closed (input, network or command error).")
        return 1
    return 0

if __name__=="__main__": raise SystemExit(main())
