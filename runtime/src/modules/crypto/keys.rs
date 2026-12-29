//! Asymmetric and secret key representation, PEM/DER parsing & exporting, and keypair generation.

use const_oid::ObjectIdentifier;
use crypto_bigint::BoxedUint;
use der::Decode;
use der::asn1::OctetStringRef;
use p256::elliptic_curve::Generate;
use pem_rfc7468::LineEnding;
use pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey, EncodeRsaPrivateKey, EncodeRsaPublicKey};
use pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey, PrivateKeyInfoRef};
use rsa::traits::PublicKeyParts;
use spki::SubjectPublicKeyInfoRef;

const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const OID_P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const OID_P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
const OID_ED25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const OID_X25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.110");

// RFC 8410 v1 DER prefixes for 32-byte Ed25519 / X25519 keys (byte-for-byte identical to Node 24).
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
const ED25519_PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];
const X25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];
const X25519_PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20,
];

#[derive(Clone)]
pub(crate) enum StoredKey {
    Secret(Vec<u8>),
    RsaPublic(rsa::PublicKey),
    RsaPrivate(rsa::PrivateKey),
    EcP256Public(p256::PublicKey),
    EcP256Private(p256::SecretKey),
    EcP384Public(p384::PublicKey),
    EcP384Private(p384::SecretKey),
    Ed25519Public(ed25519_dalek::VerifyingKey),
    Ed25519Private(ed25519_dalek::SigningKey),
    X25519Public(x25519_dalek::PublicKey),
    X25519Private(x25519_dalek::StaticSecret),
}

pub(crate) enum ExportedKey {
    Bytes(Vec<u8>),
    Pem(String),
}

impl StoredKey {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Secret(_) => "secret",
            Self::RsaPublic(_)
            | Self::EcP256Public(_)
            | Self::EcP384Public(_)
            | Self::Ed25519Public(_)
            | Self::X25519Public(_) => "public",
            Self::RsaPrivate(_)
            | Self::EcP256Private(_)
            | Self::EcP384Private(_)
            | Self::Ed25519Private(_)
            | Self::X25519Private(_) => "private",
        }
    }

    pub(crate) fn asymmetric_key_type(&self) -> Option<&'static str> {
        Some(match self {
            Self::Secret(_) => return None,
            Self::RsaPublic(_) | Self::RsaPrivate(_) => "rsa",
            Self::EcP256Public(_)
            | Self::EcP256Private(_)
            | Self::EcP384Public(_)
            | Self::EcP384Private(_) => "ec",
            Self::Ed25519Public(_) | Self::Ed25519Private(_) => "ed25519",
            Self::X25519Public(_) | Self::X25519Private(_) => "x25519",
        })
    }

    pub(crate) fn to_public(&self) -> Result<Self, String> {
        Ok(match self {
            Self::Secret(_) => {
                return Err("cannot derive a public key from a secret key".into());
            }
            Self::RsaPublic(k) => Self::RsaPublic(k.clone()),
            Self::RsaPrivate(k) => Self::RsaPublic(k.to_public_key()),
            Self::EcP256Public(k) => Self::EcP256Public(*k),
            Self::EcP256Private(k) => Self::EcP256Public(k.public_key()),
            Self::EcP384Public(k) => Self::EcP384Public(*k),
            Self::EcP384Private(k) => Self::EcP384Public(k.public_key()),
            Self::Ed25519Public(k) => Self::Ed25519Public(*k),
            Self::Ed25519Private(k) => Self::Ed25519Public(k.verifying_key()),
            Self::X25519Public(k) => Self::X25519Public(*k),
            Self::X25519Private(k) => Self::X25519Public(x25519_dalek::PublicKey::from(k)),
        })
    }

    pub(crate) fn info_json(&self) -> String {
        let mut obj = serde_json::Map::new();
        obj.insert("type".into(), self.kind().into());
        match self {
            Self::Secret(bytes) => {
                obj.insert("symmetricKeySize".into(), bytes.len().into());
            }
            Self::RsaPublic(k) => {
                obj.insert("asymmetricKeyType".into(), "rsa".into());
                obj.insert("modulusLength".into(), k.n().bit_width_vartime().into());
                obj.insert("publicExponentHex".into(), bytes_hex(&k.e_bytes()).into());
            }
            Self::RsaPrivate(k) => {
                obj.insert("asymmetricKeyType".into(), "rsa".into());
                obj.insert("modulusLength".into(), k.n().bit_width_vartime().into());
                obj.insert("publicExponentHex".into(), bytes_hex(&k.e_bytes()).into());
            }
            Self::EcP256Public(_) | Self::EcP256Private(_) => {
                obj.insert("asymmetricKeyType".into(), "ec".into());
                obj.insert("namedCurve".into(), "prime256v1".into());
            }
            Self::EcP384Public(_) | Self::EcP384Private(_) => {
                obj.insert("asymmetricKeyType".into(), "ec".into());
                obj.insert("namedCurve".into(), "secp384r1".into());
            }
            Self::Ed25519Public(_) | Self::Ed25519Private(_) => {
                obj.insert("asymmetricKeyType".into(), "ed25519".into());
            }
            Self::X25519Public(_) | Self::X25519Private(_) => {
                obj.insert("asymmetricKeyType".into(), "x25519".into());
            }
        }
        serde_json::Value::Object(obj).to_string()
    }

    pub(crate) fn equals(&self, other: &Self) -> bool {
        if self.kind() != other.kind() || self.asymmetric_key_type() != other.asymmetric_key_type()
        {
            return false;
        }
        match (self, other) {
            (Self::Secret(a), Self::Secret(b)) => {
                a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
            }
            (a, b) if a.kind() == "public" => match (
                a.export_der("spki"),
                b.export_der("spki"),
            ) {
                (Ok(left), Ok(right)) => left == right,
                _ => false,
            },
            (a, b) => match (a.export_der("pkcs8"), b.export_der("pkcs8")) {
                (Ok(left), Ok(right)) => left == right,
                _ => false,
            },
        }
    }

    fn export_der(&self, key_type: &str) -> Result<Vec<u8>, String> {
        match (self, key_type) {
            (Self::RsaPublic(k), "spki") => k
                .to_public_key_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export RSA public key (spki): {e}")),
            (Self::RsaPublic(k), "pkcs1") => k
                .to_pkcs1_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export RSA public key (pkcs1): {e}")),
            (Self::RsaPrivate(k), "pkcs8") => k
                .to_pkcs8_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export RSA private key (pkcs8): {e}")),
            (Self::RsaPrivate(k), "pkcs1") => k
                .to_pkcs1_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export RSA private key (pkcs1): {e}")),
            (Self::EcP256Public(k), "spki") => k
                .to_public_key_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export P-256 public key (spki): {e}")),
            (Self::EcP256Private(k), "pkcs8") => k
                .to_pkcs8_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export P-256 private key (pkcs8): {e}")),
            (Self::EcP256Private(k), "sec1") => k
                .to_sec1_der()
                .map(|doc| doc.to_vec())
                .map_err(|e| format!("failed to export P-256 private key (sec1): {e}")),
            (Self::EcP384Public(k), "spki") => k
                .to_public_key_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export P-384 public key (spki): {e}")),
            (Self::EcP384Private(k), "pkcs8") => k
                .to_pkcs8_der()
                .map(|doc| doc.as_bytes().to_vec())
                .map_err(|e| format!("failed to export P-384 private key (pkcs8): {e}")),
            (Self::EcP384Private(k), "sec1") => k
                .to_sec1_der()
                .map(|doc| doc.to_vec())
                .map_err(|e| format!("failed to export P-384 private key (sec1): {e}")),
            (Self::Ed25519Public(k), "spki") => {
                let mut der = Vec::with_capacity(44);
                der.extend_from_slice(&ED25519_SPKI_PREFIX);
                der.extend_from_slice(k.as_bytes());
                Ok(der)
            }
            (Self::Ed25519Private(k), "pkcs8") => {
                let mut der = Vec::with_capacity(48);
                der.extend_from_slice(&ED25519_PKCS8_PREFIX);
                der.extend_from_slice(k.as_bytes());
                Ok(der)
            }
            (Self::X25519Public(k), "spki") => {
                let mut der = Vec::with_capacity(44);
                der.extend_from_slice(&X25519_SPKI_PREFIX);
                der.extend_from_slice(k.as_bytes());
                Ok(der)
            }
            (Self::X25519Private(k), "pkcs8") => {
                let mut der = Vec::with_capacity(48);
                der.extend_from_slice(&X25519_PKCS8_PREFIX);
                der.extend_from_slice(k.as_bytes());
                Ok(der)
            }
            (Self::Secret(_), _) => Err("secret keys do not use asymmetric export types".into()),
            _ => Err(format!(
                "unsupported export type '{key_type}' for {} {:?} key",
                self.kind(),
                self.asymmetric_key_type().unwrap_or("unknown")
            )),
        }
    }

    pub(crate) fn export(&self, format: &str, key_type: &str) -> Result<ExportedKey, String> {
        if let Self::Secret(bytes) = self {
            if format.is_empty() || format == "buffer" {
                return Ok(ExportedKey::Bytes(bytes.clone()));
            }
            return Err(format!("unsupported secret key export format: '{format}'"));
        }
        let der = self.export_der(key_type)?;
        match format {
            "der" => Ok(ExportedKey::Bytes(der)),
            "pem" => {
                let label = match (self, key_type) {
                    (_, "spki") => "PUBLIC KEY",
                    (Self::RsaPublic(_), "pkcs1") => "RSA PUBLIC KEY",
                    (Self::RsaPrivate(_), "pkcs1") => "RSA PRIVATE KEY",
                    (_, "pkcs8") => "PRIVATE KEY",
                    (_, "sec1") => "EC PRIVATE KEY",
                    _ => unreachable!("export_der validated (key, type)"),
                };
                pem_rfc7468::encode_string(label, LineEnding::LF, &der)
                    .map(ExportedKey::Pem)
                    .map_err(|e| format!("failed to encode PEM: {e}"))
            }
            _ => Err(format!("unsupported key export format: '{format}'")),
        }
    }
}

fn bytes_hex(bytes: &[u8]) -> String {
    let trimmed = bytes
        .iter()
        .position(|&b| b != 0)
        .map_or(&bytes[bytes.len().saturating_sub(1)..], |i| &bytes[i..]);
    let mut out = String::with_capacity(trimmed.len() * 2);
    for b in trimmed {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn parse_spki_der(der: &[u8]) -> Result<StoredKey, String> {
    let spki = SubjectPublicKeyInfoRef::try_from(der)
        .map_err(|e| format!("invalid SPKI public key: {e}"))?;
    match spki.algorithm.oid {
        OID_RSA => rsa::PublicKey::from_public_key_der(der)
            .map(StoredKey::RsaPublic)
            .map_err(|e| format!("invalid RSA SPKI public key: {e}")),
        OID_EC_PUBLIC_KEY => {
            let curve_oid = spki
                .algorithm
                .parameters_oid()
                .map_err(|_| "EC SPKI key missing curve OID".to_string())?;
            match curve_oid {
                OID_P256 => p256::PublicKey::from_public_key_der(der)
                    .map(StoredKey::EcP256Public)
                    .map_err(|e| format!("invalid P-256 public key: {e}")),
                OID_P384 => p384::PublicKey::from_public_key_der(der)
                    .map(StoredKey::EcP384Public)
                    .map_err(|e| format!("invalid P-384 public key: {e}")),
                other => Err(format!("unsupported EC curve OID: {other}")),
            }
        }
        OID_ED25519 => {
            let raw: [u8; 32] = spki
                .subject_public_key
                .raw_bytes()
                .try_into()
                .map_err(|_| "invalid Ed25519 public key length".to_string())?;
            ed25519_dalek::VerifyingKey::from_bytes(&raw)
                .map(StoredKey::Ed25519Public)
                .map_err(|e| format!("invalid Ed25519 public key: {e}"))
        }
        OID_X25519 => {
            let raw: [u8; 32] = spki
                .subject_public_key
                .raw_bytes()
                .try_into()
                .map_err(|_| "invalid X25519 public key length".to_string())?;
            Ok(StoredKey::X25519Public(x25519_dalek::PublicKey::from(raw)))
        }
        other => Err(format!("unsupported public key algorithm OID: {other}")),
    }
}

fn parse_sec1_der(der: &[u8]) -> Result<StoredKey, String> {
    let ec = sec1::EcPrivateKey::try_from(der)
        .map_err(|e| format!("invalid SEC1 EC private key: {e}"))?;
    let curve_oid = ec.parameters.and_then(|p| p.named_curve());
    match (curve_oid, ec.private_key.len()) {
        (Some(OID_P256), _) | (None, 32) => p256::SecretKey::from_sec1_der(der)
            .map(StoredKey::EcP256Private)
            .map_err(|e| format!("invalid P-256 SEC1 private key: {e}")),
        (Some(OID_P384), _) | (None, 48) => p384::SecretKey::from_sec1_der(der)
            .map(StoredKey::EcP384Private)
            .map_err(|e| format!("invalid P-384 SEC1 private key: {e}")),
        (Some(other), _) => Err(format!("unsupported EC curve OID: {other}")),
        (None, len) => Err(format!("unsupported SEC1 EC private key length: {len}")),
    }
}

fn parse_pkcs8_der(der: &[u8]) -> Result<StoredKey, String> {
    let info = PrivateKeyInfoRef::try_from(der)
        .map_err(|e| format!("invalid PKCS#8 private key: {e}"))?;
    match info.algorithm.oid {
        OID_RSA => rsa::PrivateKey::from_pkcs8_der(der)
            .map(StoredKey::RsaPrivate)
            .map_err(|e| format!("invalid RSA PKCS#8 private key: {e}")),
        OID_EC_PUBLIC_KEY => {
            let curve_oid = info.algorithm.parameters_oid().ok().or_else(|| {
                sec1::EcPrivateKey::try_from(info.private_key.as_bytes())
                    .ok()
                    .and_then(|ec| ec.parameters.and_then(|p| p.named_curve()))
            });
            match curve_oid {
                Some(OID_P256) => p256::SecretKey::from_pkcs8_der(der)
                    .map(StoredKey::EcP256Private)
                    .map_err(|e| format!("invalid P-256 private key: {e}")),
                Some(OID_P384) => p384::SecretKey::from_pkcs8_der(der)
                    .map(StoredKey::EcP384Private)
                    .map_err(|e| format!("invalid P-384 private key: {e}")),
                Some(other) => Err(format!("unsupported EC curve OID: {other}")),
                None => parse_sec1_der(info.private_key.as_bytes()),
            }
        }
        OID_ED25519 => {
            let octets = <&OctetStringRef>::from_der(info.private_key.as_bytes())
                .map_err(|e| format!("invalid Ed25519 PKCS#8 inner key: {e}"))?;
            let raw: [u8; 32] = octets
                .as_bytes()
                .try_into()
                .map_err(|_| "invalid Ed25519 private key length".to_string())?;
            Ok(StoredKey::Ed25519Private(ed25519_dalek::SigningKey::from_bytes(
                &raw,
            )))
        }
        OID_X25519 => {
            let octets = <&OctetStringRef>::from_der(info.private_key.as_bytes())
                .map_err(|e| format!("invalid X25519 PKCS#8 inner key: {e}"))?;
            let raw: [u8; 32] = octets
                .as_bytes()
                .try_into()
                .map_err(|_| "invalid X25519 private key length".to_string())?;
            Ok(StoredKey::X25519Private(x25519_dalek::StaticSecret::from(
                raw,
            )))
        }
        other => Err(format!("unsupported private key algorithm OID: {other}")),
    }
}

pub(crate) fn parse_public_key(
    bytes: &[u8],
    format: &str,
    key_type: &str,
) -> Result<StoredKey, String> {
    match format {
        "der" => match key_type {
            "spki" => parse_spki_der(bytes),
            "pkcs1" => rsa::PublicKey::from_pkcs1_der(bytes)
                .map(StoredKey::RsaPublic)
                .map_err(|e| format!("invalid RSA PKCS#1 public key: {e}")),
            _ => Err(format!(
                "unsupported DER public key type: '{key_type}' (expected 'spki' or 'pkcs1')"
            )),
        },
        "" | "pem" => {
            let (label, der) = pem_rfc7468::decode_vec(bytes)
                .map_err(|e| format!("failed to decode PEM key: {e}"))?;
            match label {
                "PUBLIC KEY" => parse_spki_der(&der),
                "RSA PUBLIC KEY" => rsa::PublicKey::from_pkcs1_der(&der)
                    .map(StoredKey::RsaPublic)
                    .map_err(|e| format!("invalid RSA PKCS#1 public key: {e}")),
                "PRIVATE KEY" => parse_pkcs8_der(&der)?.to_public(),
                "RSA PRIVATE KEY" => rsa::PrivateKey::from_pkcs1_der(&der)
                    .map(|k| StoredKey::RsaPublic(k.to_public_key()))
                    .map_err(|e| format!("invalid RSA PKCS#1 private key: {e}")),
                "EC PRIVATE KEY" => parse_sec1_der(&der)?.to_public(),
                "ENCRYPTED PRIVATE KEY" => Err("encrypted private keys are not supported".into()),
                other => Err(format!("unsupported PEM label for public key: '{other}'")),
            }
        }
        _ => Err(format!("unsupported key format: '{format}'")),
    }
}

pub(crate) fn parse_private_key(
    bytes: &[u8],
    format: &str,
    key_type: &str,
) -> Result<StoredKey, String> {
    match format {
        "der" => match key_type {
            "pkcs8" => parse_pkcs8_der(bytes),
            "pkcs1" => rsa::PrivateKey::from_pkcs1_der(bytes)
                .map(StoredKey::RsaPrivate)
                .map_err(|e| format!("invalid RSA PKCS#1 private key: {e}")),
            "sec1" => parse_sec1_der(bytes),
            _ => Err(format!(
                "unsupported DER private key type: '{key_type}' (expected 'pkcs8', 'pkcs1', or 'sec1')"
            )),
        },
        "" | "pem" => {
            let (label, der) = pem_rfc7468::decode_vec(bytes)
                .map_err(|e| format!("failed to decode PEM key: {e}"))?;
            match label {
                "PRIVATE KEY" => parse_pkcs8_der(&der),
                "RSA PRIVATE KEY" => rsa::PrivateKey::from_pkcs1_der(&der)
                    .map(StoredKey::RsaPrivate)
                    .map_err(|e| format!("invalid RSA PKCS#1 private key: {e}")),
                "EC PRIVATE KEY" => parse_sec1_der(&der),
                "ENCRYPTED PRIVATE KEY" => Err("encrypted private keys are not supported".into()),
                other => Err(format!("unsupported PEM label for private key: '{other}'")),
            }
        }
        _ => Err(format!("unsupported key format: '{format}'")),
    }
}

pub(crate) fn generate_keypair(
    key_type: &str,
    named_curve: &str,
    modulus_length: usize,
    public_exponent: u64,
) -> Result<(StoredKey, StoredKey), String> {
    match key_type {
        "rsa" => {
            if !(1024..=16384).contains(&modulus_length) {
                return Err(format!(
                    "RSA modulusLength must be between 1024 and 16384, got {modulus_length}"
                ));
            }
            if public_exponent < 3 || public_exponent.is_multiple_of(2) {
                return Err(format!(
                    "RSA publicExponent must be an odd integer >= 3, got {public_exponent}"
                ));
            }
            let private = rsa::PrivateKey::new_with_exp(
                &mut getrandom::SysRng,
                modulus_length,
                BoxedUint::from(public_exponent),
            )
            .map_err(|e| format!("RSA key generation failed: {e}"))?;
            let public = private.to_public_key();
            Ok((StoredKey::RsaPublic(public), StoredKey::RsaPrivate(private)))
        }
        "ec" => match named_curve {
            "P-256" | "prime256v1" | "secp256r1" => {
                let private = p256::SecretKey::try_generate_from_rng(&mut getrandom::SysRng)
                    .map_err(|e| format!("P-256 key generation failed: {e}"))?;
                let public = private.public_key();
                Ok((
                    StoredKey::EcP256Public(public),
                    StoredKey::EcP256Private(private),
                ))
            }
            "P-384" | "secp384r1" => {
                let private = p384::SecretKey::try_generate_from_rng(&mut getrandom::SysRng)
                    .map_err(|e| format!("P-384 key generation failed: {e}"))?;
                let public = private.public_key();
                Ok((
                    StoredKey::EcP384Public(public),
                    StoredKey::EcP384Private(private),
                ))
            }
            other => Err(format!("unsupported EC curve: '{other}'")),
        },
        "ed25519" => {
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed).map_err(|e| format!("random numbers unavailable: {e}"))?;
            let private = ed25519_dalek::SigningKey::from_bytes(&seed);
            let public = private.verifying_key();
            Ok((
                StoredKey::Ed25519Public(public),
                StoredKey::Ed25519Private(private),
            ))
        }
        "x25519" => {
            let mut secret = [0u8; 32];
            getrandom::fill(&mut secret).map_err(|e| format!("random numbers unavailable: {e}"))?;
            let private = x25519_dalek::StaticSecret::from(secret);
            let public = x25519_dalek::PublicKey::from(&private);
            Ok((
                StoredKey::X25519Public(public),
                StoredKey::X25519Private(private),
            ))
        }
        other => Err(format!("unsupported key type for generateKeyPairSync: '{other}'")),
    }
}
