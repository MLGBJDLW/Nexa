//! Bounded native capture cleanup. Driver shutdown may outlive a tool timeout,
//! but it must not retain the input lane or create unlimited cleanup threads.
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

type Cleanup = Box<dyn FnOnce() + Send>;

pub(super) struct CaptureCleanupPool {
    slots: Arc<Slots>,
    sender: mpsc::SyncSender<Cleanup>,
}

struct Slots {
    available: Mutex<usize>,
    returned: Condvar,
}

/// The driver owns its permit until it actually exits. Returning a permit
/// wakes a waiting capture even when the caller timed out or unwound.
pub(super) struct CapturePermit(Arc<Slots>);

impl Drop for CapturePermit {
    fn drop(&mut self) {
        let mut available = self.0.available.lock().unwrap_or_else(|e| e.into_inner());
        *available += 1;
        self.0.returned.notify_one();
    }
}

impl CaptureCleanupPool {
    pub fn new(capacity: usize) -> Result<Self, String> {
        let (sender, receiver) = mpsc::sync_channel::<Cleanup>(capacity);
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..capacity {
            let receiver = Arc::clone(&receiver);
            std::thread::Builder::new()
                .name(format!("nexa-capture-cleanup-{index}"))
                .spawn(move || loop {
                    let task = match receiver.lock() {
                        Ok(receiver) => receiver.recv(),
                        Err(_) => return,
                    };
                    match task {
                        Ok(task) => task(),
                        Err(_) => return,
                    }
                })
                .map_err(|error| format!("Could not start capture cleanup worker: {error}"))?;
        }
        Ok(Self {
            slots: Arc::new(Slots {
                available: Mutex::new(capacity),
                returned: Condvar::new(),
            }),
            sender,
        })
    }

    pub fn acquire_for(&self, budget: Duration) -> Result<CapturePermit, String> {
        let available = self
            .slots
            .available
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (mut available, _) = self
            .slots
            .returned
            .wait_timeout_while(available, budget, |n| *n == 0)
            .unwrap_or_else(|e| e.into_inner());
        if *available == 0 {
            return Err(
                "Native capture workers are still stopping. No additional capture was started."
                    .into(),
            );
        }
        *available -= 1;
        Ok(CapturePermit(self.slots.clone()))
    }

    #[cfg(test)]
    pub fn acquire(&self) -> Result<CapturePermit, String> {
        self.acquire_for(Duration::ZERO)
    }

    /// A timed-out acknowledgement keeps the permit inside the cleanup job.
    #[cfg(test)]
    pub fn finish<F>(
        &self,
        permit: CapturePermit,
        cleanup: F,
        timeout: Duration,
    ) -> Result<(), String>
    where
        F: FnOnce() -> Result<(), String> + Send + 'static,
    {
        self.dispatch(permit, cleanup)?
            .recv_timeout(timeout)
            .map_err(|_| "Native capture cleanup is still pending".to_string())?
    }

    /// Admission covers startup, frame production and teardown. A caller may
    /// time out while the job retains its slot until the driver actually exits.
    pub fn dispatch<F>(
        &self,
        permit: CapturePermit,
        operation: F,
    ) -> Result<mpsc::Receiver<Result<(), String>>, String>
    where
        F: FnOnce() -> Result<(), String> + Send + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.sender
            .try_send(Box::new(move || {
                // Native jobs join their capture thread during unwind as well as
                // ordinary shutdown. Release only after the entire job has exited.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
                    .unwrap_or_else(|_| Err("Native capture cleanup panicked".into()));
                drop(permit);
                let _ = sender.send(result);
            }))
            .map_err(|_| "Native capture cleanup queue is unavailable".to_string())?;
        Ok(receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panicking_capture_jobs_do_not_permanently_consume_admission() {
        let pool = CaptureCleanupPool::new(2).unwrap();
        for _ in 0..4 {
            let result = pool.finish(
                pool.acquire().expect("previous capture returned its slot"),
                || panic!("simulated native capture failure"),
                Duration::from_secs(1),
            );
            assert_eq!(result.unwrap_err(), "Native capture cleanup panicked");
        }
        assert!(pool
            .finish(pool.acquire().unwrap(), || Ok(()), Duration::from_secs(1))
            .is_ok());
    }

    #[test]
    fn expired_admission_never_queues_work_and_unused_permits_return_immediately() {
        let pool = CaptureCleanupPool::new(1).unwrap();
        let held = pool.acquire().unwrap();
        assert!(pool.acquire_for(Duration::from_millis(5)).is_err());
        drop(held);
        assert!(pool.acquire().is_ok());
        assert_eq!(*pool.slots.available.lock().unwrap(), 1);
    }

    #[test]
    fn startup_timeout_retains_the_same_admission_until_the_worker_exits() {
        let pool = CaptureCleanupPool::new(1).unwrap();
        let (release, waiting) = mpsc::channel();
        let completion = pool
            .dispatch(pool.acquire().unwrap(), move || {
                waiting.recv().unwrap();
                Ok(())
            })
            .unwrap();
        assert!(completion.recv_timeout(Duration::from_millis(10)).is_err());
        assert!(
            pool.acquire().is_err(),
            "startup must not escape capture admission"
        );
        release.send(()).unwrap();
        completion
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert!(pool.acquire().is_ok());
    }

    #[test]
    fn stalled_cleanup_returns_to_the_caller_and_keeps_capture_admission_bounded() {
        let pool = CaptureCleanupPool::new(2).unwrap();
        let (release_one, wait_one) = mpsc::channel();
        let (release_two, wait_two) = mpsc::channel();
        assert!(pool
            .finish(
                pool.acquire().unwrap(),
                move || {
                    wait_one.recv().unwrap();
                    Ok(())
                },
                Duration::from_millis(10)
            )
            .is_err());
        assert!(pool
            .finish(
                pool.acquire().unwrap(),
                move || {
                    wait_two.recv().unwrap();
                    Ok(())
                },
                Duration::from_millis(10)
            )
            .is_err());
        assert!(pool.acquire().is_err());
        release_one.send(()).unwrap();
        release_two.send(()).unwrap();
        let first = pool.acquire_for(Duration::from_secs(1)).unwrap();
        let second = pool.acquire_for(Duration::from_secs(1)).unwrap();
        assert!(pool.acquire().is_err());
        drop((first, second));
        assert!(pool
            .finish(pool.acquire().unwrap(), || Ok(()), Duration::from_secs(1))
            .is_ok());
        assert!(pool
            .finish(
                pool.acquire().unwrap(),
                || Err("driver failed to stop".into()),
                Duration::from_secs(1)
            )
            .is_err());
        assert_eq!(*pool.slots.available.lock().unwrap(), 2);
    }
}
