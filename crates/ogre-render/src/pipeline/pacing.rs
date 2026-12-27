//! One image request per display callback. The render thread encodes CPU work
//! while the driver waits. No acquisition is started for a future frame.
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};

type Timed<T> = (Result<T, wgpu::SurfaceError>, u64);

pub(super) struct Acquisition<T> {
    pub driver_us: u64,
    start: Option<mpsc::SyncSender<()>>,
    ready: Mutex<mpsc::Receiver<Timed<T>>>,
    worker: Option<JoinHandle<()>>,
    pending: bool,
}

impl<T: Send + 'static> Acquisition<T> {
    pub fn spawn(
        mut acquire: impl FnMut() -> Result<T, wgpu::SurfaceError> + Send + 'static,
    ) -> Option<Self> {
        let (start, requests) = mpsc::sync_channel(1);
        // Capacity one lets a worker finish even when the renderer unwinds.
        let (results, ready) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("OgreWM acquire".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    let start = std::time::Instant::now();
                    let image = super::vulkan::acquire(&mut acquire);
                    let elapsed = start.elapsed().as_micros() as u64;
                    if results.send((image, elapsed)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            start: Some(start),
            ready: Mutex::new(ready),
            worker: Some(worker),
            pending: false,
            driver_us: 0,
        })
    }

    pub fn begin(&mut self) -> bool {
        if self.pending {
            return false;
        }
        self.pending = self.start.as_ref().is_some_and(|tx| tx.send(()).is_ok());
        self.pending
    }

    pub fn finish(&mut self) -> Result<T, wgpu::SurfaceError> {
        if !std::mem::take(&mut self.pending) {
            return Err(wgpu::SurfaceError::Other);
        }
        let (result, elapsed) = self
            .ready
            .get_mut()
            .map_err(|_| wgpu::SurfaceError::Other)?
            .recv()
            .map_err(|_| wgpu::SurfaceError::Other)?;
        self.driver_us = elapsed;
        result
    }
}

impl<T> Drop for Acquisition<T> {
    fn drop(&mut self) {
        self.start.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn one_request_per_frame_with_timeout_and_surface_loss() {
        let requests = Arc::new(AtomicUsize::new(0));
        let invoked = requests.clone();
        let mut p = Acquisition::spawn(move || match invoked.fetch_add(1, Ordering::SeqCst) {
            0 => Err(wgpu::SurfaceError::Timeout),
            2 => Err(wgpu::SurfaceError::Outdated),
            n => Ok(n),
        })
        .unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 0);
        assert!(p.begin());
        assert!(!p.begin());
        assert_eq!(p.finish(), Ok(1));
        assert_eq!(p.finish(), Err(wgpu::SurfaceError::Other));
        assert!(p.begin());
        assert_eq!(p.finish(), Err(wgpu::SurfaceError::Outdated));
        assert!(p.begin());
        assert_eq!(p.finish(), Ok(3));
        drop(p);
        assert_eq!(requests.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn teardown_drains_in_flight_request() {
        let calls = Arc::new(AtomicUsize::new(0));
        let worker = calls.clone();
        let mut p = Acquisition::spawn(move || Ok(worker.fetch_add(1, Ordering::SeqCst))).unwrap();
        assert!(p.begin());
        drop(p);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
