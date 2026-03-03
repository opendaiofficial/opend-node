use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::types::TaskId;

/// Per-task isolation context.
/// Ensures resources, environment, and temp files from one task cannot leak to another.
pub struct TaskContext {
    pub task_id: TaskId,
    env: HashMap<String, String>,
    scratch_dir: PathBuf,
    deadline: Instant,
    max_output_bytes: usize,
    output_bytes_used: usize,
}

impl TaskContext {
    pub fn new(task_id: TaskId, timeout: Duration, scratch_root: &Path) -> Self {
        let scratch_dir = scratch_root.join(task_id.to_hex());
        Self {
            task_id,
            env: HashMap::new(),
            scratch_dir,
            deadline: Instant::now() + timeout,
            max_output_bytes: 10 * 1024 * 1024, // 10 MB default
            output_bytes_used: 0,
        }
    }

    pub fn with_max_output_bytes(mut self, max: usize) -> Self {
        self.max_output_bytes = max;
        self
    }

    pub fn set_env(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.env.insert(key.into(), value.into());
    }

    pub fn env(&self) -> &HashMap<String, String> {
        &self.env
    }

    pub fn scratch_dir(&self) -> &Path {
        &self.scratch_dir
    }

    pub fn ensure_scratch_dir(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.scratch_dir)
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Track output bytes produced by tool calls. Returns error if budget exceeded.
    pub fn track_output(&mut self, bytes: usize) -> Result<(), String> {
        self.output_bytes_used += bytes;
        if self.output_bytes_used > self.max_output_bytes {
            return Err(format!(
                "Output budget exceeded: {} > {} bytes",
                self.output_bytes_used, self.max_output_bytes
            ));
        }
        Ok(())
    }

    pub fn output_bytes_used(&self) -> usize {
        self.output_bytes_used
    }

    /// Clean up scratch directory when task completes.
    pub fn cleanup(&self) {
        let _ = std::fs::remove_dir_all(&self.scratch_dir);
    }
}

impl Drop for TaskContext {
    fn drop(&mut self) {
        self.cleanup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_task_id() -> TaskId {
        TaskId::new([0xab; 32])
    }

    #[test]
    fn scratch_dir_contains_task_hex() {
        let ctx = TaskContext::new(
            test_task_id(),
            Duration::from_secs(60),
            Path::new("/tmp/opend"),
        );
        let path = ctx.scratch_dir().to_string_lossy();
        assert!(
            path.contains("abab"),
            "scratch dir should contain task id hex"
        );
    }

    #[test]
    fn env_isolation() {
        let mut ctx = TaskContext::new(
            test_task_id(),
            Duration::from_secs(60),
            Path::new("/tmp/opend"),
        );
        ctx.set_env("MY_VAR", "my_val");
        assert_eq!(ctx.env().get("MY_VAR").unwrap(), "my_val");
        assert!(ctx.env().get("OTHER").is_none());
    }

    #[test]
    fn deadline_tracking() {
        let ctx = TaskContext::new(
            test_task_id(),
            Duration::from_secs(300),
            Path::new("/tmp/opend"),
        );
        assert!(!ctx.is_expired());
        assert!(ctx.remaining() > Duration::from_secs(290));
    }

    #[test]
    fn expired_task() {
        let ctx = TaskContext::new(
            test_task_id(),
            Duration::from_millis(0),
            Path::new("/tmp/opend"),
        );
        std::thread::sleep(Duration::from_millis(1));
        assert!(ctx.is_expired());
    }

    #[test]
    fn output_budget_tracking() {
        let mut ctx = TaskContext::new(
            test_task_id(),
            Duration::from_secs(60),
            Path::new("/tmp/opend"),
        )
        .with_max_output_bytes(100);
        assert!(ctx.track_output(50).is_ok());
        assert!(ctx.track_output(50).is_ok());
        assert!(ctx.track_output(1).is_err());
        assert_eq!(ctx.output_bytes_used(), 101);
    }

    #[test]
    fn ensure_scratch_dir_creates_directory() {
        let dir = std::env::temp_dir().join("opend_test_scratch");
        let ctx = TaskContext::new(test_task_id(), Duration::from_secs(60), &dir);
        ctx.ensure_scratch_dir().unwrap();
        assert!(ctx.scratch_dir().exists());
        ctx.cleanup();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
