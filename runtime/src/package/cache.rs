//! A cache whose misses are filled by one task and awaited by the rest.

use cached::{Cached, UnboundCache};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::{fmt::Debug, hash::Hash, sync::Arc};
use tokio::sync::OnceCell;

type Loader<K, V> = Box<dyn Fn(K) -> Pin<Box<dyn Future<Output = V> + Send>> + Send + Sync>;

pub struct Cache<K: Eq + Hash + Clone + Send + Debug + 'static, V: Clone + Send + 'static> {
    loader: Loader<K, V>,
    map: Mutex<UnboundCache<K, Arc<OnceCell<V>>>>,
}

impl<K: Eq + Hash + Clone + Send + Debug + 'static, V: Clone + Send + 'static> Cache<K, V> {
    pub fn new(
        loader: impl Fn(K) -> Pin<Box<dyn Future<Output = V> + Send>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            loader: Box::new(loader),
            map: Mutex::new(UnboundCache::new()),
        }
    }

    /// The value for a key: one task loads it, and every task that asks meanwhile waits on that
    /// one instead of starting a second request.
    pub async fn get(&self, key: K) -> V {
        let cell = self
            .map
            .lock()
            .unwrap()
            .cache_get_or_set_with(key.clone(), || Arc::new(OnceCell::new()))
            .clone();

        let loader = &self.loader;
        let value = cell.get_or_init(|| loader(key)).await;
        value.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::Cache;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn a_cancelled_loader_can_be_retried_without_evicting_other_keys() {
        static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
        let cache = Cache::new(|key: u8| {
            Box::pin(async move {
                let attempt = ATTEMPTS.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    std::future::pending::<()>().await;
                }
                key
            })
        });
        crate::host::block_on(async {
            tokio::select! {
                biased;
                _ = cache.get(1) => panic!("the first loader should not complete"),
                _ = std::future::ready(()) => {}
            }
            assert_eq!(cache.get(2).await, 2);
            assert_eq!(cache.get(1).await, 1);
            assert_eq!(cache.get(2).await, 2);
            assert_eq!(ATTEMPTS.load(Ordering::SeqCst), 3);
        });
    }

    /// Twenty tasks ask for the same key at the same time: one loader call, twenty answers.
    #[test]
    fn a_miss_is_filled_once_for_everyone_waiting() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);

        let cache = Arc::new(Cache::new(|_key: String| {
            Box::pin(async move {
                CALLS.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(50)).await;
                7usize
            })
        }));

        crate::host::block_on(async {
            let mut tasks = vec![];
            for _ in 0..20 {
                let cache = Arc::clone(&cache);
                tasks.push(
                    crate::host::io_runtime()
                        .spawn(async move { cache.get("key".to_string()).await }),
                );
            }
            for task in tasks {
                assert_eq!(task.await.unwrap(), 7);
            }
        });

        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }
}
