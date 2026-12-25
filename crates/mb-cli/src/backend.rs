//! `--backend` selection (`socket`, `cli`, `mcp`, `native`).

use mb_ai::ctl::AnyCtl;
use mb_ai::native_motor::NativeMotorCtl;

/// Build the control client for `--backend socket|cli|mcp|native` (default: environment-based).
pub fn build(backend: Option<&str>, lenient: bool) -> Result<AnyCtl, String> {
    let built = match backend {
        None => AnyCtl::from_env(),
        Some("cli") => AnyCtl::cli(),
        Some("socket") => AnyCtl::socket(),
        Some("mcp") => AnyCtl::mcp(),
        Some("native") => AnyCtl::from_env()
            .map(|inner| AnyCtl::from_boxed(Box::new(NativeMotorCtl::new(Box::new(inner))))),
        Some(other) => {
            return Err(format!(
                "unknown backend '{other}' (expected socket, cli, mcp, or native)"
            ));
        }
    };
    match built {
        Ok(c) => Ok(c),
        // Commands like `mcp`, `deaths`, and `log` do not need a working game backend.
        Err(_) if lenient => AnyCtl::unavailable(),
        Err(e) => Err(e.to_string()),
    }
}
