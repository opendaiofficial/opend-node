use metrics::{counter, gauge, histogram};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};

pub fn install_prometheus() -> PrometheusHandle {
    PrometheusBuilder::new()
        .install_recorder()
        .expect("Failed to install Prometheus recorder")
}

pub fn record_request(method: &str) {
    counter!("opend_rpc_requests_total", "method" => method.to_string()).increment(1);
}

pub fn record_request_duration(method: &str, duration_ms: u64) {
    histogram!("opend_rpc_request_duration_ms", "method" => method.to_string())
        .record(duration_ms as f64);
}

pub fn record_execution_complete(agent: &str) {
    counter!("opend_executions_total", "agent" => agent.to_string(), "status" => "completed")
        .increment(1);
}

pub fn record_execution_failed(agent: &str) {
    counter!("opend_executions_total", "agent" => agent.to_string(), "status" => "failed")
        .increment(1);
}

pub fn set_queue_depth(depth: usize) {
    gauge!("opend_scheduler_queue_depth").set(depth as f64);
}
