//! Types shared by the daemon, the CLI and (through generated TypeScript) the apps.

/// Version of the wire protocol. Bump when a change breaks older clients.
pub const PROTOCOL_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    #[test]
    fn protocol_version_is_set() {
        let v = super::PROTOCOL_VERSION.to_string();
        assert_eq!(v, "1");
    }
}
