//! crypto: hashes, HMAC, HKDF, random numbers, uuid, AES-256-GCM, AES-CBC (128/192/256),
//! KeyObject / key generation, RSA encryption, sign/verify (RSA, ECDSA, Ed25519), and the Web Crypto
//! layer on top (`crypto.subtle`: digest and HMAC, in runtime/js/crypto.js; see runtime/docs/webcrypto.md).

mod asymmetric;
mod cbc;
mod digest_compat;
mod keys;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, Nonce};

use tachyon::engine::api::core::{
    CallableRef, FromJs, Js, JsString, NativeErrorKind, PropertyKey, RuntimeError, Scope, Value,
};

use crate::driver::Driver;
use crate::modules::bytes;
use crate::modules::throw;

use cbc::{CbcInitError, CbcState};
use digest_compat::{Hasher, HkdfError, Macer, hkdf_derive};
use keys::{ExportedKey, StoredKey, generate_keypair, parse_private_key, parse_public_key};

const PRELUDE: &str = include_str!("../../../js/crypto.js");

fn unknown(scope: &mut Scope<'_>, message: &str) -> RuntimeError {
    super::throw(scope, message)
}

fn coded_error(
    scope: &mut Scope<'_>,
    kind: Option<NativeErrorKind>,
    code: Option<&str>,
    message: &str,
) -> RuntimeError {
    let err = match kind {
        Some(kind) => match scope.new_native_error(kind, message) {
            Ok(val) => val,
            Err(e) => return e,
        },
        None => {
            let global = match scope.global_object() {
                Ok(g) => g,
                Err(e) => return e,
            };
            let key = PropertyKey::from_js_string(JsString::try_from_utf8("Error").expect("Error key"));
            let ctor_val = match scope.get_property(&global, &key) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ctor: CallableRef = match FromJs::from_js(scope, ctor_val) {
                Ok(c) => c,
                Err(_) => return super::throw(scope, message),
            };
            let msg_val = match js_string(message) {
                Ok(v) => v,
                Err(e) => return e,
            };
            match scope.construct(&ctor, &[msg_val]) {
                Ok(val) => val,
                Err(e) => return e,
            }
        }
    };
    if let (Some(code), Value::Object(obj)) = (code, &err)
        && let Ok(code_str) = JsString::try_from_utf8(code)
    {
        let key = PropertyKey::from_js_string(JsString::try_from_utf8("code").expect("code key"));
        let _ = scope.set_property(obj, &key, Value::String(code_str));
    }
    RuntimeError::Exception(err)
}

fn arg_string(value: Value) -> String {
    match value {
        Value::String(text) => text.to_utf8_lossy(),
        _ => String::new(),
    }
}

fn arg_i64(value: Value) -> i64 {
    match value {
        Value::Int(n) => i64::from(n),
        Value::Float(n) => n as i64,
        _ => 0,
    }
}

fn arg_u64(value: Value) -> u64 {
    match value {
        Value::Int(n) => n.max(0) as u64,
        Value::Float(n) => n.max(0.0) as u64,
        _ => 0,
    }
}

fn arg_bool(value: Value) -> bool {
    matches!(value, Value::Bool(true))
}

fn js_string(text: &str) -> Result<Value, RuntimeError> {
    JsString::try_from_utf8(text)
        .map(Value::String)
        .map_err(|_| RuntimeError::Invariant("string cannot be converted to JsString"))
}

#[derive(Default)]
struct State {
    next: u64,
    hashes: HashMap<u64, Hasher>,
    macs: HashMap<u64, Macer>,
    cbcs: HashMap<u64, CbcState>,
    keys: HashMap<u64, StoredKey>,
}

impl State {
    fn take(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let state = Rc::new(RefCell::new(State::default()));
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hash_new",
                1,
                move |_scope: &mut Scope<'_>, algorithm: String| {
                    let Some(hasher) = Hasher::new(&algorithm) else {
                        return Ok(0.0);
                    };
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.hashes.insert(id, hasher);
                    Ok(id as f64)
                },
            )
            .map_err(|error| format!("__hash_new: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hash_update",
                2,
                move |scope: &mut Scope<'_>, id: f64, data: Value| {
                    let mut state = state.borrow_mut();
                    let Some(hasher) = state.hashes.get_mut(&(id as u64)) else {
                        return Err(unknown(scope, "hash is gone"));
                    };
                    bytes::with_bytes(scope, &data, |bytes| hasher.update(bytes))?;
                    Ok(true)
                },
            )
            .map_err(|error| format!("__hash_update: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hash_digest",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let mut state = state.borrow_mut();
                    let Some(hasher) = state.hashes.remove(&(id as u64)) else {
                        return Err(unknown(scope, "hash is gone"));
                    };
                    let digest = hasher.finish();
                    bytes::give(scope, &digest)
                },
            )
            .map_err(|error| format!("__hash_digest: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hash_copy",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let mut state = state.borrow_mut();
                    let Some(hasher) = state.hashes.get(&(id as u64)) else {
                        return Err(unknown(scope, "hash is gone"));
                    };
                    let copy = hasher.clone_state();
                    let new_id = state.take();
                    state.hashes.insert(new_id, copy);
                    Ok(new_id as f64)
                },
            )
            .map_err(|error| format!("__hash_copy: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__hash_once",
                2,
                move |scope: &mut Scope<'_>, algorithm: String, data: Value| {
                    let Some(mut hasher) = Hasher::new(&algorithm) else {
                        return Err(unknown(
                            scope,
                            &format!("Digest method not supported: {algorithm}"),
                        ));
                    };
                    bytes::with_bytes(scope, &data, |bytes| hasher.update(bytes))?;
                    let digest = hasher.finish();
                    bytes::give(scope, &digest)
                },
            )
            .map_err(|error| format!("__hash_once: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hmac_new",
                2,
                move |scope: &mut Scope<'_>, algorithm: String, key: Value| {
                    let key = bytes::take(scope, &key)?;
                    let Some(mac) = Macer::new(&algorithm, &key) else {
                        return Ok(0.0);
                    };
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.macs.insert(id, mac);
                    Ok(id as f64)
                },
            )
            .map_err(|error| format!("__hmac_new: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hmac_update",
                2,
                move |scope: &mut Scope<'_>, id: f64, data: Value| {
                    let mut state = state.borrow_mut();
                    let Some(mac) = state.macs.get_mut(&(id as u64)) else {
                        return Err(unknown(scope, "hmac is gone"));
                    };
                    bytes::with_bytes(scope, &data, |bytes| mac.update(bytes))?;
                    Ok(true)
                },
            )
            .map_err(|error| format!("__hmac_update: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__hmac_digest",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let mut state = state.borrow_mut();
                    let Some(mac) = state.macs.remove(&(id as u64)) else {
                        return Err(unknown(scope, "hmac is gone"));
                    };
                    let digest = mac.finish();
                    bytes::give(scope, &digest)
                },
            )
            .map_err(|error| format!("__hmac_digest: {error}"))?;
    }

    driver
        .context()
        .define_function(
            &global,
            "__crypto_hkdf",
            5,
            move |scope: &mut Scope<'_>| {
                let digest = arg_string(scope.arg(0));
                let ikm_val = scope.arg(1);
                let ikm = bytes::take(scope, &ikm_val)?;
                let salt_val = scope.arg(2);
                let salt = bytes::take(scope, &salt_val)?;
                let info_val = scope.arg(3);
                let info = bytes::take(scope, &info_val)?;
                let keylen = arg_u64(scope.arg(4)) as usize;
                match hkdf_derive(&digest, &ikm, &salt, &info, keylen) {
                    Ok(out) => bytes::give(scope, &out),
                    Err(HkdfError::InvalidDigest(name)) => Err(coded_error(
                        scope,
                        Some(NativeErrorKind::Type),
                        Some("ERR_CRYPTO_INVALID_DIGEST"),
                        &format!("Invalid digest: {name}"),
                    )),
                    Err(HkdfError::InvalidKeyLen) => Err(coded_error(
                        scope,
                        Some(NativeErrorKind::Range),
                        Some("ERR_CRYPTO_INVALID_KEYLEN"),
                        "Invalid key length",
                    )),
                    Err(HkdfError::DeriveFailed) => Err(coded_error(
                        scope,
                        None,
                        None,
                        "Deriving bits failed",
                    )),
                }
            },
        )
        .map_err(|error| format!("__crypto_hkdf: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__random_bytes",
            1,
            move |scope: &mut Scope<'_>, length: f64| {
                let length = length.max(0.0) as usize;
                let mut bytes = vec![0u8; length];
                if let Err(error) = getrandom::fill(&mut bytes) {
                    return Err(unknown(
                        scope,
                        &format!("random numbers unavailable: {error}"),
                    ));
                }
                bytes::give(scope, &bytes)
            },
        )
        .map_err(|error| format!("__random_bytes: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__random_int",
            2,
            move |scope: &mut Scope<'_>, low: f64, high: f64| {
                let (low, high) = (low as i64, high as i64);
                let span = (high as i128 - low as i128) as u128;
                if span == 0 {
                    return Ok(Value::Float(low as f64));
                }
                // Rejection sampling, discard the bias on these numbers just like Node
                let limit = u128::MAX - (u128::MAX % span);
                for _ in 0..64 {
                    let mut bytes = [0u8; 16];
                    if let Err(error) = getrandom::fill(&mut bytes) {
                        return Err(unknown(
                            scope,
                            &format!("random numbers unavailable: {error}"),
                        ));
                    }
                    let sample = u128::from_le_bytes(bytes);
                    if sample < limit {
                        return Ok(Value::Float((low as i128 + (sample % span) as i128) as f64));
                    }
                }
                Err(unknown(scope, "randomInt: unable to sample"))
            },
        )
        .map_err(|error| format!("__random_int: {error}"))?;

    driver
        .context()
        .define_function(&global, "__random_uuid", 0, move |scope: &mut Scope<'_>| {
            let mut bytes = [0u8; 16];
            if let Err(error) = getrandom::fill(&mut bytes) {
                return Err(unknown(
                    scope,
                    &format!("random numbers unavailable: {error}"),
                ));
            }
            bytes[6] = (bytes[6] & 0x0f) | 0x40;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            let hex = super::buffer_hex(&bytes);
            let uuid = format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            );
            js_string(&uuid)
        })
        .map_err(|error| format!("__random_uuid: {error}"))?;

    // AES-256-GCM, in one shot per call.
    driver
        .context()
        .define_function(
            &global,
            "__crypto_gcm_encrypt",
            3,
            move |scope: &mut Scope<'_>, key: Value, iv: Value, data: Value| {
                let key = bytes::take(scope, &key)?;
                let iv = bytes::take(scope, &iv)?;
                let data = bytes::take(scope, &data)?;
                if key.len() != 32 {
                    return Err(throw(
                        scope,
                        &format!("aes-256-gcm: the key must be 32 bytes, got {}", key.len()),
                    ));
                }
                let Ok(iv_arr): Result<[u8; 12], _> = iv.as_slice().try_into() else {
                    return Err(throw(
                        scope,
                        &format!("aes-256-gcm: the iv must be 12 bytes, got {}", iv.len()),
                    ));
                };
                let cipher = match <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&key) {
                    Ok(cipher) => cipher,
                    Err(_) => return Err(throw(scope, "aes-256-gcm: unusable key")),
                };
                match cipher.encrypt(&Nonce::from(iv_arr), data.as_slice()) {
                    Ok(sealed) => bytes::give(scope, &sealed),
                    Err(_) => Err(throw(scope, "aes-256-gcm: encryption failed")),
                }
            },
        )
        .map_err(|error| format!("__crypto_gcm_encrypt: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__crypto_gcm_decrypt",
            3,
            move |scope: &mut Scope<'_>, key: Value, iv: Value, data: Value| {
                let key = bytes::take(scope, &key)?;
                let iv = bytes::take(scope, &iv)?;
                let data = bytes::take(scope, &data)?;
                let Ok(iv_arr): Result<[u8; 12], _> = iv.as_slice().try_into() else {
                    return Err(throw(scope, "aes-256-gcm: wrong key or iv length"));
                };
                if key.len() != 32 {
                    return Err(throw(scope, "aes-256-gcm: wrong key or iv length"));
                }
                let cipher = match <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&key) {
                    Ok(cipher) => cipher,
                    Err(_) => return Err(throw(scope, "aes-256-gcm: unusable key")),
                };
                match cipher.decrypt(&Nonce::from(iv_arr), data.as_slice()) {
                    Ok(plain) => bytes::give(scope, &plain),
                    Err(_) => Err(throw(scope, "aes-256-gcm: the auth tag did not verify")),
                }
            },
        )
        .map_err(|error| format!("__crypto_gcm_decrypt: {error}"))?;

    // Streaming AES-CBC (128/192/256).
    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_cbc_new",
                4,
                move |scope: &mut Scope<'_>| {
                    let alg = arg_string(scope.arg(0));
                    let encrypt = arg_bool(scope.arg(1));
                    let key_val = scope.arg(2);
                    let key = bytes::take(scope, &key_val)?;
                    let iv_val = scope.arg(3);
                    let iv = bytes::take(scope, &iv_val)?;
                    let cbc = match CbcState::new(&alg, encrypt, &key, &iv) {
                        Ok(cbc) => cbc,
                        Err(CbcInitError::Unsupported(name)) => {
                            return Err(coded_error(
                                scope,
                                None,
                                Some("ENOTSUP"),
                                &format!("unsupported cipher: {name}"),
                            ));
                        }
                        Err(CbcInitError::InvalidKeyLen) => {
                            return Err(coded_error(
                                scope,
                                Some(NativeErrorKind::Range),
                                Some("ERR_CRYPTO_INVALID_KEYLEN"),
                                "Invalid key length",
                            ));
                        }
                        Err(CbcInitError::InvalidIvLen) => {
                            return Err(coded_error(
                                scope,
                                Some(NativeErrorKind::Type),
                                Some("ERR_CRYPTO_INVALID_IV"),
                                "Invalid initialization vector",
                            ));
                        }
                    };
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.cbcs.insert(id, cbc);
                    Ok(Value::Float(id as f64))
                },
            )
            .map_err(|error| format!("__crypto_cbc_new: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_cbc_update",
                2,
                move |scope: &mut Scope<'_>, id: f64, data: Value| {
                    let mut state = state.borrow_mut();
                    let Some(cbc) = state.cbcs.get_mut(&(id as u64)) else {
                        return Err(unknown(scope, "cipher is gone"));
                    };
                    let chunk = bytes::with_bytes(scope, &data, |bytes| cbc.update(bytes))?;
                    bytes::give(scope, &chunk)
                },
            )
            .map_err(|error| format!("__crypto_cbc_update: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_cbc_set_auto_padding",
                2,
                move |scope: &mut Scope<'_>, id: f64, enabled: Value| {
                    let mut state = state.borrow_mut();
                    let Some(cbc) = state.cbcs.get_mut(&(id as u64)) else {
                        return Err(unknown(scope, "cipher is gone"));
                    };
                    cbc.set_auto_padding(arg_bool(enabled));
                    Ok(true)
                },
            )
            .map_err(|error| format!("__crypto_cbc_set_auto_padding: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_cbc_final",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let cbc = {
                        let mut state = state.borrow_mut();
                        let Some(cbc) = state.cbcs.remove(&(id as u64)) else {
                            return Err(unknown(scope, "cipher is gone"));
                        };
                        cbc
                    };
                    match cbc.finish() {
                        Ok(out) => bytes::give(scope, &out),
                        Err((code, msg)) => {
                            Err(coded_error(scope, None, Some(code), msg))
                        }
                    }
                },
            )
            .map_err(|error| format!("__crypto_cbc_final: {error}"))?;
    }

    // KeyObject storage and creation.
    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_create_secret",
                1,
                move |scope: &mut Scope<'_>, data: Value| {
                    let raw = bytes::take(scope, &data)?;
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.keys.insert(id, StoredKey::Secret(raw));
                    Ok(id as f64)
                },
            )
            .map_err(|error| format!("__crypto_key_create_secret: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_create_public",
                3,
                move |scope: &mut Scope<'_>, data: Value, format: String, key_type: String| {
                    let raw = bytes::take(scope, &data)?;
                    let parsed = match parse_public_key(&raw, &format, &key_type) {
                        Ok(key) => key,
                        Err(msg) => return Err(throw(scope, &msg)),
                    };
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.keys.insert(id, parsed);
                    Ok(id as f64)
                },
            )
            .map_err(|error| format!("__crypto_key_create_public: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_create_private",
                3,
                move |scope: &mut Scope<'_>, data: Value, format: String, key_type: String| {
                    let raw = bytes::take(scope, &data)?;
                    let parsed = match parse_private_key(&raw, &format, &key_type) {
                        Ok(key) => key,
                        Err(msg) => return Err(throw(scope, &msg)),
                    };
                    let mut state = state.borrow_mut();
                    let id = state.take();
                    state.keys.insert(id, parsed);
                    Ok(id as f64)
                },
            )
            .map_err(|error| format!("__crypto_key_create_private: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_from_private",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let derived = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&(id as u64)) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        match key.to_public() {
                            Ok(pub_key) => pub_key,
                            Err(msg) => return Err(throw(scope, &msg)),
                        }
                    };
                    let mut state = state.borrow_mut();
                    let new_id = state.take();
                    state.keys.insert(new_id, derived);
                    Ok(new_id as f64)
                },
            )
            .map_err(|error| format!("__crypto_key_from_private: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_info",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let state = state.borrow();
                    let Some(key) = state.keys.get(&(id as u64)) else {
                        return Err(unknown(scope, "key object is gone"));
                    };
                    js_string(&key.info_json())
                },
            )
            .map_err(|error| format!("__crypto_key_info: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_export",
                3,
                move |scope: &mut Scope<'_>, id: f64, format: String, key_type: String| {
                    let exported = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&(id as u64)) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        match key.export(&format, &key_type) {
                            Ok(exported) => exported,
                            Err(msg) => return Err(throw(scope, &msg)),
                        }
                    };
                    match exported {
                        ExportedKey::Bytes(bytes) => bytes::give(scope, &bytes),
                        ExportedKey::Pem(pem) => js_string(&pem),
                    }
                },
            )
            .map_err(|error| format!("__crypto_key_export: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_key_equals",
                2,
                move |scope: &mut Scope<'_>, id_a: f64, id_b: f64| {
                    let state = state.borrow();
                    let (Some(a), Some(b)) =
                        (state.keys.get(&(id_a as u64)), state.keys.get(&(id_b as u64)))
                    else {
                        return Err(unknown(scope, "key object is gone"));
                    };
                    Ok(a.equals(b))
                },
            )
            .map_err(|error| format!("__crypto_key_equals: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_generate_keypair",
                4,
                move |scope: &mut Scope<'_>| {
                    let key_type = arg_string(scope.arg(0));
                    let named_curve = arg_string(scope.arg(1));
                    let modulus_length = arg_u64(scope.arg(2)) as usize;
                    let public_exponent = arg_u64(scope.arg(3));
                    let (pub_key, priv_key) =
                        match generate_keypair(&key_type, &named_curve, modulus_length, public_exponent)
                        {
                            Ok(pair) => pair,
                            Err(msg) => return Err(throw(scope, &msg)),
                        };
                    let mut state = state.borrow_mut();
                    let pub_id = state.take();
                    state.keys.insert(pub_id, pub_key);
                    let priv_id = state.take();
                    state.keys.insert(priv_id, priv_key);
                    js_string(&format!("[{pub_id},{priv_id}]"))
                },
            )
            .map_err(|error| format!("__crypto_generate_keypair: {error}"))?;
    }

    // RSA publicEncrypt / privateDecrypt.
    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_public_encrypt",
                5,
                move |scope: &mut Scope<'_>| {
                    let key_id = arg_u64(scope.arg(0));
                    let data_val = scope.arg(1);
                    let data = bytes::take(scope, &data_val)?;
                    let padding = arg_i64(scope.arg(2));
                    let oaep_hash = arg_string(scope.arg(3));
                    let label_val = scope.arg(4);
                    let oaep_label = bytes::take(scope, &label_val)?;
                    let key = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&key_id) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        key.clone()
                    };
                    match asymmetric::public_encrypt(&key, &data, padding, &oaep_hash, &oaep_label) {
                        Ok(out) => bytes::give(scope, &out),
                        Err(msg) => Err(coded_error(scope, None, None, &msg)),
                    }
                },
            )
            .map_err(|error| format!("__crypto_public_encrypt: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_private_decrypt",
                5,
                move |scope: &mut Scope<'_>| {
                    let key_id = arg_u64(scope.arg(0));
                    let data_val = scope.arg(1);
                    let data = bytes::take(scope, &data_val)?;
                    let padding = arg_i64(scope.arg(2));
                    let oaep_hash = arg_string(scope.arg(3));
                    let label_val = scope.arg(4);
                    let oaep_label = bytes::take(scope, &label_val)?;
                    let key = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&key_id) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        key.clone()
                    };
                    match asymmetric::private_decrypt(&key, &data, padding, &oaep_hash, &oaep_label) {
                        Ok(out) => bytes::give(scope, &out),
                        Err(msg) => Err(coded_error(scope, None, None, &msg)),
                    }
                },
            )
            .map_err(|error| format!("__crypto_private_decrypt: {error}"))?;
    }

    // One-shot sign / verify.
    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_sign",
                6,
                move |scope: &mut Scope<'_>| {
                    let alg = arg_string(scope.arg(0));
                    let data_val = scope.arg(1);
                    let data = bytes::take(scope, &data_val)?;
                    let key_id = arg_u64(scope.arg(2));
                    let padding = arg_i64(scope.arg(3));
                    let salt_length = arg_i64(scope.arg(4));
                    let dsa_encoding = arg_string(scope.arg(5));
                    let key = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&key_id) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        key.clone()
                    };
                    match asymmetric::sign_bytes(&alg, &data, &key, padding, salt_length, &dsa_encoding)
                    {
                        Ok(sig) => bytes::give(scope, &sig),
                        Err(msg) => Err(coded_error(scope, None, None, &msg)),
                    }
                },
            )
            .map_err(|error| format!("__crypto_sign: {error}"))?;
    }

    {
        let state = state.clone();
        driver
            .context()
            .define_function(
                &global,
                "__crypto_verify",
                7,
                move |scope: &mut Scope<'_>| {
                    let alg = arg_string(scope.arg(0));
                    let data_val = scope.arg(1);
                    let data = bytes::take(scope, &data_val)?;
                    let key_id = arg_u64(scope.arg(2));
                    let sig_val = scope.arg(3);
                    let signature = bytes::take(scope, &sig_val)?;
                    let padding = arg_i64(scope.arg(4));
                    let salt_length = arg_i64(scope.arg(5));
                    let dsa_encoding = arg_string(scope.arg(6));
                    let key = {
                        let state = state.borrow();
                        let Some(key) = state.keys.get(&key_id) else {
                            return Err(unknown(scope, "key object is gone"));
                        };
                        key.clone()
                    };
                    match asymmetric::verify_bytes(
                        &alg,
                        &data,
                        &key,
                        &signature,
                        padding,
                        salt_length,
                        &dsa_encoding,
                    ) {
                        Ok(valid) => Ok(Value::Bool(valid)),
                        Err(msg) => Err(coded_error(scope, None, None, &msg)),
                    }
                },
            )
            .map_err(|error| format!("__crypto_verify: {error}"))?;
    }

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("crypto prelude: {error}"))?;
    let module = driver
        .eval("globalThis.__crypto_module")
        .map_err(|error| format!("crypto module: {error}"))?;
    let names = [
        "constants",
        "createHash",
        "createHmac",
        "hash",
        "hkdfSync",
        "hkdf",
        "randomBytes",
        "randomFillSync",
        "randomUUID",
        "randomInt",
        "getRandomValues",
        "timingSafeEqual",
        "webcrypto",
        "subtle",
        "createCipheriv",
        "createDecipheriv",
        "getCiphers",
        "getHashes",
        "KeyObject",
        "createPublicKey",
        "createPrivateKey",
        "createSecretKey",
        "generateKeyPairSync",
        "publicEncrypt",
        "privateDecrypt",
        "sign",
        "verify",
    ];
    let mut exports = super::collect(driver, &module, &names)?;
    exports.push(("default".to_string(), module.clone()));
    super::define_with_alias(driver, "crypto", exports)
}
