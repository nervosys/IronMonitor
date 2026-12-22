//! HTTP clients on IronCrypto.
//!
//! reqwest is compiled with no cryptography provider of its own
//! (`rustls-tls-webpki-roots-no-provider`), so a client it builds uses the
//! process-wide rustls provider, and fails to build if there is none. Every
//! client here therefore comes from this module, which installs IronCrypto's
//! client provider (`ic_rustls::client_provider()`: post-quantum hybrid key
//! exchange first, classical as a fallback) before building one. A program that
//! installed a provider of its own first keeps it.

use std::sync::Once;

/// Make IronCrypto the process-wide rustls provider, once. A provider already
/// installed (by an embedding program) is left in place.
pub fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let _ = ic_rustls::client_provider().install_default();
    });
}

/// A rustls client configuration on IronCrypto trusting the Mozilla roots, for
/// code that speaks TLS itself rather than through reqwest (the endpoint probe).
pub fn client_config() -> Result<std::sync::Arc<rustls::ClientConfig>, rustls::Error> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        ic_rustls::client_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

/// An async client builder on IronCrypto.
pub fn client_builder() -> reqwest::ClientBuilder {
    install();
    reqwest::Client::builder()
}

/// A blocking client builder on IronCrypto.
pub fn blocking_client_builder() -> reqwest::blocking::ClientBuilder {
    install();
    reqwest::blocking::Client::builder()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_client_builds_on_ironcrypto() {
        super::blocking_client_builder()
            .build()
            .expect("a client builds once IronCrypto is the provider");
        let p = rustls::crypto::CryptoProvider::get_default().expect("a provider is installed");
        let groups: Vec<u16> = p.kx_groups.iter().map(|g| u16::from(g.name())).collect();
        // 0x11EB-0x11ED: SecP256r1MLKEM768, X25519MLKEM768, SecP384r1MLKEM1024.
        assert!(
            matches!(groups.first(), Some(0x11EB..=0x11ED)),
            "IronCrypto's client provider offers a post-quantum hybrid first: {groups:x?}"
        );
    }
}
