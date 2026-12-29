//! Reuse a long run displaced by an insertion or a change to a draw key.
//! Compare the final packed bytes. No entity, batch or draw is reordered.
use super::{BackendKind, InstanceUploads, PbrRenderer};

const ROW: usize = InstanceUploads::STRIDE;
const MIN_ROWS: usize = 32;
const MAX_ROWS: usize = 512;
const MAX_SHIFT: usize = 16;

#[derive(Default)]
pub(super) struct Relocation {
    enabled: bool,
    scratch: Option<wgpu::Buffer>,
    pub stats: [u32; 3],
}

impl PbrRenderer {
    /// Opt into device copies for long shifted instance runs on the web.
    /// Returns false on unsupported backends. Disabling releases the scratch.
    pub fn set_instance_relocation(&mut self, enabled: bool) -> bool {
        if !matches!(self.backend, BackendKind::WebGpu | BackendKind::WebGl2) {
            return false;
        }
        self.relocation.enabled = enabled;
        if !enabled {
            self.relocation.scratch = None;
        }
        true
    }

    /// Rows reused, total bytes copied on-device including staging, and copy
    /// commands for the last frame. Host writes are in instance_upload_stats.
    pub fn instance_copy_stats(&self) -> [u32; 3] {
        self.relocation.stats
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shift {
    src: usize,
    dst: usize,
    len: usize,
}

impl Shift {
    // Probe one central row and extend the first substantial match in both
    // directions. Bound the search even on a stream of repeated transforms.
    // Missing a match just takes the existing direct upload path.
    fn find(old: &[u8], next: &[u8]) -> Option<Self> {
        let n = next.len() / ROW;
        if old.len() != next.len() || !(MIN_ROWS + 1..=MAX_ROWS).contains(&n) {
            return None;
        }
        for offset in 1..=MAX_SHIFT.min(n - MIN_ROWS) {
            for (src, dst) in [(offset, 0), (0, offset)] {
                let same = |i| {
                    let a = (src + i) * ROW;
                    let b = (dst + i) * ROW;
                    InstanceUploads::same_row(&old[a..a + ROW], &next[b..b + ROW])
                };
                let mid = n / 2 - dst;
                if !same(mid) {
                    continue;
                }
                let mut first = mid;
                let mut end = mid + 1;
                while first > 0 && same(first - 1) {
                    first -= 1;
                }
                while end < n - offset && same(end) {
                    end += 1;
                }
                if end - first >= MIN_ROWS.max(n.div_ceil(2)) {
                    return Some(Self {
                        src: (src + first) * ROW,
                        dst: (dst + first) * ROW,
                        len: (end - first) * ROW,
                    });
                }
            }
        }
        None
    }
}

pub(super) struct Target<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub instances: &'a wgpu::Buffer,
}

impl Relocation {
    pub fn upload(
        &mut self,
        target: &mut Target<'_>,
        offset: usize,
        bytes: &[u8],
        old: Option<&[u8]>,
    ) -> (u32, u32) {
        // All queue writes precede the encoder, even those recorded later.
        // Only one disjoint dirty run may use the scratch per submission.
        let shift = old
            .filter(|_| self.enabled && self.stats[0] == 0)
            .and_then(|old| Shift::find(old, bytes));
        let Some(shift) = shift else {
            target
                .queue
                .write_buffer(target.instances, offset as u64, bytes);
            return (bytes.len() as u32, 1);
        };
        let size = bytes.len() as u64;
        if self.scratch.as_ref().is_none_or(|b| b.size() < size) {
            self.scratch = Some(target.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("OgreWM shifted instances"),
                size: (bytes.len() / ROW).next_power_of_two() as u64 * ROW as u64,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let scratch = self.scratch.as_ref().unwrap();
        // Overlapping copies within one buffer are invalid. Stage both ends
        // separately so host writes never clobber the still-live source.
        let end = shift.dst + shift.len;
        let mut writes = 0;
        if shift.dst != 0 {
            target.queue.write_buffer(scratch, 0, &bytes[..shift.dst]);
            writes += 1;
        }
        if end < bytes.len() {
            target
                .queue
                .write_buffer(scratch, end as u64, &bytes[end..]);
            writes += 1;
        }
        target.encoder.copy_buffer_to_buffer(
            target.instances,
            (offset + shift.src) as u64,
            scratch,
            shift.dst as u64,
            shift.len as u64,
        );
        target
            .encoder
            .copy_buffer_to_buffer(scratch, 0, target.instances, offset as u64, size);
        self.stats = [
            (shift.len / ROW) as u32,
            (bytes.len() + shift.len) as u32,
            2,
        ];
        ((bytes.len() - shift.len) as u32, writes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<u8> {
        (0..n)
            .flat_map(|i| (i as u32).to_le_bytes().repeat(ROW / 4))
            .collect()
    }

    #[test]
    fn overlapping_shift_preserves_exact_sorted_bytes_in_both_directions() {
        let a = rows(71);
        let mut b = vec![0xEF; a.len()];
        b[4 * ROW..57 * ROW].copy_from_slice(&a[9 * ROW..62 * ROW]);
        for (old, next) in [(&a, &b), (&b, &a)] {
            let shift = Shift::find(old, next).unwrap();
            assert_eq!(shift.len, 53 * ROW);
            assert_eq!(shift.src.abs_diff(shift.dst), 5 * ROW);
            let mut scratch = vec![0; next.len()];
            let end = shift.dst + shift.len;
            scratch[..shift.dst].copy_from_slice(&next[..shift.dst]);
            scratch[end..].copy_from_slice(&next[end..]);
            scratch[shift.dst..end].copy_from_slice(&old[shift.src..shift.src + shift.len]);
            assert_eq!(&scratch, next);
        }
        // A single changed bit in a transform or paint must break the match.
        for k in 0..ROW {
            let mut dirty = b.clone();
            dirty[35 * ROW + k] ^= 1;
            assert_eq!(Shift::find(&a, &dirty), None);
        }
    }

    #[test]
    fn caps_and_boundary_displacements_are_conservative() {
        for n in [0, 1, MIN_ROWS, MIN_ROWS + 1, 48, MAX_ROWS, MAX_ROWS + 1] {
            let old = rows(n);
            for offset in [1, MAX_SHIFT, MAX_SHIFT + 1] {
                let mut next = old.clone();
                if offset > n {
                    continue;
                }
                next.rotate_left(offset * ROW);
                let allowed = (MIN_ROWS + offset..=MAX_ROWS).contains(&n) && offset <= MAX_SHIFT;
                for (a, b) in [(&old, &next), (&next, &old)] {
                    assert_eq!(Shift::find(a, b).is_some(), allowed);
                }
            }
        }
        assert_eq!(Shift::find(&rows(48), &rows(49)), None);
    }
}
