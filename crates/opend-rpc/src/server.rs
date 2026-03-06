use std::net::SocketAddr;
use std::time::Duration;

use axum::routing::{get, post};
use axum::Router;
use tower::ServiceBuilder;
use tower_http::cors::CorsLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::methods;
use crate::middleware::rate_limit::build_rate_limit_layer;
use crate::state::AppState;

pub struct RpcServer {
    addr: SocketAddr,
    state: AppState,
}

impl RpcServer {
    pub fn new(host: &str, port: u16, state: AppState) -> Self {
        let addr: SocketAddr = format!("{host}:{port}")
            .parse()
            .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], port)));
        Self { addr, state }
    }

    fn base_router(&self) -> Router {
        Router::new()
            .route("/rpc", post(methods::rpc_handler))
            .route("/rpc/stream", post(methods::rpc_stream_handler))
            .route("/health", get(methods::health))
            .route("/info", get(methods::info))
            .route("/metrics", get(methods::metrics_handler))
            .route("/subscribe", get(methods::subscribe_events))
            .with_state(self.state.clone())
            .layer(
                ServiceBuilder::new()
                    .layer(TraceLayer::new_for_http())
                    .layer(TimeoutLayer::with_status_code(
                        axum::http::StatusCode::REQUEST_TIMEOUT,
                        Duration::from_secs(300),
                    ))
                    .layer(CorsLayer::permissive()),
            )
    }

    /// Router with rate limiting applied. Requires `ConnectInfo<SocketAddr>` on requests
    /// (added by `axum::serve` automatically when binding to a listener).
    pub fn router(&self) -> Router {
        let rate_limit = &self.state.config.rpc.rate_limit;
        let governor = build_rate_limit_layer(rate_limit.requests_per_second, rate_limit.burst);

        let rate_limited = Router::new()
            .route("/rpc", post(methods::rpc_handler))
            .route("/rpc/stream", post(methods::rpc_stream_handler))
            .with_state(self.state.clone())
            .layer(governor);

        Router::new()
            .merge(rate_limited)
            .route("/health", get(methods::health))
            .route("/info", get(methods::info))
            .route("/metrics", get(methods::metrics_handler))
            .route("/subscribe", get(methods::subscribe_events))
            .with_state(self.state.clone())
            .layer(
                ServiceBuilder::new()
                    .layer(TraceLayer::new_for_http())
                    .layer(TimeoutLayer::with_status_code(
                        axum::http::StatusCode::REQUEST_TIMEOUT,
                        Duration::from_secs(300),
                    ))
                    .layer(CorsLayer::permissive()),
            )
    }

    /// Router without rate limiting, for unit tests using `oneshot()`.
    pub fn test_router(&self) -> Router {
        self.base_router()
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub async fn serve(self) -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind(self.addr).await?;
        tracing::info!("opend RPC server listening on {}", self.addr);
        axum::serve(listener, self.router().into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
        Ok(())
    }
}
