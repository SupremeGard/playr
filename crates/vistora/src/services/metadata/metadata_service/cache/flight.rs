use std::sync::{Arc, Condvar, Mutex};

use super::ttl::{CacheKey, TtlCache};

pub(super) type FlightKey = (CacheKey, u64);

#[derive(Debug)]
pub(super) enum FlightOutcome<V> {
    Pending,
    Done(Option<Arc<V>>),
}

#[derive(Debug)]
pub(super) struct Flight<V> {
    outcome: Mutex<FlightOutcome<V>>,
    ready: Condvar,
}

impl<V> Flight<V> {
    pub(super) const fn new() -> Self {
        Self {
            outcome: Mutex::new(FlightOutcome::Pending),
            ready: Condvar::new(),
        }
    }

    pub(super) fn wait(&self) -> Option<Arc<V>> {
        let mut outcome = self
            .outcome
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match &*outcome {
                FlightOutcome::Done(done) => return done.clone(),
                FlightOutcome::Pending => {}
            }
            outcome = self
                .ready
                .wait(outcome)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    pub(super) fn complete(&self, result: Option<Arc<V>>) {
        {
            let mut outcome = self
                .outcome
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *outcome = FlightOutcome::Done(result);
        }
        self.ready.notify_all();
    }
}

pub(super) struct FlightGuard<'a, V> {
    cache: &'a TtlCache<V>,
    flight_key: FlightKey,
    flight: Arc<Flight<V>>,
    completed: bool,
}

impl<'a, V> FlightGuard<'a, V> {
    pub(super) const fn new(
        cache: &'a TtlCache<V>,
        flight_key: FlightKey,
        flight: Arc<Flight<V>>,
    ) -> Self {
        Self {
            cache,
            flight_key,
            flight,
            completed: false,
        }
    }

    pub(super) fn finish(mut self, outcome: Option<Arc<V>>) {
        self.completed = true;
        self.cache
            .finish_flight(&self.flight_key, &self.flight, outcome);
    }
}

impl<V> Drop for FlightGuard<'_, V> {
    fn drop(&mut self) {
        if !self.completed {
            self.cache
                .finish_flight(&self.flight_key, &self.flight, None);
        }
    }
}
