"""Stage locked Android queue changes in a private, disposable Cargo directory."""
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tomllib

HERE = Path(__file__).resolve().parent
PATCHES = {
    'wgpu-core': ('24.0.5', 'scene-poll.patch'),
    'wgpu-hal': ('24.0.4', 'acquire.patch'),
}


def stage(directory, lockfile, *, mode=None):
    # Both the engine and its consumer must pin the reviewed archives.
    packages = tomllib.loads(lockfile.read_text())['package']
    sdk = tomllib.loads((HERE.parents[1] / 'Cargo.lock').read_text())['package']
    directory.mkdir(mode=0o700)
    cache = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo')) / 'registry/cache'
    paths = []
    for name, (version, patch) in PATCHES.items():
        (dep,) = [p for p in packages if p['name'] == name]
        (engine,) = [p for p in sdk if p['name'] == name]
        if (dep['version'] != version or engine['version'] != version
                or dep['checksum'] != engine['checksum']):
            raise SystemExit('Review the Android Vulkan changes against the new dependency lock.')
        prefix = name + '-' + version
        for archive in cache.glob('*/' + prefix + '.crate'):
            data = archive.read_bytes()
            if sha256(data).hexdigest() == dep['checksum']:
                break
        else:
            raise SystemExit('Missing verified ' + prefix + ' archive in the local Cargo cache.')
        with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as source:
            if not all(m.name.startswith(prefix + '/') and (m.isfile() or m.isdir()) for m in source):
                raise SystemExit('Unexpected member in ' + prefix)
            source.extractall(directory, filter='data')
        crate = directory / prefix
        # Vulkan sources in the published HAL archive use CRLF.
        if name == 'wgpu-hal':
            for unit in ('device.rs', 'instance.rs', 'mod.rs'):
                path = crate / 'src/vulkan' / unit
                path.write_bytes(path.read_bytes().replace(b'\r\n', b'\n'))
        patches = [patch]
        if name == 'wgpu-core' and mode in ('overlap', 'adaptive'):
            patches = ['overlap.patch'] + ([patch] if mode == 'adaptive' else [])
        for filename in patches:
            with (HERE / filename).open('rb') as delta:
                subprocess.run(['patch', '-s', '-F', '0', '-p1'], cwd=crate, stdin=delta, check=True)
        paths.append(str(crate))
    (directory / 'cargo.toml').write_text('paths = ' + json.dumps(paths, ensure_ascii=False) + '\n')


if __name__ == '__main__':
    stage(Path(sys.argv[1]).resolve(), Path(sys.argv[2]),
          mode=os.environ.get('OGRE_ANDROID_VULKAN_QUEUE'))
