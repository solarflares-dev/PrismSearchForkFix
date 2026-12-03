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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_blocks_pause_the_same_provider_and_route() {
        let mut cooldown = Cooldown::default();
        let now = Instant::now();
        cooldown.observe(Provider::Bing, false, "Connection failed", now);
        assert!(!cooldown.paused(Provider::Bing, false, now));
        cooldown.observe(
            Provider::DuckDuckGo,
            false,
            "Search provider challenge",
            now,
        );
        assert!(cooldown.paused(Provider::DuckDuckGo, false, now + Duration::from_secs(119)));
        assert!(!cooldown.paused(Provider::DuckDuckGo, true, now));
        assert!(!cooldown.paused(Provider::DuckDuckGo, false, now + Duration::from_secs(120)));
    }
}
