use serde_json::Value;
use std::path::Path;

pub trait ProgressSink: Send + Sync {
    fn emit(&self, payload: Value);
    fn is_aborted(&self) -> bool;
    fn wait_if_paused(&self) {}
    fn verify_copies(&self) -> bool {
        false
    }
    fn copied(&self, _dst: &Path) {}
    fn throttle(&self, _bytes: u64) {}
}
