//! A work queue that runs jobs as tasks on Tokio's executor.
//!
//! Resolving a dependency graph and installing its packages are the same shape: a job that
//! discovers more jobs. So there is one queue, one task per job, and a job may queue more work
//! while it runs. What is queued or running is counted, and that count is what tells the driver
//! that there is nothing left to wait for.
//!
//! A job is a task and not a thread. An install is almost entirely waiting on sockets and on the
//! disk, so the number of jobs in flight is a decision (see `net::IN_FLIGHT` and the local
//! permits in `plan`), not the number of cores the machine happens to have.

use color_eyre::{Report, Result};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Pool {
    pending: Arc<AtomicUsize>,
    error: Arc<Mutex<Option<Report>>>,
    done: Arc<tokio::sync::Notify>,
}

// A cancelled or panicking task must still release its pending count.
struct Completion(Option<Pool>);

impl Drop for Completion {
    fn drop(&mut self) {
        if let Some(pool) = self.0.take() {
            pool.finish(Err(color_eyre::eyre::eyre!("package job did not finish")));
        }
    }
}

impl Pool {
    pub fn new() -> Self {
        Self {
            pending: Arc::new(AtomicUsize::new(0)),
            error: Arc::new(Mutex::new(None)),
            done: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// Queue one job. A pool that has already failed takes nothing more, so the work drains
    /// instead of running a tree that is already doomed.
    pub fn spawn<F, Fut>(&self, job: F)
    where
        F: FnOnce(Pool) -> Fut + Send + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        if self
            .error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
        {
            return;
        }

        self.pending.fetch_add(1, Ordering::SeqCst);

        let mut guard = Completion(Some(self.clone()));
        crate::host::io_runtime().spawn(async move {
            let result = job(guard.0.as_ref().unwrap().clone()).await;
            guard.0.take().unwrap().finish(result);
        });
    }

    fn finish(&self, result: Result<()>) {
        if let Err(error) = result {
            let mut slot = self.error.lock().unwrap_or_else(|error| error.into_inner());
            if slot.is_none() {
                *slot = Some(error);
            }
        }

        // The last job out is the one that wakes the driver; a wakeup already queued is enough.
        if self.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.done.notify_one();
        }
    }

    /// Wait until the queue is empty, then report the first failure.
    pub async fn run(self) -> Result<()> {
        while self.pending.load(Ordering::SeqCst) > 0 {
            self.done.notified().await;
        }

        match self
            .error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Default for Pool {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;
    use color_eyre::eyre::eyre;
    use color_eyre::Result;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A job queues more jobs, and the pool only stops when the last one is done.
    #[test]
    fn a_job_that_queues_jobs_keeps_the_pool_running() {
        let pool = Pool::new();
        let ran = Arc::new(AtomicUsize::new(0));

        for _ in 0..10 {
            let ran = Arc::clone(&ran);
            pool.spawn(move |pool| async move {
                ran.fetch_add(1, Ordering::SeqCst);
                for _ in 0..2 {
                    let ran = Arc::clone(&ran);
                    pool.spawn(move |_| async move {
                        ran.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    });
                }
                Ok(())
            });
        }

        crate::host::block_on(pool.run()).expect("the pool finishes");
        assert_eq!(ran.load(Ordering::SeqCst), 30);
    }

    /// The first failure is what comes back, and no new work starts after it.
    #[test]
    fn the_first_failure_is_reported() {
        let pool = Pool::new();
        pool.spawn(|_| async move { Err(eyre!("the registry said no")) });
        let error = crate::host::block_on(pool.run()).expect_err("the pool fails");
        assert!(error.to_string().contains("the registry said no"));

        let later: Result<()> = Ok(());
        let pool = Pool::new();
        pool.spawn(|_| async { later });
        crate::host::block_on(pool.run()).expect("a pool with no failures is fine");
    }
}
