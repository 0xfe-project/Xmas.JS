//! Streaming AES-CBC with PKCS#7 padding over `aes 0.9` (no extra C or mode crates).

use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};

const BLOCK_SIZE: usize = 16;

enum AesKey {
    Aes128(Aes128),
    Aes192(Aes192),
    Aes256(Aes256),
}

impl AesKey {
    fn encrypt_block(&self, block: &mut [u8; BLOCK_SIZE]) {
        let mut arr = Array::from(*block);
        match self {
            Self::Aes128(cipher) => cipher.encrypt_block(&mut arr),
            Self::Aes192(cipher) => cipher.encrypt_block(&mut arr),
            Self::Aes256(cipher) => cipher.encrypt_block(&mut arr),
        }
        *block = arr.into();
    }

    fn decrypt_block(&self, block: &mut [u8; BLOCK_SIZE]) {
        let mut arr = Array::from(*block);
        match self {
            Self::Aes128(cipher) => cipher.decrypt_block(&mut arr),
            Self::Aes192(cipher) => cipher.decrypt_block(&mut arr),
            Self::Aes256(cipher) => cipher.decrypt_block(&mut arr),
        }
        *block = arr.into();
    }
}

pub(crate) enum CbcInitError {
    Unsupported(String),
    InvalidKeyLen,
    InvalidIvLen,
}

pub(crate) struct CbcState {
    key: AesKey,
    encrypt: bool,
    iv: [u8; BLOCK_SIZE],
    buf: Vec<u8>,
    auto_padding: bool,
}

impl CbcState {
    pub(crate) fn new(
        algorithm: &str,
        encrypt: bool,
        key: &[u8],
        iv: &[u8],
    ) -> Result<Self, CbcInitError> {
        let alg = algorithm.to_ascii_lowercase();
        let expected_key_len = match alg.as_str() {
            "aes-128-cbc" => 16,
            "aes-192-cbc" => 24,
            "aes-256-cbc" => 32,
            _ => return Err(CbcInitError::Unsupported(algorithm.to_string())),
        };
        if key.len() != expected_key_len {
            return Err(CbcInitError::InvalidKeyLen);
        }
        let iv: [u8; BLOCK_SIZE] = iv.try_into().map_err(|_| CbcInitError::InvalidIvLen)?;
        let aes_key = match expected_key_len {
            16 => AesKey::Aes128(Aes128::new_from_slice(key).expect("checked 16-byte key")),
            24 => AesKey::Aes192(Aes192::new_from_slice(key).expect("checked 24-byte key")),
            _ => AesKey::Aes256(Aes256::new_from_slice(key).expect("checked 32-byte key")),
        };
        Ok(Self {
            key: aes_key,
            encrypt,
            iv,
            buf: Vec::new(),
            auto_padding: true,
        })
    }

    pub(crate) fn set_auto_padding(&mut self, enabled: bool) {
        self.auto_padding = enabled;
    }

    pub(crate) fn update(&mut self, data: &[u8]) -> Vec<u8> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        if self.encrypt {
            let full_len = (self.buf.len() / BLOCK_SIZE) * BLOCK_SIZE;
            if full_len == 0 {
                return out;
            }
            out.reserve(full_len);
            for chunk in self.buf[..full_len].as_chunks::<BLOCK_SIZE>().0 {
                let mut block = [0u8; BLOCK_SIZE];
                for i in 0..BLOCK_SIZE {
                    block[i] = chunk[i] ^ self.iv[i];
                }
                self.key.encrypt_block(&mut block);
                self.iv = block;
                out.extend_from_slice(&block);
            }
            self.buf.drain(..full_len);
        } else {
            // Keep one full block buffered when auto_padding is on so PKCS#7 can be stripped in final().
            let keep = if self.auto_padding { BLOCK_SIZE } else { 0 };
            if self.buf.len() <= keep {
                return out;
            }
            let available = self.buf.len() - keep;
            let blocks = if self.auto_padding {
                available.div_ceil(BLOCK_SIZE)
            } else {
                self.buf.len() / BLOCK_SIZE
            };
            let process_len = blocks * BLOCK_SIZE;
            if process_len == 0 {
                return out;
            }
            out.reserve(process_len);
            for &ct in self.buf[..process_len].as_chunks::<BLOCK_SIZE>().0 {
                let mut block = ct;
                self.key.decrypt_block(&mut block);
                for i in 0..BLOCK_SIZE {
                    block[i] ^= self.iv[i];
                }
                self.iv = ct;
                out.extend_from_slice(&block);
            }
            self.buf.drain(..process_len);
        }
        out
    }

    pub(crate) fn finish(mut self) -> Result<Vec<u8>, (&'static str, &'static str)> {
        if self.encrypt {
            if self.auto_padding {
                let pad = BLOCK_SIZE - (self.buf.len() % BLOCK_SIZE);
                let mut block = [pad as u8; BLOCK_SIZE];
                block[..self.buf.len()].copy_from_slice(&self.buf);
                for i in 0..BLOCK_SIZE {
                    block[i] ^= self.iv[i];
                }
                self.key.encrypt_block(&mut block);
                self.iv = block;
                Ok(block.to_vec())
            } else if !self.buf.is_empty() {
                Err((
                    "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH",
                    "wrong final block length",
                ))
            } else {
                Ok(Vec::new())
            }
        } else if self.auto_padding {
            if self.buf.len() != BLOCK_SIZE {
                return Err((
                    "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH",
                    "wrong final block length",
                ));
            }
            let mut block: [u8; BLOCK_SIZE] =
                self.buf.as_slice().try_into().expect("checked BLOCK_SIZE");
            self.key.decrypt_block(&mut block);
            for i in 0..BLOCK_SIZE {
                block[i] ^= self.iv[i];
            }
            let pad = block[BLOCK_SIZE - 1] as usize;
            let mut bad = u8::from(pad == 0 || pad > BLOCK_SIZE);
            let start = BLOCK_SIZE.saturating_sub(pad);
            for (i, &byte) in block.iter().enumerate() {
                let in_pad = u8::from(i >= start && pad <= BLOCK_SIZE);
                bad |= in_pad & u8::from(byte != pad as u8);
            }
            if bad != 0 {
                return Err(("ERR_OSSL_BAD_DECRYPT", "bad decrypt"));
            }
            Ok(block[..BLOCK_SIZE - pad].to_vec())
        } else {
            if !self.buf.len().is_multiple_of(BLOCK_SIZE) {
                return Err((
                    "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH",
                    "wrong final block length",
                ));
            }
            let mut out = Vec::with_capacity(self.buf.len());
            for &ct in self.buf.as_chunks::<BLOCK_SIZE>().0 {
                let mut block = ct;
                self.key.decrypt_block(&mut block);
                for i in 0..BLOCK_SIZE {
                    block[i] ^= self.iv[i];
                }
                self.iv = ct;
                out.extend_from_slice(&block);
            }
            Ok(out)
        }
    }
}
