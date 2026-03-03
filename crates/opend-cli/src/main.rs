use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tracing_subscriber::EnvFilter;

use opend_core::config::*;
use opend_core::identity::NodeIdentity;
use opend_core::observability::PrometheusObserver;
use opend_core::pool::ToolPool;
use opend_core::scheduler::TaskScheduler;
use opend_core::store::receipt_store::{MemoryReceiptStore, ReceiptStore};
use opend_core::store::sqlite_store::SqliteReceiptStore;
use opend_engine::observability::Observer;
use opend_rpc::state::AppState;

fn load_config() -> NodeConfig {
    let config_path = std::env::var("OPEND_CONFIG").unwrap_or_else(|_| "node.json".to_string());

    if let Ok(contents) = std::fs::read_to_string(&config_path) {
        serde_json::from_str(&contents).unwrap_or_else(|e| {
            tracing::warn!("Failed to parse config {config_path}: {e}, using defaults");
            default_config()
        })
    } else {
        tracing::info!("No config file found at {config_path}, using defaults");
        default_config()
    }
}

fn default_config() -> NodeConfig {
    NodeConfig {
        node: NodeSection {
            key_file: PathBuf::from("./data/node.key"),
            max_workers: 4,
        },
        rpc: RpcSection {
            host: "0.0.0.0".into(),
            port: 4269,
            tls: None,
            rate_limit: RateLimitConfig::default(),
        },
        agents: HashMap::new(),
        scheduler: SchedulerSection::default(),
        security: SecuritySection::default(),
        storage: StorageSection::default(),
    }
}

async fn build_state(config: NodeConfig) -> anyhow::Result<AppState> {
    let identity = NodeIdentity::load_or_generate(&config.node.key_file)?;
    tracing::info!(node_id = %identity.node_id_hex(), "Node identity loaded");

    let scheduler = TaskScheduler::new(
        config.scheduler.max_queue_depth,
        config.scheduler.per_agent_limit,
        config.node.max_workers,
        config.scheduler.circuit_breaker.clone(),
    );

    let receipt_store: Arc<dyn ReceiptStore> = {
        let db_path = &config.storage.receipts_db;
        if db_path.as_os_str().is_empty() {
            Arc::new(MemoryReceiptStore::new())
        } else {
            let url = format!("sqlite:{}", db_path.display());
            if let Some(parent) = db_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match SqliteReceiptStore::new(&url).await {
                Ok(store) => {
                    tracing::info!(path = %db_path.display(), "SQLite receipt store initialized");
                    Arc::new(store)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to init SQLite receipt store, falling back to in-memory");
                    Arc::new(MemoryReceiptStore::new())
                }
            }
        }
    };

    let observer: Arc<dyn Observer> = Arc::new(PrometheusObserver);

    let prometheus_handle = Some(opend_rpc::metrics::install_prometheus());

    let (event_tx, _) = tokio::sync::broadcast::channel(256);

    Ok(AppState {
        identity: Arc::new(identity),
        agents: Arc::new(config.agents.clone()),
        receipt_store,
        scheduler: Arc::new(scheduler),
        tool_pool: Arc::new(ToolPool::new()),
        observer,
        config: Arc::new(config),
        prometheus_handle,
        event_bus: Arc::new(event_tx),
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .json()
        .init();

    let args: Vec<String> = std::env::args().collect();
    let command = args.get(1).map(String::as_str).unwrap_or("run");

    match command {
        "run" => {
            let config = load_config();
            let host = config.rpc.host.clone();
            let port = config.rpc.port;
            let state = build_state(config).await?;

            tracing::info!("Starting opend execution node...");

            let server = opend_rpc::server::RpcServer::new(&host, port, state);
            let listener = tokio::net::TcpListener::bind(server.addr()).await?;
            tracing::info!("opend RPC server listening on {}", server.addr());

            axum::serve(listener, server.router())
                .with_graceful_shutdown(shutdown_signal())
                .await?;

            tracing::info!("opend node shut down gracefully");
        }
        "doctor" => {
            println!("opend doctor: checking node health...");
            let config = load_config();
            println!("  Version: {}", env!("CARGO_PKG_VERSION"));
            println!("  Config: key_file={}", config.node.key_file.display());
            println!("  RPC: {}:{}", config.rpc.host, config.rpc.port);
            println!("  Agents: {}", config.agents.len());
            println!("  Workers: {}", config.node.max_workers);
            println!("  Receipts DB: {}", config.storage.receipts_db.display());
            match NodeIdentity::load_or_generate(&config.node.key_file) {
                Ok(id) => println!("  Node ID: {}", id.node_id_hex()),
                Err(e) => println!("  Node ID: ERROR - {e}"),
            }
            println!("  Status: OK");
        }
        "info" => {
            println!("opend execution node v{}", env!("CARGO_PKG_VERSION"));
            println!("  Infrastructure layer for dAI ecosystem");
            println!("  Verifiable AI execution with signed receipts");
        }
        _ => {
            eprintln!("Usage: opend [run|doctor|info]");
            std::process::exit(1);
        }
    }

    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("Failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("Received Ctrl+C, initiating shutdown..."),
        _ = terminate => tracing::info!("Received SIGTERM, initiating shutdown..."),
    }
}
