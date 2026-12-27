//! HTTP clients on IronCrypto.
//!
//! reqwest is compiled with no cryptography provider of its own
//! (`rustls-no-provider`), so a client it builds uses the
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

/// A rustls client configuration on IronCrypto that trusts what the operating system
/// trusts, as the reqwest clients do, for code that speaks TLS itself rather than
/// through reqwest (the endpoint probe).
pub fn client_config() -> Result<std::sync::Arc<rustls::ClientConfig>, rustls::Error> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        ic_rustls::client_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_platform_verifier()?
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
    /// Network: a reqwest client accepts a public host and refuses a certificate that
    /// chains to no trusted root. The endpoint probe has its own such test.
    #[test]
    #[ignore = "needs the network"]
    fn a_client_checks_certificates_with_the_operating_system() {
        let client = super::blocking_client_builder().build().unwrap();
        client.head("https://github.com/").send().unwrap();
        let refused = client
            .head("https://untrusted-root.badssl.com/")
            .send()
            .unwrap_err();
        assert!(
            format!("{refused:?}").contains("UnknownIssuer"),
            "{refused:?}"
        );
    }

    /// A client built elsewhere has no TLS provider unless something else installed one
    /// first, so it fails at run time, and callers that ignore the error go quiet.
    #[test]
    fn every_http_client_is_built_here() {
        fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("src/tls.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (i, line) in text.lines().enumerate() {
                        let builds = [
                            "Client::builder(",
                            "Client::new(",
                            "ClientBuilder::new(",
                            "get(",
                        ];
                        if builds.iter().any(|b| {
                            line.contains(&format!("reqwest::{b}"))
                                || line.contains(&format!("reqwest::blocking::{b}"))
                        }) {
                            found.push(format!("{}:{}", path.display(), i + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        scan(&src, &mut found);
        assert!(found.is_empty(), "use crate::tls instead: {found:#?}");
    }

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
