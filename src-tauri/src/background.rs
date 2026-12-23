//! The background work of one Account: tasks that run until the Account stops.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::async_runtime::{self, JoinHandle};

/// Every task working for one Account, so they can be ended together. Cheap to clone.
#[derive(Clone, Default)]
pub struct BackgroundWork {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    tasks: Vec<JoinHandle<()>>,
    stopped: bool,
}

impl BackgroundWork {
    /// Runs `work` in the background; does nothing after [`Self::stop`].
    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let mut inner = self.lock();
        if inner.stopped {
            return;
        }
        inner.tasks.retain(|task| !task.inner().is_finished());
        inner.tasks.push(async_runtime::spawn(work));
    }

    /// Ends every task and waits until each has let go of what it held.
    pub async fn stop(&self) {
        let tasks = {
            let mut inner = self.lock();
            inner.stopped = true;
            std::mem::take(&mut inner.tasks)
        };
        for task in &tasks {
            task.abort();
        }
        for task in tasks {
            // An error only says that the task was ended.
            let _ = task.await;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stop_ends_running_work_and_refuses_more() {
        let held = Arc::new(());
        let forever = |held: Arc<()>| async move {
            let _held = held;
            std::future::pending::<()>().await;
        };
        let work = BackgroundWork::default();
        work.spawn(forever(held.clone()));
        work.spawn(forever(held.clone()));

        work.stop().await;
        assert_eq!(Arc::strong_count(&held), 1, "both tasks let go");

        work.spawn(forever(held.clone()));
        assert_eq!(Arc::strong_count(&held), 1);
    }
}
