use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crate::providers::Provider;

#[derive(Default)]
pub struct Cooldown(HashMap<(Provider, bool), Instant>);

impl Cooldown {
    pub fn paused(&self, provider: Provider, i2p: bool, now: Instant) -> bool {
        self.0
            .get(&(provider, i2p))
            .is_some_and(|until| now < *until)
    }

    pub fn observe(&mut self, provider: Provider, i2p: bool, error: &str, now: Instant) {
        let seconds = match error {
            "Rate limited" => 60,
            "Search provider challenge"
            | "Yahoo requires browser verification"
            | "Yahoo requires browser consent" => 120,
            _ => return,
        };
        self.0
            .insert((provider, i2p), now + Duration::from_secs(seconds));
    }
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/cooldown.rs");
}
