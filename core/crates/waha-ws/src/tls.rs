//! The TLS setup for `wss://` (spec R1): rustls with an explicit aws-lc-rs
//! provider (never the process default) and the OS verifier, the same one
//! reqwest uses for REST (M1-03), so both trust the same servers.

use std::sync::Arc;

use rustls::ClientConfig;

/// Builds the client config on a blocking thread: on Linux the verifier
/// reads the system's root certificates from disk.
///
/// # Errors
///
/// A text for the logs when the OS has no usable roots or the task failed.
pub(crate) async fn client_config() -> Result<Arc<ClientConfig>, String> {
    Err("not built".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::crypto::CryptoProvider;

    #[tokio::test]
    async fn tls_config_builds_with_an_explicit_aws_lc_provider_and_no_default() {
        let config = client_config().await.expect("the config builds");
        assert!(
            CryptoProvider::get_default().is_none(),
            "no process-default provider is installed"
        );
        let expected = rustls::crypto::aws_lc_rs::default_provider();
        let suites = |provider: &CryptoProvider| -> Vec<_> {
            provider
                .cipher_suites
                .iter()
                .map(|suite| suite.suite())
                .collect()
        };
        assert_eq!(suites(config.crypto_provider()), suites(&expected));
        assert!(config.alpn_protocols.is_empty());
    }
}
