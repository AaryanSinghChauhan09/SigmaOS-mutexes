// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-mutexes — mutual-exclusion primitives.
//!
//! Provides [`SigmaMutex`], a poison-aware mutex with try-lock and
//! deadline-bounded acquisition, plus [`MutexRegistry`], a named-registry
//! for cross-component coordination tokens.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

/// A mutual-exclusion lock with timeout acquisition.
pub struct SigmaMutex<T> {
    inner: Mutex<T>,
}

impl<T> SigmaMutex<T> {
    /// Create a new mutex protecting `value`.
    pub fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(value),
        }
    }

    /// Block until the lock is acquired.
    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Attempt to acquire without blocking.
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        self.inner.try_lock().ok()
    }

    /// Attempt to acquire within `timeout`.
    ///
    /// Polls `try_lock` on a short interval; returns `None` if the
    /// deadline expires first. Suitable for bounded-wait coordination
    /// where a blocking `lock()` could deadlock a supervisor thread.
    pub fn lock_timeout(&self, timeout: Duration) -> Option<MutexGuard<'_, T>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(g) = self.try_lock() {
                return Some(g);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether the protected data is poisoned by a prior panic.
    pub fn is_poisoned(&self) -> bool {
        self.inner.is_poisoned()
    }

    /// Consume the mutex and return the protected value.
    pub fn into_inner(self) -> T {
        self.inner.into_inner().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T: Default> Default for SigmaMutex<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// Named registry of shared mutexes.
///
/// Components register a name once and share the same `Arc<Mutex<()>>`
/// token, giving cross-component mutual exclusion without global state
/// leaks (`Weak` references are pruned on lookup).
pub struct MutexRegistry {
    entries: Mutex<BTreeMap<String, Weak<Mutex<()>>>>,
}

impl MutexRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    /// Process-wide default registry.
    pub fn global() -> &'static MutexRegistry {
        static REG: OnceLock<MutexRegistry> = OnceLock::new();
        REG.get_or_init(MutexRegistry::new)
    }

    /// Get or create the named mutex token.
    pub fn get(&self, name: &str) -> Arc<Mutex<()>> {
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, w| w.strong_count() > 0);
        if let Some(w) = map.get(name) {
            if let Some(m) = w.upgrade() {
                return m;
            }
        }
        let m = Arc::new(Mutex::new(()));
        map.insert(name.to_string(), Arc::downgrade(&m));
        m
    }

    /// Number of live registered names.
    pub fn len(&self) -> usize {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.values().filter(|w| w.strong_count() > 0).count()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for MutexRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrange_lock_excludes_second() {
        let m = SigmaMutex::new(0);
        let g = m.lock();
        assert!(m.try_lock().is_none());
        drop(g);
        assert!(m.try_lock().is_some());
    }

    #[test]
    fn act_lock_timeout_expires() {
        let m = SigmaMutex::new(());
        let _g = m.lock();
        let start = Instant::now();
        assert!(m.lock_timeout(Duration::from_millis(20)).is_none());
        assert!(start.elapsed() >= Duration::from_millis(15));
    }

    #[test]
    fn act_lock_timeout_succeeds_after_release() {
        let m = Arc::new(SigmaMutex::new(7));
        let held = m.lock(); // hold so the waiter must wait for release
        let m2 = Arc::clone(&m);
        let h = std::thread::spawn(move || {
            let mut g = m2
                .lock_timeout(Duration::from_secs(2))
                .expect("should acquire after release");
            *g = 9;
        });
        std::thread::sleep(Duration::from_millis(30));
        drop(held);
        h.join().unwrap();
        assert_eq!(*m.lock(), 9);
    }

    #[test]
    fn assert_registry_shares_token() {
        let r = MutexRegistry::new();
        let a = r.get("component-x");
        let b = r.get("component-x");
        assert!(Arc::ptr_eq(&a, &b));
        let _g = a.lock().unwrap();
        assert!(b.try_lock().is_err());
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn assert_registry_prunes_dead_entries() {
        let r = MutexRegistry::new();
        {
            let _t = r.get("temp");
            assert_eq!(r.len(), 1);
        }
        let _other = r.get("other");
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn assert_stress_counter_exact() {
        let m = Arc::new(SigmaMutex::new(0usize));
        let mut hs = Vec::new();
        for _ in 0..8 {
            let m = Arc::clone(&m);
            hs.push(std::thread::spawn(move || {
                for _ in 0..1000 {
                    *m.lock() += 1;
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(*m.lock(), 8000);
    }
}
