//! Manual world snapshot & rollback helpers (`minebrain snapshot` / `minebrain rollback`).

use mb_protocol::checkpoint::{
    resolve_world as proto_resolve_world, rollback_world_snapshot, save_world_snapshot,
};
use mb_protocol::client::HorizonClient;
use std::path::PathBuf;

pub fn resolve_world(ctl: &dyn HorizonClient, arg: Option<&str>) -> Result<String, String> {
    proto_resolve_world(ctl, arg)
}

pub fn save_snapshot(ctl: &dyn HorizonClient, world: &str) -> Result<PathBuf, String> {
    save_world_snapshot(ctl, world, "manual")
}

pub fn rollback_snapshot(ctl: &dyn HorizonClient, world: &str) -> Result<(), String> {
    rollback_world_snapshot(ctl, world, "manual")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;

    #[test]
    fn resolve_world_trims_explicit_arg_and_errors_when_unreported() {
        let mock = MockClient::default();
        assert_eq!(
            resolve_world(&mock, Some("  Test117217  ")).ok().as_deref(),
            Some("Test117217")
        );
        assert!(resolve_world(&mock, Some("   ")).is_err());
        assert!(resolve_world(&mock, None).is_err());
    }
}
