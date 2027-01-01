//! Digest 0.11 adapters for SHA-1 and MD5, unified hashing/HMAC helpers, and RFC 5869 HKDF.
//!
//! `rustls-rustcrypto` brings in `digest 0.11` / `sha2 0.11` / `hmac 0.13` / `rsa 0.10`, while
//! `oxc_transformer` and `websocket.rs` already use `sha1 0.10` / `md-5 0.10`. Wrapping those two
//! hashers in tiny `digest 0.11` adapters avoids compiling duplicate `sha1`/`md-5` crates.

use const_oid::{AssociatedOid, ObjectIdentifier};
use digest::block_api::BlockSizeUser;
use digest::consts::{U16, U20, U64};
use digest::{
    Digest, FixedOutput, FixedOutputReset, HashMarker, Output, OutputSizeUser, Reset, Update,
};
use hmac::{Hmac, KeyInit, Mac, SimpleHmac};
use sha2::{Sha256, Sha384, Sha512};

/// `digest 0.11` wrapper around `sha1 0.10::Sha1`.
#[derive(Clone, Default)]
pub(crate) struct Sha1Compat(sha1::Sha1);

impl OutputSizeUser for Sha1Compat {
    type OutputSize = U20;
}

impl BlockSizeUser for Sha1Compat {
    type BlockSize = U64;
}

impl HashMarker for Sha1Compat {}

impl Update for Sha1Compat {
    fn update(&mut self, data: &[u8]) {
        <sha1::Sha1 as sha1::Digest>::update(&mut self.0, data);
    }
}

impl FixedOutput for Sha1Compat {
    fn finalize_into(self, out: &mut Output<Self>) {
        let digest = <sha1::Sha1 as sha1::Digest>::finalize(self.0);
        out.copy_from_slice(&digest);
    }
}

impl Reset for Sha1Compat {
    fn reset(&mut self) {
        <sha1::Sha1 as sha1::Digest>::reset(&mut self.0);
    }
}

impl FixedOutputReset for Sha1Compat {
    fn finalize_into_reset(&mut self, out: &mut Output<Self>) {
        let digest = <sha1::Sha1 as sha1::Digest>::finalize_reset(&mut self.0);
        out.copy_from_slice(&digest);
    }
}

impl AssociatedOid for Sha1Compat {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.14.3.2.26");
}

/// `digest 0.11` wrapper around `md-5 0.10::Md5`.
#[derive(Clone, Default)]
pub(crate) struct Md5Compat(md5::Md5);

impl OutputSizeUser for Md5Compat {
    type OutputSize = U16;
}

impl BlockSizeUser for Md5Compat {
    type BlockSize = U64;
}

impl HashMarker for Md5Compat {}

impl Update for Md5Compat {
    fn update(&mut self, data: &[u8]) {
        <md5::Md5 as md5::Digest>::update(&mut self.0, data);
    }
}

impl FixedOutput for Md5Compat {
    fn finalize_into(self, out: &mut Output<Self>) {
        let digest = <md5::Md5 as md5::Digest>::finalize(self.0);
        out.copy_from_slice(&digest);
    }
}

impl Reset for Md5Compat {
    fn reset(&mut self) {
        <md5::Md5 as md5::Digest>::reset(&mut self.0);
    }
}

impl FixedOutputReset for Md5Compat {
    fn finalize_into_reset(&mut self, out: &mut Output<Self>) {
        let digest = <md5::Md5 as md5::Digest>::finalize_reset(&mut self.0);
        out.copy_from_slice(&digest);
    }
}

impl AssociatedOid for Md5Compat {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.2.5");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DigestAlg {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
    Md5,
}

impl DigestAlg {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "sha1" | "sha-1" => Some(Self::Sha1),
            "sha256" | "sha-256" => Some(Self::Sha256),
            "sha384" | "sha-384" => Some(Self::Sha384),
            "sha512" | "sha-512" => Some(Self::Sha512),
            "md5" => Some(Self::Md5),
            _ => None,
        }
    }

    pub(crate) fn output_len(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }
}

pub(crate) enum Hasher {
    Sha1(Sha1Compat),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
    Md5(Md5Compat),
}

impl Hasher {
    pub(crate) fn new(name: &str) -> Option<Self> {
        Some(match DigestAlg::parse(name)? {
            DigestAlg::Sha1 => Self::Sha1(Sha1Compat::new()),
            DigestAlg::Sha256 => Self::Sha256(Sha256::new()),
            DigestAlg::Sha384 => Self::Sha384(Sha384::new()),
            DigestAlg::Sha512 => Self::Sha512(Sha512::new()),
            DigestAlg::Md5 => Self::Md5(Md5Compat::new()),
        })
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(hasher) => Update::update(hasher, data),
            Self::Sha256(hasher) => Digest::update(hasher, data),
            Self::Sha384(hasher) => Digest::update(hasher, data),
            Self::Sha512(hasher) => Digest::update(hasher, data),
            Self::Md5(hasher) => Update::update(hasher, data),
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        match self {
            Self::Sha1(hasher) => FixedOutput::finalize_fixed(hasher).to_vec(),
            Self::Sha256(hasher) => Digest::finalize(hasher).to_vec(),
            Self::Sha384(hasher) => Digest::finalize(hasher).to_vec(),
            Self::Sha512(hasher) => Digest::finalize(hasher).to_vec(),
            Self::Md5(hasher) => FixedOutput::finalize_fixed(hasher).to_vec(),
        }
    }

    pub(crate) fn clone_state(&self) -> Self {
        match self {
            Self::Sha1(hasher) => Self::Sha1(hasher.clone()),
            Self::Sha256(hasher) => Self::Sha256(hasher.clone()),
            Self::Sha384(hasher) => Self::Sha384(hasher.clone()),
            Self::Sha512(hasher) => Self::Sha512(hasher.clone()),
            Self::Md5(hasher) => Self::Md5(hasher.clone()),
        }
    }
}

pub(crate) fn hash_once(alg: DigestAlg, data: &[u8]) -> Vec<u8> {
    match alg {
        DigestAlg::Sha1 => <Sha1Compat as Digest>::digest(data).to_vec(),
        DigestAlg::Sha256 => <Sha256 as Digest>::digest(data).to_vec(),
        DigestAlg::Sha384 => <Sha384 as Digest>::digest(data).to_vec(),
        DigestAlg::Sha512 => <Sha512 as Digest>::digest(data).to_vec(),
        DigestAlg::Md5 => <Md5Compat as Digest>::digest(data).to_vec(),
    }
}

pub(crate) enum Macer {
    Sha1(SimpleHmac<Sha1Compat>),
    Sha256(Hmac<Sha256>),
    Sha384(Hmac<Sha384>),
    Sha512(Hmac<Sha512>),
    Md5(SimpleHmac<Md5Compat>),
}

impl Macer {
    pub(crate) fn new(name: &str, key: &[u8]) -> Option<Self> {
        Some(match DigestAlg::parse(name)? {
            DigestAlg::Sha1 => Self::Sha1(SimpleHmac::new_from_slice(key).ok()?),
            DigestAlg::Sha256 => Self::Sha256(Hmac::new_from_slice(key).ok()?),
            DigestAlg::Sha384 => Self::Sha384(Hmac::new_from_slice(key).ok()?),
            DigestAlg::Sha512 => Self::Sha512(Hmac::new_from_slice(key).ok()?),
            DigestAlg::Md5 => Self::Md5(SimpleHmac::new_from_slice(key).ok()?),
        })
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(mac) => Mac::update(mac, data),
            Self::Sha256(mac) => Mac::update(mac, data),
            Self::Sha384(mac) => Mac::update(mac, data),
            Self::Sha512(mac) => Mac::update(mac, data),
            Self::Md5(mac) => Mac::update(mac, data),
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        match self {
            Self::Sha1(mac) => mac.finalize().into_bytes().to_vec(),
            Self::Sha256(mac) => mac.finalize().into_bytes().to_vec(),
            Self::Sha384(mac) => mac.finalize().into_bytes().to_vec(),
            Self::Sha512(mac) => mac.finalize().into_bytes().to_vec(),
            Self::Md5(mac) => mac.finalize().into_bytes().to_vec(),
        }
    }
}

pub(crate) fn hmac_once(alg: DigestAlg, key: &[u8], data: &[u8]) -> Vec<u8> {
    match alg {
        DigestAlg::Sha1 => {
            let mut mac =
                SimpleHmac::<Sha1Compat>::new_from_slice(key).expect("HMAC accepts any key");
            Mac::update(&mut mac, data);
            mac.finalize().into_bytes().to_vec()
        }
        DigestAlg::Sha256 => {
            let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key");
            Mac::update(&mut mac, data);
            mac.finalize().into_bytes().to_vec()
        }
        DigestAlg::Sha384 => {
            let mut mac = Hmac::<Sha384>::new_from_slice(key).expect("HMAC accepts any key");
            Mac::update(&mut mac, data);
            mac.finalize().into_bytes().to_vec()
        }
        DigestAlg::Sha512 => {
            let mut mac = Hmac::<Sha512>::new_from_slice(key).expect("HMAC accepts any key");
            Mac::update(&mut mac, data);
            mac.finalize().into_bytes().to_vec()
        }
        DigestAlg::Md5 => {
            let mut mac =
                SimpleHmac::<Md5Compat>::new_from_slice(key).expect("HMAC accepts any key");
            Mac::update(&mut mac, data);
            mac.finalize().into_bytes().to_vec()
        }
    }
}

pub(crate) enum HkdfError {
    InvalidDigest(String),
    InvalidKeyLen,
    DeriveFailed,
}

/// RFC 5869 HKDF (Extract-then-Expand) matching Node 24's validation rules.
pub(crate) fn hkdf_derive(
    digest: &str,
    ikm: &[u8],
    salt: &[u8],
    info: &[u8],
    keylen: usize,
) -> Result<Vec<u8>, HkdfError> {
    let alg =
        DigestAlg::parse(digest).ok_or_else(|| HkdfError::InvalidDigest(digest.to_string()))?;
    if keylen == 0 {
        return Err(HkdfError::DeriveFailed);
    }
    let hash_len = alg.output_len();
    if keylen > 255 * hash_len {
        return Err(HkdfError::InvalidKeyLen);
    }

    // RFC 5869 §2.2: if salt is not provided (empty), it is set to a string of HashLen zeros.
    let zero_salt = vec![0u8; hash_len];
    let salt_key = if salt.is_empty() {
        &zero_salt[..]
    } else {
        salt
    };
    let prk = hmac_once(alg, salt_key, ikm);

    // RFC 5869 §2.3: Expand.
    let blocks = keylen.div_ceil(hash_len);
    let mut okm = Vec::with_capacity(blocks * hash_len);
    let mut prev: Vec<u8> = Vec::new();
    for counter in 1..=blocks {
        let mut msg = Vec::with_capacity(prev.len() + info.len() + 1);
        msg.extend_from_slice(&prev);
        msg.extend_from_slice(info);
        msg.push(counter as u8);
        prev = hmac_once(alg, &prk, &msg);
        okm.extend_from_slice(&prev);
    }
    okm.truncate(keylen);
    Ok(okm)
}
