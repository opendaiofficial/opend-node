use std::sync::Arc;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::PeerIpKeyExtractor;
use tower_governor::GovernorLayer;

pub type RateLimitLayer = GovernorLayer<PeerIpKeyExtractor, governor::middleware::NoOpMiddleware>;

/// Build a `GovernorLayer` that rate-limits per source IP.
pub fn build_rate_limit_layer(requests_per_second: u32, burst: u32) -> RateLimitLayer {
    let config = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(requests_per_second.into())
            .burst_size(burst)
            .finish()
            .expect("Failed to build governor config"),
    );
    GovernorLayer { config }
}
