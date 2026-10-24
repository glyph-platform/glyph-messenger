use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glyph_crypto::Identity;
use glyph_protocol::InviteTicket;
use iroh::{Endpoint, RelayConfig, RelayMap, RelayUrl, Watcher};
use n0_future::StreamExt;
use tokio::time::sleep;
use tracing::{debug, info, warn};

use crate::addr::ticket_from_endpoint;
use crate::events::NetEvent;

/// Primary immutable community relay hardcoded into the application.
pub const PRIMARY_RELAY: &str = "https://ретранслятор.мснжер.рф";

/// Backward compatibility alias.
// pub const PRIMARY_DEFAULT_RELAY: &str = HARDCODED_PRIMARY_RELAY;

/// Default public fallback relays operated by Number 0 (n0) across multiple regions.
pub const DEFAULT_FALLBACK_RELAYS: &[&str] = &[
    "https://euc1-1.relay.n0.iroh.link.",
    "https://use1-1.relay.n0.iroh.link.",
    "https://usw1-1.relay.n0.iroh.link.",
    "https://aps1-1.relay.n0.iroh.link.",
    "https://euc1-1.staging-relay.n0.iroh.link.",
    "https://use1-1.staging-relay.n0.iroh.link.",
];

/// Default public relays. The primary community relay is hardcoded first,
/// followed by Number 0 (n0) multi-region public fallback relays.
pub const DEFAULT_RELAYS: &[&str] = &[
    PRIMARY_RELAY,
    "https://euc1-1.relay.n0.iroh.link.",
    "https://use1-1.relay.n0.iroh.link.",
    "https://usw1-1.relay.n0.iroh.link.",
    "https://aps1-1.relay.n0.iroh.link.",
    "https://euc1-1.staging-relay.n0.iroh.link.",
    "https://use1-1.staging-relay.n0.iroh.link.",
];

/// Normalizes a relay URL string (adding https:// if scheme is missing) and validates that it parses as a RelayUrl.
pub fn normalize_relay_url(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        format!("https://{trimmed}")
    } else {
        trimmed.to_string()
    };
    if with_scheme.parse::<RelayUrl>().is_ok() { Some(with_scheme) } else { None }
}

/// Returns the list of built-in fallback relay URLs.
pub fn default_fallback_relays() -> Vec<RelayUrl> {
    DEFAULT_FALLBACK_RELAYS.iter().filter_map(|s| s.parse().ok()).collect()
}

/// Returns the list of all default relay URLs including the hardcoded primary relay.
pub fn default_relays() -> Vec<RelayUrl> {
    DEFAULT_RELAYS.iter().filter_map(|s| s.parse().ok()).collect()
}

/// Parses custom fallback relay URLs from parameters and environment variables, merging them
/// with the built-in default relay pool. The primary community relay (`HARDCODED_PRIMARY_RELAY`)
/// is permanently hardcoded at index 0 and can never be displaced by config.
pub fn build_relay_candidates(custom_relays: &[String]) -> Vec<RelayUrl> {
    let mut result = Vec::new();

    // 1. PRIMARY COMMUNITY RELAY IS ALWAYS #1
    if let Ok(primary_url) = PRIMARY_RELAY.parse::<RelayUrl>() {
        result.push(primary_url);
    }

    // 2. Explicit user/configured fallback relays
    for r in custom_relays {
        let trimmed = r.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            let normalized = if !trimmed.starts_with("http://") && !trimmed.starts_with("https://")
            {
                format!("https://{trimmed}")
            } else {
                trimmed.to_string()
            };
            if let Ok(url) = normalized.parse::<RelayUrl>() {
                if !result.contains(&url) {
                    result.push(url);
                }
            } else {
                warn!(relay = %r, "Failed to parse custom relay URL");
            }
        }
    }

    // 3. Environment variable GLYPH_RELAYS or GLYPH_RELAY_URL (comma/semicolon/newline separated)
    if let Ok(env_val) = std::env::var("GLYPH_RELAYS").or_else(|_| std::env::var("GLYPH_RELAY_URL"))
    {
        for part in env_val.split(|c| c == ',' || c == ';' || c == '\n' || c == ' ') {
            let trimmed = part.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                let normalized =
                    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                        format!("https://{trimmed}")
                    } else {
                        trimmed.to_string()
                    };
                if let Ok(url) = normalized.parse::<RelayUrl>() {
                    if !result.contains(&url) {
                        result.push(url);
                    }
                }
            }
        }
    }

    // 4. Default fallback relays
    for def in default_fallback_relays() {
        if !result.contains(&def) {
            result.push(def);
        }
    }

    result
}

/// Constructs a shared `RelayMap` containing the provided candidates.
pub fn create_relay_map(candidates: &[RelayUrl]) -> RelayMap {
    RelayMap::from_iter(candidates.iter().cloned())
}

/// Adds the fallback candidates (all candidates after the pinned primary) to the relay map.
///
/// The endpoint starts with only the primary relay configured so that iroh cannot choose a
/// fallback based on latency before the primary has had a chance to connect.
pub fn enable_fallback_relays(relay_map: &RelayMap, candidates: &[RelayUrl]) -> usize {
    let mut added = 0;
    for relay in candidates.iter().skip(1) {
        if !relay_map.contains(relay) {
            relay_map.insert(relay.clone(), Arc::new(RelayConfig::from(relay.clone())));
            added += 1;
        }
    }
    added
}

/// Spawns the relay failover supervisor task.
///
/// It monitors `endpoint.home_relay_status()` and `endpoint.watch_addr()`.
/// If the active home relay fails or disconnects (e.g. Ping timeout, connection reset),
/// it marks the failed relay as on-cooldown, removes it from the shared `RelayMap`, ensures
/// alternative candidate relays are present in `RelayMap`, and calls `endpoint.network_change().await`
/// to force iroh to probe and switch to another relay immediately.
///
/// When the home relay changes, it also generates and emits an updated `InviteTicket`.
pub fn spawn_relay_supervisor(
    endpoint: Endpoint,
    relay_map: RelayMap,
    candidates: Vec<RelayUrl>,
    identity: Identity,
    display_name: String,
    event_tx: async_channel::Sender<NetEvent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut status_stream = endpoint.home_relay_status().stream();
        let mut addr_stream = endpoint.watch_addr().stream();

        let mut cooldowns: HashMap<RelayUrl, Instant> = HashMap::new();
        let mut last_failover = Instant::now() - Duration::from_secs(60);
        let mut consecutive_failures: u32 = 0;
        let mut last_published_ticket: Option<InviteTicket> = None;

        let check_interval = Duration::from_secs(5);
        let cooldown_duration = Duration::from_secs(120);
        let min_failover_interval = Duration::from_secs(3);

        info!(
            candidate_count = candidates.len(),
            "Relay supervisor active: monitoring home relay and automatic failover"
        );

        loop {
            tokio::select! {
                // Monitor home relay status changes
                status_opt = status_stream.next() => {
                    let Some(relays) = status_opt else { break; };

                    let is_connected = relays.iter().any(|r| r.is_connected());
                    if is_connected {
                        if consecutive_failures > 0 {
                            let connected_url = relays
                                .iter()
                                .find(|r| r.is_connected())
                                .map(|r| r.url().to_string())
                                .unwrap_or_default();
                            info!(relay = %connected_url, "Home relay connected and active; resetting failure counter");
                            consecutive_failures = 0;
                        }
                    } else {
                        consecutive_failures += 1;
                        let last_err_str = relays.first().and_then(|r| r.last_error()).map(|e| e.to_string());
                        let current_url = relays.first().map(|r| r.url().clone());

                        debug!(
                            ?current_url,
                            consecutive_failures,
                            ?last_err_str,
                            "Home relay is not connected"
                        );

                        // Trigger failover if an error was reported (e.g. Ping timeout) or if repeated failures
                        let should_failover = last_err_str.is_some() || consecutive_failures >= 2;

                        if should_failover && last_failover.elapsed() >= min_failover_interval {
                            if let Some(failed_url) = current_url {
                                warn!(
                                    relay = %failed_url,
                                    error = ?last_err_str,
                                    "Home relay is down/timed out; initiating failover to alternative relay..."
                                );
                                last_failover = Instant::now();
                                cooldowns.insert(failed_url.clone(), Instant::now() + cooldown_duration);

                                // Remove failed relay from active map so iroh probe cannot re-select it
                                relay_map.remove(&failed_url);

                                // Evict expired cooldowns
                                let now = Instant::now();
                                cooldowns.retain(|_, until| *until > now);

                                // Collect candidate relays not currently in cooldown
                                let mut available: Vec<_> = candidates
                                    .iter()
                                    .filter(|u| !cooldowns.contains_key(*u))
                                    .cloned()
                                    .collect();

                                if available.is_empty() {
                                    warn!("All candidate relays were on cooldown; clearing cooldowns to retry pool");
                                    cooldowns.clear();
                                    available = candidates.clone();
                                }

                                // Ensure available candidate relays are in the map
                                for u in &available {
                                    if !relay_map.contains(u) {
                                        relay_map.insert(u.clone(), Arc::new(RelayConfig::from(u.clone())));
                                    }
                                }

                                // Force network_change to trigger iroh net_report probe across available relays
                                endpoint.network_change().await;
                            }
                        }
                    }
                }

                // Periodic watchdog check in case status_stream stalls during backoff sleep
                _ = sleep(check_interval) => {
                    let statuses = endpoint.home_relay_status().get();
                    let is_connected = statuses.iter().any(|r| r.is_connected());
                    if !is_connected {
                        consecutive_failures += 1;
                        if consecutive_failures >= 3 && last_failover.elapsed() >= min_failover_interval {
                            if let Some(current) = statuses.first().map(|r| r.url().clone()) {
                                warn!(
                                    relay = %current,
                                    consecutive_failures,
                                    "Watchdog detected persistent relay disconnection; triggering failover..."
                                );
                                last_failover = Instant::now();
                                cooldowns.insert(current.clone(), Instant::now() + cooldown_duration);
                                relay_map.remove(&current);

                                let now = Instant::now();
                                cooldowns.retain(|_, until| *until > now);

                                let mut available: Vec<_> = candidates
                                    .iter()
                                    .filter(|u| !cooldowns.contains_key(*u))
                                    .cloned()
                                    .collect();

                                if available.is_empty() {
                                    cooldowns.clear();
                                    available = candidates.clone();
                                }

                                for u in &available {
                                    if !relay_map.contains(u) {
                                        relay_map.insert(u.clone(), Arc::new(RelayConfig::from(u.clone())));
                                    }
                                }

                                endpoint.network_change().await;
                            }
                        }
                    } else {
                        consecutive_failures = 0;
                    }
                }

                // Monitor endpoint address changes (e.g. home relay switched or IP changed)
                new_addr_opt = addr_stream.next() => {
                    let Some(addr) = new_addr_opt else { break; };
                    if let Ok(ticket) = ticket_from_endpoint(&identity, &addr, display_name.clone()) {
                        let is_new = last_published_ticket.as_ref().map(|t| t != &ticket).unwrap_or(true);
                        if is_new {
                            info!(
                                relay = ?ticket.relay_url,
                                addrs = ?ticket.addrs,
                                "Endpoint address/relay updated, updating published InviteTicket"
                            );
                            last_published_ticket = Some(ticket.clone());
                            let _ = event_tx.send(NetEvent::Listening {
                                endpoint_id: identity.endpoint_id(),
                                ticket,
                            }).await;
                        }
                    }
                }
            }
        }

        info!("Relay supervisor task ended");
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_russian_relay_url() {
        let raw = PRIMARY_RELAY;
        let parsed = raw.parse::<RelayUrl>();
        assert!(parsed.is_ok(), "Failed to parse: {:?}", parsed.err());
        let u = parsed.unwrap();
        println!("Parsed russian relay: {}", u);
    }

    #[test]
    fn test_default_relays_parse() {
        let defaults = default_relays();
        assert!(!defaults.is_empty());
        assert_eq!(defaults.len(), DEFAULT_RELAYS.len());
        assert_eq!(defaults[0], PRIMARY_RELAY.parse::<RelayUrl>().unwrap());
    }

    #[test]
    fn test_build_relay_candidates_order_and_dedup() {
        let custom = vec![
            "https://my-relay.example.com".to_string(),
            "https://euc1-1.relay.n0.iroh.link.".to_string(), // duplicate with default
        ];
        let candidates = build_relay_candidates(&custom);
        // Primary community relay is ALWAYS #1
        assert_eq!(candidates[0], PRIMARY_RELAY.parse::<RelayUrl>().unwrap());
        // User custom relay follows with high priority
        assert_eq!(candidates[1].to_string(), "https://my-relay.example.com/");
        // Count total unique
        let my_relay_count =
            candidates.iter().filter(|c| c.to_string().contains("my-relay.example.com")).count();
        assert_eq!(my_relay_count, 1);
        let euc_count = candidates
            .iter()
            .filter(|c| c.to_string().contains("euc1-1.relay.n0.iroh.link"))
            .count();
        assert_eq!(euc_count, 1);
    }

    #[test]
    fn test_relay_map_operations() {
        let candidates = default_relays();
        let map = create_relay_map(&candidates);
        assert_eq!(map.len(), candidates.len());

        let target = &candidates[0];
        assert!(map.contains(target));

        map.remove(target);
        assert!(!map.contains(target));
        assert_eq!(map.len(), candidates.len() - 1);

        map.insert(target.clone(), Arc::new(RelayConfig::from(target.clone())));
        assert!(map.contains(target));
        assert_eq!(map.len(), candidates.len());
    }
}
