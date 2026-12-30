//! RSA encryption/decryption (OAEP, PKCS#1 v1.5) and sign/verify (RSA, ECDSA, Ed25519).

use digest::{Digest, FixedOutputReset};
use rsa::traits::{PublicKeyParts, RandomizedDecryptor, RandomizedEncryptor};
use sha2::{Sha256, Sha384, Sha512};
use signature::hazmat::{PrehashSigner, PrehashVerifier};
use signature::{RandomizedSigner, SignatureEncoding, Signer, Verifier};

use super::digest_compat::{DigestAlg, Md5Compat, Sha1Compat, hash_once};
use super::keys::StoredKey;

pub(crate) const RSA_PKCS1_PADDING: i64 = 1;
pub(crate) const RSA_PKCS1_OAEP_PADDING: i64 = 4;
pub(crate) const RSA_PKCS1_PSS_PADDING: i64 = 6;
pub(crate) const RSA_PSS_SALTLEN_DIGEST: i64 = -1;
pub(crate) const RSA_PSS_SALTLEN_MAX_SIGN: i64 = -2;

fn oaep_encrypt_with<D>(
    pub_key: &rsa::PublicKey,
    data: &[u8],
    label: &[u8],
) -> Result<Vec<u8>, String>
where
    D: Digest + FixedOutputReset,
{
    let enc = if label.is_empty() {
        rsa::oaep::EncryptingKey::<D>::new(pub_key.clone())
    } else {
        rsa::oaep::EncryptingKey::<D>::new_with_label(pub_key.clone(), label)
    };
    enc.encrypt_with_rng(&mut getrandom::SysRng, data)
        .map_err(|e| format!("publicEncrypt failed: {e}"))
}

fn oaep_decrypt_with<D>(
    priv_key: &rsa::PrivateKey,
    data: &[u8],
    label: &[u8],
) -> Result<Vec<u8>, String>
where
    D: Digest + FixedOutputReset,
{
    let dec = if label.is_empty() {
        rsa::oaep::DecryptingKey::<D>::new(priv_key.clone())
    } else {
        rsa::oaep::DecryptingKey::<D>::new_with_label(priv_key.clone(), label)
    };
    dec.decrypt_with_rng(&mut getrandom::SysRng, data)
        .map_err(|e| format!("privateDecrypt failed: {e}"))
}

pub(crate) fn public_encrypt(
    key: &StoredKey,
    data: &[u8],
    padding: i64,
    oaep_hash: &str,
    oaep_label: &[u8],
) -> Result<Vec<u8>, String> {
    let pub_key = match key {
        StoredKey::RsaPublic(k) => k.clone(),
        StoredKey::RsaPrivate(k) => k.to_public_key(),
        _ => return Err("publicEncrypt requires an RSA key".into()),
    };
    match padding {
        RSA_PKCS1_OAEP_PADDING => {
            let alg = if oaep_hash.is_empty() {
                DigestAlg::Sha1
            } else {
                DigestAlg::parse(oaep_hash)
                    .ok_or_else(|| format!("unsupported oaepHash: '{oaep_hash}'"))?
            };
            match alg {
                DigestAlg::Sha1 => oaep_encrypt_with::<Sha1Compat>(&pub_key, data, oaep_label),
                DigestAlg::Sha256 => oaep_encrypt_with::<Sha256>(&pub_key, data, oaep_label),
                DigestAlg::Sha384 => oaep_encrypt_with::<Sha384>(&pub_key, data, oaep_label),
                DigestAlg::Sha512 => oaep_encrypt_with::<Sha512>(&pub_key, data, oaep_label),
                DigestAlg::Md5 => Err("unsupported oaepHash: 'md5'".into()),
            }
        }
        RSA_PKCS1_PADDING => rsa::pkcs1v15::EncryptingKey::new(pub_key)
            .encrypt_with_rng(&mut getrandom::SysRng, data)
            .map_err(|e| format!("publicEncrypt (PKCS1) failed: {e}")),
        other => Err(format!("unsupported RSA encryption padding: {other}")),
    }
}

pub(crate) fn private_decrypt(
    key: &StoredKey,
    data: &[u8],
    padding: i64,
    oaep_hash: &str,
    oaep_label: &[u8],
) -> Result<Vec<u8>, String> {
    let StoredKey::RsaPrivate(priv_key) = key else {
        return Err("privateDecrypt requires an RSA private key".into());
    };
    match padding {
        RSA_PKCS1_OAEP_PADDING => {
            let alg = if oaep_hash.is_empty() {
                DigestAlg::Sha1
            } else {
                DigestAlg::parse(oaep_hash)
                    .ok_or_else(|| format!("unsupported oaepHash: '{oaep_hash}'"))?
            };
            match alg {
                DigestAlg::Sha1 => oaep_decrypt_with::<Sha1Compat>(priv_key, data, oaep_label),
                DigestAlg::Sha256 => oaep_decrypt_with::<Sha256>(priv_key, data, oaep_label),
                DigestAlg::Sha384 => oaep_decrypt_with::<Sha384>(priv_key, data, oaep_label),
                DigestAlg::Sha512 => oaep_decrypt_with::<Sha512>(priv_key, data, oaep_label),
                DigestAlg::Md5 => Err("unsupported oaepHash: 'md5'".into()),
            }
        }
        RSA_PKCS1_PADDING => {
            let dec = rsa::pkcs1v15::DecryptingKey::new(priv_key.clone());
            // rsa 0.10 uses implicit rejection for malformed padding; wrong-length ciphertext still errors.
            dec.decrypt_with_rng(&mut getrandom::SysRng, data)
                .map_err(|e| format!("privateDecrypt (PKCS1) failed: {e}"))
        }
        other => Err(format!("unsupported RSA decryption padding: {other}")),
    }
}

fn parse_sig_digest(algorithm: &str) -> Result<DigestAlg, String> {
    if algorithm.is_empty() {
        return Ok(DigestAlg::Sha256);
    }
    let lower = algorithm.to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("rsa-")
        .or_else(|| lower.strip_prefix("ecdsa-with-"))
        .unwrap_or(&lower);
    DigestAlg::parse(stripped)
        .ok_or_else(|| format!("unsupported signing digest algorithm: '{algorithm}'"))
}

fn rsa_pkcs1_sign<D>(priv_key: &rsa::PrivateKey, data: &[u8]) -> Result<Vec<u8>, String>
where
    D: Digest + const_oid::AssociatedOid,
{
    let signer = rsa::pkcs1v15::SigningKey::<D>::new(priv_key.clone());
    signer
        .try_sign_with_rng(&mut getrandom::SysRng, data)
        .map(|sig| sig.to_vec())
        .map_err(|e| format!("RSA PKCS1 sign failed: {e}"))
}

fn rsa_pkcs1_verify<D>(pub_key: &rsa::PublicKey, data: &[u8], signature: &[u8]) -> bool
where
    D: Digest + const_oid::AssociatedOid,
{
    let Ok(sig) = rsa::pkcs1v15::Signature::try_from(signature) else {
        return false;
    };
    rsa::pkcs1v15::VerifyingKey::<D>::new(pub_key.clone())
        .verify(data, &sig)
        .is_ok()
}

fn resolve_pss_sign_salt_len(
    priv_key: &rsa::PrivateKey,
    hash_len: usize,
    salt_length: i64,
) -> Result<usize, String> {
    match salt_length {
        RSA_PSS_SALTLEN_DIGEST => Ok(hash_len),
        RSA_PSS_SALTLEN_MAX_SIGN => {
            let mod_bits = priv_key.n().bit_width_vartime() as usize;
            let em_len = mod_bits.saturating_sub(1).div_ceil(8);
            em_len
                .checked_sub(hash_len + 2)
                .ok_or_else(|| "RSA key is too small for PSS with this digest".into())
        }
        n if n >= 0 => Ok(n as usize),
        other => Err(format!("invalid PSS saltLength: {other}")),
    }
}

fn rsa_pss_sign<D>(
    priv_key: &rsa::PrivateKey,
    data: &[u8],
    salt_length: i64,
) -> Result<Vec<u8>, String>
where
    D: Digest + FixedOutputReset,
{
    let salt_len = resolve_pss_sign_salt_len(priv_key, <D as Digest>::output_size(), salt_length)?;
    let signer = rsa::pss::SigningKey::<D>::new_with_salt_len(priv_key.clone(), salt_len);
    signer
        .try_sign_with_rng(&mut getrandom::SysRng, data)
        .map(|sig| sig.to_vec())
        .map_err(|e| format!("RSA PSS sign failed: {e}"))
}

fn rsa_pss_verify<D>(
    pub_key: &rsa::PublicKey,
    data: &[u8],
    signature: &[u8],
    salt_length: i64,
) -> Result<bool, String>
where
    D: Digest + FixedOutputReset,
{
    let Ok(sig) = rsa::pss::Signature::try_from(signature) else {
        return Ok(false);
    };
    let verifier = match salt_length {
        RSA_PSS_SALTLEN_DIGEST => rsa::pss::VerifyingKey::<D>::new(pub_key.clone()),
        RSA_PSS_SALTLEN_MAX_SIGN => {
            rsa::pss::VerifyingKey::<D>::new_with_auto_salt_len(pub_key.clone())
        }
        n if n >= 0 => rsa::pss::VerifyingKey::<D>::new_with_salt_len(pub_key.clone(), n as usize),
        other => return Err(format!("invalid PSS saltLength: {other}")),
    };
    Ok(verifier.verify(data, &sig).is_ok())
}

fn check_dsa_encoding(encoding: &str) -> Result<&str, String> {
    match encoding {
        "" | "der" => Ok("der"),
        "ieee-p1363" => Ok("ieee-p1363"),
        other => Err(format!("unsupported dsaEncoding: '{other}'")),
    }
}

pub(crate) fn sign_bytes(
    algorithm: &str,
    data: &[u8],
    key: &StoredKey,
    padding: i64,
    salt_length: i64,
    dsa_encoding: &str,
) -> Result<Vec<u8>, String> {
    match key {
        StoredKey::Ed25519Private(signing_key) => {
            if !algorithm.is_empty() {
                return Err(format!(
                    "Ed25519 does not accept a digest algorithm, got '{algorithm}'"
                ));
            }
            Ok(signing_key.sign(data).to_bytes().to_vec())
        }
        StoredKey::RsaPrivate(priv_key) => {
            let alg = parse_sig_digest(algorithm)?;
            match padding {
                RSA_PKCS1_PADDING => match alg {
                    DigestAlg::Sha1 => rsa_pkcs1_sign::<Sha1Compat>(priv_key, data),
                    DigestAlg::Sha256 => rsa_pkcs1_sign::<Sha256>(priv_key, data),
                    DigestAlg::Sha384 => rsa_pkcs1_sign::<Sha384>(priv_key, data),
                    DigestAlg::Sha512 => rsa_pkcs1_sign::<Sha512>(priv_key, data),
                    DigestAlg::Md5 => rsa_pkcs1_sign::<Md5Compat>(priv_key, data),
                },
                RSA_PKCS1_PSS_PADDING => match alg {
                    DigestAlg::Sha1 => rsa_pss_sign::<Sha1Compat>(priv_key, data, salt_length),
                    DigestAlg::Sha256 => rsa_pss_sign::<Sha256>(priv_key, data, salt_length),
                    DigestAlg::Sha384 => rsa_pss_sign::<Sha384>(priv_key, data, salt_length),
                    DigestAlg::Sha512 => rsa_pss_sign::<Sha512>(priv_key, data, salt_length),
                    DigestAlg::Md5 => Err("RSA-PSS does not support digest 'md5'".into()),
                },
                other => Err(format!("unsupported RSA signing padding: {other}")),
            }
        }
        StoredKey::EcP256Private(secret_key) => {
            let alg = parse_sig_digest(algorithm)?;
            if alg == DigestAlg::Md5 {
                return Err("ECDSA does not support digest 'md5'".into());
            }
            let enc = check_dsa_encoding(dsa_encoding)?;
            let digest = hash_once(alg, data);
            let signer = p256::ecdsa::SigningKey::from(secret_key);
            let sig: p256::ecdsa::Signature = signer
                .sign_prehash(&digest)
                .map_err(|e| format!("ECDSA P-256 sign failed: {e}"))?;
            Ok(if enc == "ieee-p1363" {
                sig.to_bytes().to_vec()
            } else {
                sig.to_der().as_bytes().to_vec()
            })
        }
        StoredKey::EcP384Private(secret_key) => {
            let alg = parse_sig_digest(algorithm)?;
            if alg == DigestAlg::Md5 {
                return Err("ECDSA does not support digest 'md5'".into());
            }
            let enc = check_dsa_encoding(dsa_encoding)?;
            let digest = hash_once(alg, data);
            let signer = p384::ecdsa::SigningKey::from(secret_key);
            let sig: p384::ecdsa::Signature = signer
                .sign_prehash(&digest)
                .map_err(|e| format!("ECDSA P-384 sign failed: {e}"))?;
            Ok(if enc == "ieee-p1363" {
                sig.to_bytes().to_vec()
            } else {
                sig.to_der().as_bytes().to_vec()
            })
        }
        StoredKey::X25519Private(_) | StoredKey::X25519Public(_) | StoredKey::Secret(_) => {
            Err("operation not supported for this keytype".into())
        }
        _ => Err("sign requires a private key".into()),
    }
}

pub(crate) fn verify_bytes(
    algorithm: &str,
    data: &[u8],
    key: &StoredKey,
    signature: &[u8],
    padding: i64,
    salt_length: i64,
    dsa_encoding: &str,
) -> Result<bool, String> {
    let pub_key = key.to_public()?;
    match pub_key {
        StoredKey::Ed25519Public(verifying_key) => {
            if !algorithm.is_empty() {
                return Err(format!(
                    "Ed25519 does not accept a digest algorithm, got '{algorithm}'"
                ));
            }
            let Ok(sig) = ed25519_dalek::Signature::from_slice(signature) else {
                return Ok(false);
            };
            Ok(verifying_key.verify(data, &sig).is_ok())
        }
        StoredKey::RsaPublic(rsa_pub) => {
            let alg = parse_sig_digest(algorithm)?;
            match padding {
                RSA_PKCS1_PADDING => Ok(match alg {
                    DigestAlg::Sha1 => rsa_pkcs1_verify::<Sha1Compat>(&rsa_pub, data, signature),
                    DigestAlg::Sha256 => rsa_pkcs1_verify::<Sha256>(&rsa_pub, data, signature),
                    DigestAlg::Sha384 => rsa_pkcs1_verify::<Sha384>(&rsa_pub, data, signature),
                    DigestAlg::Sha512 => rsa_pkcs1_verify::<Sha512>(&rsa_pub, data, signature),
                    DigestAlg::Md5 => rsa_pkcs1_verify::<Md5Compat>(&rsa_pub, data, signature),
                }),
                RSA_PKCS1_PSS_PADDING => match alg {
                    DigestAlg::Sha1 => {
                        rsa_pss_verify::<Sha1Compat>(&rsa_pub, data, signature, salt_length)
                    }
                    DigestAlg::Sha256 => {
                        rsa_pss_verify::<Sha256>(&rsa_pub, data, signature, salt_length)
                    }
                    DigestAlg::Sha384 => {
                        rsa_pss_verify::<Sha384>(&rsa_pub, data, signature, salt_length)
                    }
                    DigestAlg::Sha512 => {
                        rsa_pss_verify::<Sha512>(&rsa_pub, data, signature, salt_length)
                    }
                    DigestAlg::Md5 => Err("RSA-PSS does not support digest 'md5'".into()),
                },
                other => Err(format!("unsupported RSA verify padding: {other}")),
            }
        }
        StoredKey::EcP256Public(ec_pub) => {
            let alg = parse_sig_digest(algorithm)?;
            if alg == DigestAlg::Md5 {
                return Err("ECDSA does not support digest 'md5'".into());
            }
            let enc = check_dsa_encoding(dsa_encoding)?;
            let sig = if enc == "ieee-p1363" {
                match p256::ecdsa::Signature::from_slice(signature) {
                    Ok(s) => s,
                    Err(_) => return Ok(false),
                }
            } else {
                match p256::ecdsa::Signature::from_der(signature) {
                    Ok(s) => s,
                    Err(_) => return Ok(false),
                }
            };
            let digest = hash_once(alg, data);
            let verifier = p256::ecdsa::VerifyingKey::from(&ec_pub);
            Ok(verifier.verify_prehash(&digest, &sig).is_ok())
        }
        StoredKey::EcP384Public(ec_pub) => {
            let alg = parse_sig_digest(algorithm)?;
            if alg == DigestAlg::Md5 {
                return Err("ECDSA does not support digest 'md5'".into());
            }
            let enc = check_dsa_encoding(dsa_encoding)?;
            let sig = if enc == "ieee-p1363" {
                match p384::ecdsa::Signature::from_slice(signature) {
                    Ok(s) => s,
                    Err(_) => return Ok(false),
                }
            } else {
                match p384::ecdsa::Signature::from_der(signature) {
                    Ok(s) => s,
                    Err(_) => return Ok(false),
                }
            };
            let digest = hash_once(alg, data);
            let verifier = p384::ecdsa::VerifyingKey::from(&ec_pub);
            Ok(verifier.verify_prehash(&digest, &sig).is_ok())
        }
        _ => Err("operation not supported for this keytype".into()),
    }
}
