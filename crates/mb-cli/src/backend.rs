//! `--backend` selection.

use mb_ai::ctl::AnyCtl;

/// Build the control client for `--backend socket|cli|mcp` (default: environment-based).
pub fn build(backend: Option<&str>, lenient: bool) -> Result<AnyCtl, String> {
    let built = match backend {
        None => AnyCtl::from_env(),
        Some("cli") => AnyCtl::cli(),
        Some("socket") => AnyCtl::socket(),
        Some("mcp") => AnyCtl::mcp(),
        Some(other) => {
            return Err(format!(
                "unknown backend '{other}' (expected socket, cli, or mcp)"
            ));
        }
    };
    match built {
        Ok(c) => Ok(c),
        // Commands like `mcp` and `deaths` do not need a working game backend.
        Err(_) if lenient => AnyCtl::unavailable(),
        Err(e) => Err(e.to_string()),
    }
}
