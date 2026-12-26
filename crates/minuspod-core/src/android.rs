//! Secure connections on Android.

use std::sync::OnceLock;

use reqwest::Certificate;

static TRUSTED: OnceLock<Vec<Certificate>> = OnceLock::new();

/// Tells the app which certificate authorities the phone trusts, in DER form. That includes those
/// the user installed, so a home server's own CA works. Has to come before the first connection.
pub fn trust(authorities: &[Vec<u8>]) {
    TRUSTED.get_or_init(|| {
        #[expect(
            deprecated,
            reason = "the other provider needs CMake and is much bigger"
        )]
        let ring = rustls::crypto::ring::default_provider();
        // Fails only if one is set already, which is as good.
        let _ = ring.install_default();
        let certs = authorities.iter();
        certs
            .filter_map(|c| Certificate::from_der(c).ok())
            .collect()
    });
}

pub(crate) fn trusted() -> Vec<Certificate> {
    TRUSTED.get().cloned().unwrap_or_default()
}
