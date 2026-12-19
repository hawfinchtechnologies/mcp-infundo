use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::error::DispatchError;

#[derive(Debug, Clone)]
struct BreakerState {
    consecutive_failures: u32,
    opened_at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub struct CircuitBreaker {
    failure_threshold: u32,
    cooldown: Duration,
    states: Arc<Mutex<HashMap<String, BreakerState>>>,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new(3, Duration::from_secs(10))
    }
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, cooldown: Duration) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            cooldown,
            states: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn check_allowed(&self, backend_key: &str) -> Result<(), DispatchError> {
        let mut guard = self
            .states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(state) = guard.get_mut(backend_key) {
            if let Some(opened_at) = state.opened_at {
                if Instant::now().duration_since(opened_at) < self.cooldown {
                    return Err(DispatchError::CircuitOpen(backend_key.to_string()));
                }
                // Cooldown elapsed: transition to half-open and allow probe
                state.opened_at = None;
            }
        }
        Ok(())
    }

    pub fn record_success(&self, backend_key: &str) {
        let mut guard = self
            .states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(state) = guard.get_mut(backend_key) {
            state.consecutive_failures = 0;
            state.opened_at = None;
        }
    }

    pub fn record_failure(&self, backend_key: &str) {
        let mut guard = self
            .states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = guard
            .entry(backend_key.to_string())
            .or_insert(BreakerState {
                consecutive_failures: 0,
                opened_at: None,
            });
        state.consecutive_failures += 1;
        if state.consecutive_failures >= self.failure_threshold {
            state.opened_at = Some(Instant::now());
        }
    }
}
