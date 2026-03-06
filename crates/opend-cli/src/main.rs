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
            name: None,
            router_url: None,
            public_url: None,
            allowed_providers: Vec::new(),
            max_policy: PolicyConfig::default(),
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
        skills: SkillsConfig::default(),
    }
}

async fn build_state(config: NodeConfig) -> anyhow::Result<AppState> {
    let identity = NodeIdentity::load_or_generate(&config.node.key_file)?;
    tracing::info!(node_id = %identity.node_id_hex(), "Node identity loaded");

    let scheduler = TaskScheduler::new(
        config.scheduler.max_queue_depth,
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

    let identity = Arc::new(identity);

    let memory_store = {
        let db_path = &config.storage.memory_db;
        if db_path.as_os_str().is_empty() {
            None
        } else {
            let url = format!("sqlite:{}", db_path.display());
            if let Some(parent) = db_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match opend_core::store::sqlite_memory_store::SqliteMemoryStore::new(&url).await {
                Ok(store) => {
                    tracing::info!(path = %db_path.display(), "SQLite memory store initialized");
                    Some(Arc::new(store) as Arc<dyn opend_core::store::memory_store::MemoryStore>)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to init SQLite memory store, memory disabled");
                    None
                }
            }
        }
    };

    let gossip = memory_store.as_ref().map(|ms| {
        Arc::new(opend_core::gossip::GossipService::new(
            ms.clone(),
            identity.clone(),
            config.node.router_url.clone(),
        ))
    });

    let (event_tx, _) = tokio::sync::broadcast::channel(256);

    let skill_index = if config.skills.enabled {
        opend_core::skill::SkillIndex::scan(
            &config.skills.dirs,
            &config.skills.entries,
        )
    } else {
        tracing::info!("Skills disabled by config");
        opend_core::skill::SkillIndex::scan(&[], &std::collections::HashMap::new())
    };

    Ok(AppState {
        identity,
        agents: Arc::new(config.agents.clone()),
        receipt_store,
        memory_store,
        scheduler: Arc::new(scheduler),
        tool_pool: Arc::new(ToolPool::new()),
        observer,
        config: Arc::new(config),
        prometheus_handle,
        event_bus: Arc::new(event_tx),
        gossip,
        skill_index: Arc::new(parking_lot::RwLock::new(skill_index)),
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info"));

    let is_json = std::env::var("OPEND_LOG_FORMAT")
        .map(|v| v == "json")
        .unwrap_or(false);

    if is_json {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    let args: Vec<String> = std::env::args().collect();
    let command = args.get(1).map(String::as_str).unwrap_or("run");

    match command {
        "run" | "-r" => {
            let config = load_config();
            let host = config.rpc.host.clone();
            let port = config.rpc.port;
            let router_url = config.node.router_url.clone();
            let node_name = config.node.name.clone();
            let state = build_state(config).await?;

            let node_id_hex = state.identity.node_id_hex();
            let providers = state.config.node.allowed_providers.join(", ");
            let router_display = router_url
                .as_deref()
                .unwrap_or("(standalone mode)");

            println!();
            println!("  opend v{}", env!("CARGO_PKG_VERSION"));
            println!("  Node ID   : {node_id_hex}");
            println!("  RPC       : http://{host}:{port}");
            println!("  Workers   : {}", state.config.node.max_workers);
            println!("  Providers : {}", if providers.is_empty() { "(any)" } else { &providers });
            println!("  Router    : {router_display}");
            println!("  Receipts  : {}", state.config.storage.receipts_db.display());
            println!("  Memory    : {}", state.config.storage.memory_db.display());
            println!();

            tracing::info!("Starting opend execution node...");

            if let Some(ref url) = router_url {
                let listen_url = state.config.node.public_url.clone().unwrap_or_else(|| {
                    let fallback = format!("http://{host}:{port}");
                    if host == "0.0.0.0" {
                        tracing::warn!(
                            "Registering with router using {fallback} -- set \
                             node.public_url in your config to the externally-reachable address"
                        );
                    }
                    fallback
                });
                let register_url = format!("{url}/nodes/register");
                let client = reqwest::Client::new();

                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
                let sig = state.identity.sign_registration(&listen_url, timestamp)
                    .unwrap_or_else(|e| { tracing::error!(error = %e, "Failed to sign registration"); [0u8; 65] });
                let sig_hex: String = sig.iter().map(|b| format!("{b:02x}")).collect();

                match client
                    .post(&register_url)
                    .json(&serde_json::json!({
                        "url": listen_url,
                        "name": node_name,
                        "node_id": node_id_hex,
                        "timestamp": timestamp,
                        "signature": sig_hex,
                    }))
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await
                {
                    Ok(_) => tracing::info!(router = %url, "Registered with router"),
                    Err(e) => tracing::warn!(router = %url, error = %e, "Failed to register with router"),
                }

                let heartbeat_url = format!("{url}/nodes/heartbeat");
                let heartbeat_listen = listen_url.clone();
                let heartbeat_client = client.clone();
                let heartbeat_identity = state.identity.clone();
                let heartbeat_node_id = node_id_hex.clone();
                tokio::spawn(async move {
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
                    loop {
                        interval.tick().await;
                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
                        let hb_sig = heartbeat_identity.sign_registration(&heartbeat_listen, ts)
                            .unwrap_or_else(|e| { tracing::error!(error = %e, "Failed to sign heartbeat"); [0u8; 65] });
                        let hb_sig_hex: String = hb_sig.iter().map(|b| format!("{b:02x}")).collect();
                        let _ = heartbeat_client
                            .post(&heartbeat_url)
                            .json(&serde_json::json!({
                                "url": heartbeat_listen,
                                "node_id": heartbeat_node_id,
                                "timestamp": ts,
                                "signature": hb_sig_hex,
                            }))
                            .timeout(std::time::Duration::from_secs(5))
                            .send()
                            .await;
                    }
                });
            }

            if let Some(ref gossip) = state.gossip {
                gossip.spawn_anti_entropy();
            }

            let server = opend_rpc::server::RpcServer::new(&host, port, state);
            let listener = tokio::net::TcpListener::bind(server.addr()).await?;
            tracing::info!("opend RPC server listening on {}", server.addr());

            axum::serve(listener, server.router().into_make_service_with_connect_info::<std::net::SocketAddr>())
                .with_graceful_shutdown(shutdown_signal())
                .await?;

            tracing::info!("opend node shut down gracefully");
        }
        "doctor" => {
            let config = load_config();
            println!("opend doctor v{}", env!("CARGO_PKG_VERSION"));
            println!();

            // Node identity
            print!("  [key]     Node identity ... ");
            match NodeIdentity::load_or_generate(&config.node.key_file) {
                Ok(id) => println!("OK  ({})", id.node_id_hex()),
                Err(e) => println!("FAIL  ({e})"),
            }

            // Config summary
            println!("  [config]  Key file      : {}", config.node.key_file.display());
            println!("  [config]  RPC           : {}:{}", config.rpc.host, config.rpc.port);
            println!("  [config]  Workers       : {}", config.node.max_workers);
            println!("  [config]  Providers     : {:?}", config.node.allowed_providers);

            // Storage checks
            let receipts_dir = config.storage.receipts_db.parent().unwrap_or(std::path::Path::new("."));
            let _ = std::fs::create_dir_all(receipts_dir);
            let writable = std::fs::metadata(receipts_dir)
                .map(|m| !m.permissions().readonly())
                .unwrap_or(false);
            print!("  [storage] Receipts dir   ... ");
            if writable {
                println!("OK  ({})", receipts_dir.display());
            } else {
                println!("FAIL  ({} not writable)", receipts_dir.display());
            }

            let memory_dir = config.storage.memory_db.parent().unwrap_or(std::path::Path::new("."));
            let _ = std::fs::create_dir_all(memory_dir);
            let writable = std::fs::metadata(memory_dir)
                .map(|m| !m.permissions().readonly())
                .unwrap_or(false);
            print!("  [storage] Memory dir     ... ");
            if writable {
                println!("OK  ({})", memory_dir.display());
            } else {
                println!("FAIL  ({} not writable)", memory_dir.display());
            }

            // Port check
            print!("  [net]     Port {}    ... ", config.rpc.port);
            let addr = format!("{}:{}", config.rpc.host, config.rpc.port);
            match std::net::TcpListener::bind(&addr) {
                Ok(_) => println!("OK  (available)"),
                Err(e) => println!("FAIL  ({e})"),
            }

            // Router connectivity (basic URL validation; full health check requires async)
            if let Some(ref url) = config.node.router_url {
                println!("  [net]     Router         : {url}");
            } else {
                println!("  [net]     Router         : (standalone mode)");
            }

            println!();
            println!("  Status: checks complete");
        }
        "info" => {
            println!("opend execution node v{}", env!("CARGO_PKG_VERSION"));
            println!("  Infrastructure layer for dAI ecosystem");
            println!("  Verifiable AI execution with signed receipts");
        }
        "--version" | "-V" => {
            println!("opend {}", env!("CARGO_PKG_VERSION"));
        }
        "--help" | "-h" | "help" => {
            println!("opend -- Decentralized AI Execution Node");
            println!();
            println!("USAGE:");
            println!("    opend [COMMAND]");
            println!();
            println!("COMMANDS:");
            println!("    run       Start the execution node (default)");
            println!("    doctor    Run diagnostic checks on node config and environment");
            println!("    info      Print version and description");
            println!("    help      Show this help message");
            println!();
            println!("OPTIONS:");
            println!("    --help, -h       Show this help message");
            println!("    --version, -V    Print version");
            println!();
            println!("ENVIRONMENT:");
            println!("    OPEND_CONFIG      Path to config file (default: node.json)");
            println!("    RUST_LOG          Log level filter (default: info)");
            println!("    OPEND_LOG_FORMAT  Log format: 'json' or 'pretty' (default: pretty)");
        }
        _ => {
            eprintln!("Usage: opend [run|doctor|info|help]");
            eprintln!("Try 'opend --help' for more information.");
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
