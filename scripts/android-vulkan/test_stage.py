"""Offline regression tests for the opt-in Cargo overrides."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import tomllib
import unittest
from unittest.mock import patch

import stage


class AndroidStaging(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.work = self.root / 'isolated build'
        self.lock = stage.HERE.parents[1] / 'Cargo.lock'

    def test_changed_consumer_lock_stops_before_patching(self):
        other = self.root / 'consumer.lock'
        other.write_text(self.lock.read_text().replace('version = "24.0.5"', 'version = "24.0.6"'))
        with self.assertRaisesRegex(SystemExit, 'dependency lock'):
            stage.stage(self.work, other)
        self.assertFalse((self.work / 'cargo.toml').exists())

    def test_rejected_cache_entry_does_not_get_extracted(self):
        cache = self.root / 'registry/cache/test'
        cache.mkdir(parents=True)
        archive = cache / 'wgpu-core-24.0.5.crate'
        archive.write_bytes(b'incomplete archive')
        with patch.dict(os.environ, CARGO_HOME=str(self.root)):
            with self.assertRaisesRegex(SystemExit, 'Missing verified'):
                stage.stage(self.work, self.lock)
        self.assertEqual(archive.read_bytes(), b'incomplete archive')
        self.assertEqual(list(self.work.iterdir()), [])

    def test_split_queue_defers_only_one_offscreen_poll(self):
        stage.stage(self.work, self.lock, mode='overlap')
        core, hal = [Path(p) for p in tomllib.loads((self.work / 'cargo.toml').read_text())['paths']]
        queue = (core / 'src/device/queue.rs').read_text()
        self.assertIn('!pending_writes.scene_poll_deferred', queue)
        self.assertIn('submit_surface_textures_owned.is_empty()', queue)
        self.assertIn('command_buffers[0].label() == "OgreWM Vulkan scene"', queue)
        self.assertNotIn('maintain_observed', queue)
        self.assertIn('observed.load', (hal / 'src/vulkan/instance.rs').read_text())

    def test_adaptive_queue_includes_both_paths(self):
        stage.stage(self.work, self.lock, mode='adaptive')
        core = Path(tomllib.loads((self.work / 'cargo.toml').read_text())['paths'][0])
        queue = (core / 'src/device/queue.rs').read_text()
        self.assertIn('OgreWM Vulkan scene', queue)
        self.assertIn('OgreWM Vulkan frame', queue)
        self.assertIn('maintain_observed', queue)

    def test_verified_overrides_are_private_and_reusable_only_via_config(self):
        # Requires the same offline archives as the opt-in Android build.
        stage.stage(self.work, self.lock)
        config = tomllib.loads((self.work / 'cargo.toml').read_text())
        core, hal = [Path(p) for p in config['paths']]
        self.assertEqual([core.parent, hal.parent], [self.work, self.work])
        self.assertIn('OgreWM Vulkan frame', (core / 'src/device/queue.rs').read_text())
        self.assertIn('maintain_observed', (core / 'src/device/resource.rs').read_text())
        self.assertIn('observed.fetch_max', (hal / 'src/vulkan/mod.rs').read_text())
        self.assertIn('observed.load', (hal / 'src/vulkan/instance.rs').read_text())
        with self.assertRaises(FileExistsError):
            stage.stage(self.work, self.lock)


if __name__ == '__main__':
    unittest.main()
