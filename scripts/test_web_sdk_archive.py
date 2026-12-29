"""Exercise the SDK packer and verifier on a real candidate, without running its JS."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import random
import sys
import tarfile
import tempfile
from unittest.mock import patch


spec = importlib.util.spec_from_file_location("sdk_packer", Path(__file__).with_name("package-web-sdk.py"))
packer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(packer)

BACKENDS = ("wasm-webgpu", "wasm-webgl")
MEMBERS = ("LICENSE", "package.json", "ogre_wasm.js", "ogre_wasm.d.ts",
           "ogre_wasm_bg.wasm", "ogre_wasm_bg.wasm.d.ts")
SUFFIXES = (".js", ".d.ts", ".js.map", ".d.ts.map")
SEED = 0x4F475245


def with_inventory(files, name, payload):
    """Keep synthetic changes consistent with the index to test independent guards."""
    manifest = json.loads(files[packer.MANIFEST])
    manifest["files"][name] = {"bytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}
    if name == "package.json":
        manifest["exports"] = json.loads(payload)["exports"]
    return {**files, name: payload, packer.MANIFEST: json.dumps(manifest).encode()}


def rejected(path, files, expected, case):
    # The verifier requires gzip. Store uncompressed blocks so each generated
    # case exercises the full tar reader without recompressing both WASMs.
    with tarfile.open(path, "w:gz", compresslevel=0) as dest:
        for name, payload in files.items():
            item = tarfile.TarInfo("package/" + name)
            item.size = len(payload)
            dest.addfile(item, io.BytesIO(payload))
    try:
        packer.verify(path)
    except ValueError as error:
        if str(error) != expected:
            raise AssertionError(f"{case}: expected {expected}, got {error}") from error
    else:
        raise AssertionError(f"{case}: accepted invalid archive")


def check_runtimes(path, files, rng):
    for backend in BACKENDS:
        for member in MEMBERS:
            name = f"{backend}/{member}"
            missing = files.copy()
            data = missing.pop(name)
            rejected(path, missing, "Incomplete runtime", "missing " + name)
            # Retain the original last-byte WASM regression. Also vary the
            # offset and bit across all artifacts without changing file size.
            offsets = [rng.randrange(len(data))]
            if member == "ogre_wasm_bg.wasm":
                offsets.append(-1)
            for offset in offsets:
                changed = bytearray(data)
                changed[offset] ^= 1 if offset == -1 else 1 << rng.randrange(8)
                reason = "SDK manifest mismatch"
                if member == "LICENSE" and b"MIT License" not in changed:
                    reason = "Missing licence"
                rejected(path, {**files, name: changed}, reason, f"changed {name} at {offset}")
        extras = [f"stale-{rng.randrange(1 << 32):08x}{ext}" for ext in SUFFIXES]
        for member in ("stale.js", *extras):
            name = f"{backend}/{member}"
            stale = with_inventory(files, name, b"// stale wasm-pack output\n")
            rejected(path, stale, "Unexpected SDK file", "indexed stale " + name)


def check_exports(path, files, rng):
    entries = json.loads(files["package.json"])["exports"]
    required = {".", "./procedural", "./adapters/react", "./adapters/vue", "./worker",
                "./worker-host", "./xr", "./wasm-webgpu", "./wasm-webgl"}
    if not required <= entries.keys():
        raise AssertionError("Candidate omitted public entry points")
    # Additional valid entry points must remain possible.
    package = json.loads(files["package.json"])
    package["exports"]["./extra"] = package["exports"]["."]
    packer.manifest(with_inventory(files, "package.json", json.dumps(package).encode()))
    names = sorted(required)
    for i, entry in enumerate(names):
        package = json.loads(files["package.json"])
        del package["exports"][entry]
        mutated = with_inventory(files, "package.json", json.dumps(package).encode())
        rejected(path, mutated, "Missing SDK export", "deleted export " + entry)
        # All targets below exist. A swapped adapter, mismatched declaration or
        # document can otherwise pass a self-consistent inventory check.
        for field, other in (("types", "import"), ("import", "types")):
            for wrong in (entries[names[i - 1]][field], entries[entry][other], "./README.md"):
                package = json.loads(files["package.json"])
                package["exports"][entry][field] = wrong
                mutated = with_inventory(files, "package.json", json.dumps(package).encode())
                rejected(path, mutated, "Incorrect SDK export", f"misdirected {entry} {field} to {wrong}")
    for entry in entries:
        for field in ("types", "import"):
            package = json.loads(files["package.json"])
            target = package["exports"][entry].pop(field)
            mutated = with_inventory(files, "package.json", json.dumps(package).encode())
            rejected(path, mutated, "Missing SDK export", f"removed {entry} {field}")
            # Bare, absent and non-canonical paths all invalidate the export,
            # even when package.json and both manifest entries agree.
            package["exports"][entry][field] = rng.choice(
                (target[2:], f"./missing-{rng.randrange(1 << 32):08x}.js", "./../" + target[2:])
            )
            mutated = with_inventory(files, "package.json", json.dumps(package).encode())
            rejected(path, mutated, "Missing SDK export", f"export {entry} {field}")


def check_dist(folder, files, rng):
    # Rebuild one isolated copy using the real packer. Only the build has
    # sources available to distinguish removed modules from live JS output.
    sdk = folder / "sdk"

    def write(name, data):
        dest = sdk / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)

    for name, data in files.items():
        if name == packer.MANIFEST:
            continue
        if name.startswith("dist/"):
            if ".test." in name:
                raise AssertionError("Candidate includes test-only output")
            source = name[len("dist/"):].split(".", 1)[0]
            write(f"src/{source}.ts", b"")
        if name == "package.json":
            package = json.loads(data)
            package["version"] = "0.0.0"
            data = json.dumps(package).encode()
        write(name, data)

    expected = set(files)
    for depth in range(4):
        prefix = "".join(f"part-{rng.randrange(1000)}/" for _ in range(depth))
        base = prefix + f"fixture_{rng.randrange(1 << 32):08x}"
        for stem in (base, base + "-removed", base + ".test", base + ".properties.test", base + ".test.helpers"):
            if not stem.endswith("-removed"):
                write(f"src/{stem}.ts", b"")
            for suffix in SUFFIXES:
                name = "dist/" + stem + suffix
                data = b"{}" if suffix.endswith(".map") else b"// generated module\n"
                write(name, data)
                if stem == base:
                    expected.add(name)
                elif ".test." in name and suffix == SUFFIXES[depth]:
                    # npm's test filter alone cannot protect a repacked tarball.
                    indexed = with_inventory(files, name, data)
                    rejected(folder / "broken.tgz", indexed, "Unexpected SDK file", "indexed " + name)

    with patch.object(packer, "SDK", sdk):
        built = packer.build(folder / "out", release=False)
    with tarfile.open(built) as result:
        actual = set(result.getnames())
    if actual != {"package/" + name for name in expected}:
        raise AssertionError("Packed dist must include every live module and exclude stale and test output")


def check(archive):
    # Verify before reading any member or using names as fixture paths.
    info = packer.verify(archive)
    for backend in BACKENDS:
        if backend + "/ogre_wasm_bg.wasm" not in info["sceneRuntime"]:
            raise AssertionError(f"Missing {backend} runtime")
    with tarfile.open(archive) as src:
        files = {item.name[len("package/"):]: src.extractfile(item).read() for item in src}
    rng = random.Random(SEED)
    # The packer confines its SDK input paths to the repository.
    with tempfile.TemporaryDirectory(dir=packer.ROOT, prefix=".sdk-property-") as work:
        folder = Path(work)
        path = folder / "broken.tgz"
        check_runtimes(path, files, rng)
        check_exports(path, files, rng)
        check_dist(folder, files, rng)
    print("SDK archive properties passed for both runtimes, exports and dist inclusion rules.")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
