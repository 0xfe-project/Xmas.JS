//! TLS configurations built from what a caller handed over: PEM keys, certificates and CAs.
//!
//! Everything here is rustls with the rustls-rustcrypto provider, the same stack fetch already
//! uses for its default client. Nothing is read from the system: a server gets the key and chain it
//! was given, and a client that was given a `ca` trusts that and nothing else, the way Node's `ca`
//! option replaces the default roots.
//!
//! Which keys can sign is the provider's business: rustls-rustcrypto signs with RSA (PKCS#1 or
//! PKCS#8), ECDSA P-256 and P-384 (SEC1 or PKCS#8) and Ed25519 (PKCS#8). An encrypted key, or a
//! key of any other kind, is refused when the configuration is built, not at the first handshake.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls_rustcrypto::provider())
}

/// What a TLS server was configured with, every field as the caller gave it (PEM text).
#[derive(Default, Clone)]
pub struct ServerOptions {
    pub key: String,
    pub cert: String,
    /// The CAs a client certificate is checked against, when one is asked for.
    pub ca: Option<String>,
    /// Ask the client for a certificate.
    pub request_cert: bool,
    /// With `request_cert`, refuse a client whose certificate is missing or does not verify.
    pub reject_unauthorized: bool,
}

/// What a TLS client was configured with. `None` everywhere is the default client.
#[derive(Default, Clone, PartialEq, Eq, Hash)]
pub struct ClientOptions {
    /// Trust these CAs (PEM) instead of the compiled-in web roots.
    pub ca: Option<String>,
    /// Accept any server certificate. The handshake signature is still checked.
    pub insecure: bool,
    /// A client certificate chain and its key (PEM), presented when the server asks.
    pub cert: Option<String>,
    pub key: Option<String>,
    /// TLS SNI and certificate verification name when dialing a separate address (e.g. a pinned IP).
    pub servername: Option<String>,
}

impl ClientOptions {
    pub fn is_default(&self) -> bool {
        *self == ClientOptions::default()
    }
}

/// Every certificate in a PEM text, in order: a chain is the leaf followed by its issuers.
pub fn certificates(pem: &str, what: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let certs = CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{what}: not a PEM certificate: {error}"))?;
    if certs.is_empty() {
        return Err(format!("{what}: no PEM certificate found"));
    }
    Ok(certs)
}

/// The one private key in a PEM text: PKCS#8, PKCS#1 (RSA) or SEC1 (EC).
pub fn private_key(pem: &str) -> Result<PrivateKeyDer<'static>, String> {
    if pem.contains("ENCRYPTED PRIVATE KEY") || pem.contains("Proc-Type: 4,ENCRYPTED") {
        return Err("key: an encrypted private key is not supported (passphrase)".to_string());
    }
    PrivateKeyDer::from_pem_slice(pem.as_bytes())
        .map_err(|error| format!("key: not a PEM private key: {error}"))
}

fn roots(pem: &str) -> Result<RootCertStore, String> {
    let mut store = RootCertStore::empty();
    for cert in certificates(pem, "ca")? {
        store
            .add(cert)
            .map_err(|error| format!("ca: not usable as a trust anchor: {error}"))?;
    }
    Ok(store)
}

/// A server configuration that speaks HTTP/1.1 only: node:http's server underneath does not do h2.
pub fn server_config(options: &ServerOptions) -> Result<Arc<ServerConfig>, String> {
    let chain = certificates(&options.cert, "cert")?;
    let key = private_key(&options.key)?;
    let provider = provider();
    // The key is loaded once up front so an unsupported key type is reported by name.
    let signing = provider
        .key_provider
        .load_private_key(key.clone_key())
        .map_err(|error| {
            format!(
                "key: this runtime cannot sign with it ({error}); \
                 supported: RSA, ECDSA P-256/P-384, Ed25519"
            )
        })?;
    matches_certificate(&*signing, &chain[0], &provider)?;

    let builder = ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("tls: {error}"))?;
    let builder = if options.request_cert {
        let ca = options
            .ca
            .as_deref()
            .ok_or("requestCert needs a ca to check client certificates against")?;
        let verifier = WebPkiClientVerifier::builder_with_provider(
            Arc::new(roots(ca)?),
            Arc::clone(&provider),
        );
        let verifier = if options.reject_unauthorized {
            verifier
        } else {
            verifier.allow_unauthenticated()
        };
        let verifier = verifier.build().map_err(|error| format!("ca: {error}"))?;
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let mut config = builder
        .with_single_cert(chain, key)
        .map_err(|error| format!("cert/key: {error}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Whether `key` is the key `cert` names: sign with one, verify with the other. rustls would only
/// notice a mismatch at the first handshake, as a failure the client reports and the server never
/// sees; Node refuses it at createServer ("key values mismatch"), and so does this.
fn matches_certificate(
    key: &dyn rustls::sign::SigningKey,
    cert: &CertificateDer<'_>,
    provider: &CryptoProvider,
) -> Result<(), String> {
    let algorithms = &provider.signature_verification_algorithms;
    let schemes = algorithms.supported_schemes();
    let signer = key
        .choose_scheme(&schemes)
        .ok_or("key: no signature scheme this runtime verifies fits it")?;
    const PROBE: &[u8] = b"xmas: does this key belong to this certificate";
    let signature = signer
        .sign(PROBE)
        .map_err(|error| format!("key: signing failed: {error}"))?;
    let leaf = webpki::EndEntityCert::try_from(cert)
        .map_err(|error| format!("cert: not a usable certificate: {error:?}"))?;
    let verified = algorithms
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme == signer.scheme())
        .flat_map(|(_, candidates)| candidates.iter())
        .any(|algorithm| leaf.verify_signature(*algorithm, PROBE, &signature).is_ok());
    if verified {
        Ok(())
    } else {
        Err("key values mismatch: the key is not the one the first certificate names".to_string())
    }
}

/// The client configuration fetch uses for one set of options.
pub fn client_config(options: &ClientOptions) -> Result<Arc<ClientConfig>, String> {
    let provider = provider();
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("tls: {error}"))?;
    let builder = if options.insecure {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
    } else {
        let roots = match &options.ca {
            Some(ca) => roots(ca)?,
            None => RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            },
        };
        builder.with_root_certificates(roots)
    };
    let config = match (&options.cert, &options.key) {
        (Some(cert), Some(key)) => builder
            .with_client_auth_cert(certificates(cert, "cert")?, private_key(key)?)
            .map_err(|error| format!("cert/key: {error}"))?,
        (None, None) => builder.with_no_client_auth(),
        _ => return Err("a client certificate needs both cert and key".to_string()),
    };
    Ok(Arc::new(config))
}

/// `rejectUnauthorized: false`: the certificate is not checked against anything, but the server
/// still has to prove it holds the key the certificate names, so the connection is at least
/// encrypted to whoever sent it.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
