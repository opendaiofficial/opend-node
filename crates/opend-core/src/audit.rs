use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;

/// Structured audit log events for security compliance and forensics.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event_type")]
pub enum AuditEvent {
    TaskSubmitted {
        task_id: String,
        agent: String,
        provider: String,
    },
    TaskCompleted {
        task_id: String,
        agent: String,
        duration_ms: u64,
    },
    TaskFailed {
        task_id: String,
        agent: String,
        error: String,
    },
    ToolNetworkCall {
        task_id: String,
        tool: String,
        domain: String,
    },
    SecurityAlert {
        task_id: String,
        alert_type: String,
        detail: String,
    },
    PolicyViolation {
        task_id: String,
        rule: String,
        detail: String,
    },
    AdminAction {
        action: String,
        detail: String,
    },
}

/// Writes structured JSON audit events to a dedicated log file.
pub struct AuditLogger {
    writer: Mutex<Box<dyn Write + Send>>,
}

impl AuditLogger {
    pub fn new(path: PathBuf) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        Ok(Self {
            writer: Mutex::new(Box::new(file)),
        })
    }

    pub fn from_writer(w: Box<dyn Write + Send>) -> Self {
        Self {
            writer: Mutex::new(w),
        }
    }

    pub fn log(&self, event: AuditEvent) {
        let ts = chrono::Utc::now().to_rfc3339();
        let entry = serde_json::json!({
            "timestamp": ts,
            "event": event,
        });
        if let Ok(mut writer) = self.writer.lock() {
            let _ = writeln!(
                writer,
                "{}",
                serde_json::to_string(&entry).unwrap_or_default()
            );
            let _ = writer.flush();
        }
    }
}

/// No-op logger for when audit logging is disabled.
pub struct NoopAuditLogger;

impl NoopAuditLogger {
    pub fn log(&self, _event: AuditEvent) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn audit_logger_writes_json() {
        let buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        let buf_clone = buf.clone();

        struct SharedBuf(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedBuf {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let logger = AuditLogger::from_writer(Box::new(SharedBuf(buf_clone)));
        logger.log(AuditEvent::TaskSubmitted {
            task_id: "abc123".into(),
            agent: "test-agent".into(),
            provider: "openai".into(),
        });

        let data = buf.lock().unwrap();
        let line = String::from_utf8_lossy(&data);
        assert!(line.contains("TaskSubmitted"));
        assert!(line.contains("abc123"));
        assert!(line.contains("timestamp"));
    }

    #[test]
    fn audit_events_serialize() {
        let event = AuditEvent::SecurityAlert {
            task_id: "t1".into(),
            alert_type: "credential_leak".into(),
            detail: "API key found in tool args".into(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("SecurityAlert"));
        assert!(json.contains("credential_leak"));
    }
}
