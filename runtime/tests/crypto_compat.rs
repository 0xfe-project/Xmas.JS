//! Comprehensive `node:crypto` compatibility tests verified against Node 24.20.0 vectors.
//!
//! Vectors in `crypto_vectors.json` were generated with Node 24.20.0 (`node:crypto`).

use libxmasrt::testkit::Harness;

const VECTORS_JSON: &str = include_str!("crypto_vectors.json");

fn idle(h: &mut Harness) {
    libxmasrt::host::block_on(async { h.driver().run_until_idle().await }).unwrap();
}

fn eval_json(h: &mut Harness, script: &str) -> serde_json::Value {
    let wrapped = format!(
        "globalThis.__test_out = '';\n\
         const V = {VECTORS_JSON};\n\
         (async () => {{\n{script}\n}})().then(\n\
           (v) => {{ globalThis.__test_out = JSON.stringify({{ ok: true, v }}); }},\n\
           (e) => {{ globalThis.__test_out = JSON.stringify({{ ok: false, name: e?.name, code: e?.code, message: e?.message || String(e) }}); }},\n\
         );"
    );
    h.module("crypto-compat-test.mjs", &wrapped)
        .unwrap_or_else(|e| panic!("module eval failed: {e}"));
    idle(h);
    let raw = h.expect_text("__test_out");
    let parsed: serde_json::Value =
        serde_json::from_str(&raw).unwrap_or_else(|e| panic!("invalid JSON output {raw:?}: {e}"));
    assert_eq!(parsed["ok"], true, "JS test threw: {parsed}");
    parsed["v"].clone()
}

#[test]
fn surface_constants_and_ciphers() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const mod = await import('node:crypto');
        const def = mod.default;
        const required = [
          'constants', 'hkdfSync', 'hkdf', 'KeyObject',
          'createPublicKey', 'createPrivateKey', 'createSecretKey',
          'generateKeyPairSync', 'publicEncrypt', 'privateDecrypt',
          'sign', 'verify', 'randomInt', 'createCipheriv', 'createDecipheriv',
        ];
        const missingNamed = required.filter((k) => mod[k] == null);
        const missingDefault = required.filter((k) => def[k] == null);
        const missingGlobal = required.filter((k) => globalThis.crypto[k] == null);
        return {
          missingNamed,
          missingDefault,
          missingGlobal,
          ciphers: mod.getCiphers(),
          constants: {
            RSA_PKCS1_PADDING: mod.constants.RSA_PKCS1_PADDING,
            RSA_NO_PADDING: mod.constants.RSA_NO_PADDING,
            RSA_PKCS1_OAEP_PADDING: mod.constants.RSA_PKCS1_OAEP_PADDING,
            RSA_PKCS1_PSS_PADDING: mod.constants.RSA_PKCS1_PSS_PADDING,
            RSA_PSS_SALTLEN_DIGEST: mod.constants.RSA_PSS_SALTLEN_DIGEST,
            RSA_PSS_SALTLEN_MAX_SIGN: mod.constants.RSA_PSS_SALTLEN_MAX_SIGN,
            RSA_PSS_SALTLEN_AUTO: mod.constants.RSA_PSS_SALTLEN_AUTO,
            POINT_CONVERSION_COMPRESSED: mod.constants.POINT_CONVERSION_COMPRESSED,
            POINT_CONVERSION_UNCOMPRESSED: mod.constants.POINT_CONVERSION_UNCOMPRESSED,
            POINT_CONVERSION_HYBRID: mod.constants.POINT_CONVERSION_HYBRID,
          },
          frozen: Object.isFrozen(mod.constants),
        };
        "#,
    );
    assert_eq!(v["missingNamed"], serde_json::json!([]));
    assert_eq!(v["missingDefault"], serde_json::json!([]));
    assert_eq!(v["missingGlobal"], serde_json::json!([]));
    assert_eq!(v["frozen"], true);
    let ciphers: Vec<&str> = v["ciphers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for expected in ["aes-128-cbc", "aes-192-cbc", "aes-256-cbc", "aes-256-gcm"] {
        assert!(
            ciphers.contains(&expected),
            "missing cipher {expected} in {ciphers:?}"
        );
    }
    assert_eq!(
        v["constants"],
        serde_json::json!({
            "RSA_PKCS1_PADDING": 1,
            "RSA_NO_PADDING": 3,
            "RSA_PKCS1_OAEP_PADDING": 4,
            "RSA_PKCS1_PSS_PADDING": 6,
            "RSA_PSS_SALTLEN_DIGEST": -1,
            "RSA_PSS_SALTLEN_MAX_SIGN": -2,
            "RSA_PSS_SALTLEN_AUTO": -2,
            "POINT_CONVERSION_COMPRESSED": 2,
            "POINT_CONVERSION_UNCOMPRESSED": 4,
            "POINT_CONVERSION_HYBRID": 6,
        })
    );
}

#[test]
fn hkdf_sync_and_async_match_node24() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const { hkdfSync, hkdf, createSecretKey } = await import('node:crypto');
        const results = [];
        for (const vec of V.hkdf) {
          const out = hkdfSync(
            vec.alg,
            Buffer.from(vec.ikm, 'hex'),
            Buffer.from(vec.salt, 'hex'),
            Buffer.from(vec.info, 'hex'),
            vec.len,
          );
          results.push({
            alg: vec.alg,
            isArrayBuffer: out instanceof ArrayBuffer,
            byteLength: out.byteLength,
            hex: Buffer.from(out).toString('hex'),
            expected: vec.out,
          });
        }

        const keyObj = createSecretKey(Buffer.from(V.hkdf[1].ikm, 'hex'));
        const fromKeyObj = hkdfSync(
          'SHA-256',
          keyObj,
          Buffer.from(V.hkdf[1].salt, 'hex'),
          Buffer.from(V.hkdf[1].info, 'hex'),
          V.hkdf[1].len,
        );

        const asyncOut = await new Promise((resolve, reject) => {
          hkdf('sha256', Buffer.from(V.hkdf[1].ikm, 'hex'), Buffer.from(V.hkdf[1].salt, 'hex'), Buffer.from(V.hkdf[1].info, 'hex'), V.hkdf[1].len, (err, buf) => {
            if (err) reject(err);
            else resolve(buf);
          });
        });

        const catchErr = (fn) => {
          try { fn(); return null; }
          catch (e) { return { name: e.name, code: e.code }; }
        };

        return {
          results,
          fromKeyObjHex: Buffer.from(fromKeyObj).toString('hex'),
          asyncIsArrayBuffer: asyncOut instanceof ArrayBuffer,
          asyncHex: Buffer.from(asyncOut).toString('hex'),
          tooLong: catchErr(() => hkdfSync('sha256', 'k', 's', 'i', 255 * 32 + 1)),
          negative: catchErr(() => hkdfSync('sha256', 'k', 's', 'i', -1)),
          zero: catchErr(() => hkdfSync('sha256', 'k', 's', 'i', 0)),
          badDigest: catchErr(() => hkdfSync('bogus', 'k', 's', 'i', 16)),
        };
        "#,
    );

    for row in v["results"].as_array().unwrap() {
        assert_eq!(
            row["isArrayBuffer"], true,
            "hkdfSync must return ArrayBuffer: {row}"
        );
        assert_eq!(row["hex"], row["expected"], "hkdfSync mismatch for {row}");
    }
    assert_eq!(v["fromKeyObjHex"], v["results"][1]["expected"]);
    assert_eq!(v["asyncIsArrayBuffer"], true);
    assert_eq!(v["asyncHex"], v["results"][1]["expected"]);
    assert_eq!(v["tooLong"]["name"], "RangeError");
    assert_eq!(v["tooLong"]["code"], "ERR_CRYPTO_INVALID_KEYLEN");
    assert_eq!(v["negative"]["name"], "RangeError");
    assert_eq!(v["negative"]["code"], "ERR_OUT_OF_RANGE");
    assert_eq!(v["zero"]["name"], "Error");
    assert_eq!(v["badDigest"]["name"], "TypeError");
    assert_eq!(v["badDigest"]["code"], "ERR_CRYPTO_INVALID_DIGEST");
}

#[test]
fn aes_cbc_streaming_matches_node24_and_rejects_bad_padding() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const { createCipheriv, createDecipheriv, createSecretKey } = await import('node:crypto');
        const rows = [];
        for (const vec of V.cbc) {
          const key = Buffer.from(vec.key, 'hex');
          const iv = Buffer.from(vec.iv, 'hex');
          // Multi-chunk encrypt with irregular split sizes.
          const enc = createCipheriv(vec.alg, key, iv);
          const ptBuf = Buffer.from(vec.pt, 'utf8');
          const encParts = [
            enc.update(ptBuf.subarray(0, 5)),
            enc.update(ptBuf.subarray(5, 22)),
            enc.update(ptBuf.subarray(22, 23)),
            enc.update(ptBuf.subarray(23)),
            enc.final(),
          ];
          const ctHex = Buffer.concat(encParts).toString('hex');

          // Multi-chunk decrypt of Node 24 ciphertext (including 1-byte chunks).
          const dec = createDecipheriv(vec.alg, key, iv);
          const ctBuf = Buffer.from(vec.ct, 'hex');
          const decParts = [];
          for (let i = 0; i < ctBuf.length; i += 7) {
            decParts.push(dec.update(ctBuf.subarray(i, i + 7)));
          }
          decParts.push(dec.final());
          const decText = Buffer.concat(decParts).toString('utf8');

          // String input/output encoding (3-arg update).
          const encStr = createCipheriv(vec.alg, createSecretKey(key), iv);
          const ctStr = encStr.update(vec.pt, 'utf8', 'hex') + encStr.final('hex');
          const decStr = createDecipheriv(vec.alg, key, iv);
          const ptStr = decStr.update(ctStr, 'hex', 'utf8') + decStr.final('utf8');

          // Exact block-aligned PKCS#7 (adds full 16-byte padding block).
          const encExact = createCipheriv(vec.alg, key, iv);
          const ctExact = Buffer.concat([encExact.update(Buffer.alloc(32, 0x42)), encExact.final()]).toString('hex');

          // setAutoPadding(false).
          const encNoPad = createCipheriv(vec.alg, key, iv);
          encNoPad.setAutoPadding(false);
          const ctNoPad = Buffer.concat([encNoPad.update(Buffer.alloc(32, 0x42)), encNoPad.final()]);
          const decNoPad = createDecipheriv(vec.alg, key, iv);
          decNoPad.setAutoPadding(false);
          const ptNoPad = Buffer.concat([decNoPad.update(ctNoPad), decNoPad.final()]);

          rows.push({
            alg: vec.alg,
            ctMatch: ctHex === vec.ct,
            decMatch: decText === vec.pt,
            strMatch: ctStr === vec.ct && ptStr === vec.pt,
            exactMatch: ctExact === vec.ctExact,
            noPadMatch: ctNoPad.length === 32 && ptNoPad.equals(Buffer.alloc(32, 0x42)),
          });
        }

        const k16 = Buffer.alloc(16, 1);
        const iv16 = Buffer.alloc(16, 2);
        const catchErr = (fn) => {
          try { fn(); return null; }
          catch (e) { return { name: e.name, code: e.code }; }
        };
        const badPad = catchErr(() => {
          const d = createDecipheriv('aes-128-cbc', k16, iv16);
          d.update(Buffer.alloc(16, 0xaa));
          d.final();
        });
        const shortDec = catchErr(() => {
          const d = createDecipheriv('aes-128-cbc', k16, iv16);
          d.update(Buffer.alloc(15, 0xaa));
          d.final();
        });
        const shortNoPadEnc = catchErr(() => {
          const c = createCipheriv('aes-128-cbc', k16, iv16);
          c.setAutoPadding(false);
          c.update(Buffer.alloc(15, 0xaa));
          c.final();
        });
        const badKeyLen = catchErr(() => createCipheriv('aes-128-cbc', Buffer.alloc(15), iv16));
        const badIvLen = catchErr(() => createCipheriv('aes-128-cbc', k16, Buffer.alloc(12)));

        return { rows, badPad, shortDec, shortNoPadEnc, badKeyLen, badIvLen };
        "#,
    );

    for row in v["rows"].as_array().unwrap() {
        assert_eq!(row["ctMatch"], true, "encrypt mismatch: {row}");
        assert_eq!(row["decMatch"], true, "decrypt mismatch: {row}");
        assert_eq!(row["strMatch"], true, "string encoding mismatch: {row}");
        assert_eq!(
            row["exactMatch"], true,
            "exact block padding mismatch: {row}"
        );
        assert_eq!(row["noPadMatch"], true, "no-padding mismatch: {row}");
    }
    assert_eq!(v["badPad"]["code"], "ERR_OSSL_BAD_DECRYPT");
    assert_eq!(v["shortDec"]["code"], "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH");
    assert_eq!(
        v["shortNoPadEnc"]["code"],
        "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH"
    );
    assert_eq!(v["badKeyLen"]["name"], "RangeError");
    assert_eq!(v["badKeyLen"]["code"], "ERR_CRYPTO_INVALID_KEYLEN");
    assert_eq!(v["badIvLen"]["name"], "TypeError");
    assert_eq!(v["badIvLen"]["code"], "ERR_CRYPTO_INVALID_IV");
}

#[test]
fn keys_generate_export_and_interop_with_node24() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const {
          KeyObject, createPublicKey, createPrivateKey, createSecretKey, generateKeyPairSync,
        } = await import('node:crypto');

        // Parse Node 24 keys in all supported formats.
        const rsaPubSpki = createPublicKey(V.rsa.pubSpkiPem);
        const rsaPubPkcs1 = createPublicKey(V.rsa.pubPkcs1Pem);
        const rsaPrivPkcs8 = createPrivateKey(V.rsa.privPkcs8Pem);
        const rsaPrivPkcs1 = createPrivateKey(V.rsa.privPkcs1Pem);
        const rsaPubFromPriv = createPublicKey(rsaPrivPkcs8);
        const rsaPubFromPrivPem = createPublicKey(V.rsa.privPkcs8Pem);

        const p256Pub = createPublicKey(V['P-256'].pubSpkiPem);
        const p256Priv = createPrivateKey(V['P-256'].privPkcs8Pem);
        const p256PrivSec1 = createPrivateKey(V['P-256'].privSec1Pem);
        const p384Priv = createPrivateKey(V['P-384'].privSec1Pem);

        const edPub = createPublicKey(V.ed25519.pubSpkiPem);
        const edPriv = createPrivateKey(V.ed25519.privPkcs8Pem);
        const xPub = createPublicKey(V.x25519.pubSpkiPem);
        const xPriv = createPrivateKey(V.x25519.privPkcs8Pem);

        // Generate fresh keypairs and round-trip PEM + DER.
        const genRsa = generateKeyPairSync('rsa', { modulusLength: 2048 });
        const genRsaPem = generateKeyPairSync('rsa', {
          modulusLength: 2048,
          publicKeyEncoding: { type: 'spki', format: 'pem' },
          privateKeyEncoding: { type: 'pkcs1', format: 'pem' },
        });
        const genEc = generateKeyPairSync('ec', { namedCurve: 'P-256' });
        const genEc384 = generateKeyPairSync('ec', { namedCurve: 'secp384r1' });
        const genEd = generateKeyPairSync('ed25519');
        const genX = generateKeyPairSync('x25519');

        const sec = createSecretKey(Buffer.from('0123456789abcdef'));

        return {
          rsaInstanceOf: rsaPubSpki instanceof KeyObject,
          rsaEqPkcs1: rsaPubSpki.equals(rsaPubPkcs1),
          rsaEqFromPriv: rsaPubSpki.equals(rsaPubFromPriv) && rsaPubSpki.equals(rsaPubFromPrivPem),
          rsaPrivEq: rsaPrivPkcs8.equals(rsaPrivPkcs1),
          rsaDetails: {
            modulusLength: rsaPubSpki.asymmetricKeyDetails.modulusLength,
            publicExponent: String(rsaPubSpki.asymmetricKeyDetails.publicExponent),
          },
          p256Eq: p256Priv.equals(p256PrivSec1) && createPublicKey(p256Priv).equals(p256Pub),
          p256Curve: p256Pub.asymmetricKeyDetails.namedCurve,
          p384Curve: p384Priv.asymmetricKeyDetails.namedCurve,
          edSpkiDerExact: edPub.export({ type: 'spki', format: 'der' }).toString('hex') === V.ed25519.pubSpkiDer,
          edPkcs8DerExact: edPriv.export({ type: 'pkcs8', format: 'der' }).toString('hex') === V.ed25519.privPkcs8Der,
          xSpkiDerExact: xPub.export({ type: 'spki', format: 'der' }).toString('hex') === V.x25519.pubSpkiDer,
          xPkcs8DerExact: xPriv.export({ type: 'pkcs8', format: 'der' }).toString('hex') === V.x25519.privPkcs8Der,
          genRsaType: genRsa.publicKey.asymmetricKeyType,
          genRsaPemHeader: genRsaPem.privateKey.split('\n')[0],
          genRsaRoundTrip: createPrivateKey({ key: genRsa.privateKey.export({ type: 'pkcs8', format: 'der' }), format: 'der', type: 'pkcs8' }).asymmetricKeyType,
          genEcCurve: genEc.publicKey.asymmetricKeyDetails.namedCurve,
          genEc384Curve: genEc384.publicKey.asymmetricKeyDetails.namedCurve,
          genEdRoundTrip: createPublicKey({ key: genEd.publicKey.export({ type: 'spki', format: 'der' }), format: 'der', type: 'spki' }).equals(genEd.publicKey),
          genXRoundTrip: createPrivateKey({ key: genX.privateKey.export({ type: 'pkcs8', format: 'der' }), format: 'der', type: 'pkcs8' }).equals(genX.privateKey),
          secret: {
            type: sec.type,
            size: sec.symmetricKeySize,
            exported: sec.export().toString('utf8'),
          },
        };
        "#,
    );
    assert_eq!(v["rsaInstanceOf"], true);
    assert_eq!(v["rsaEqPkcs1"], true);
    assert_eq!(v["rsaEqFromPriv"], true);
    assert_eq!(v["rsaPrivEq"], true);
    assert_eq!(v["rsaDetails"]["modulusLength"], 2048);
    assert_eq!(v["rsaDetails"]["publicExponent"], "65537");
    assert_eq!(v["p256Eq"], true);
    assert_eq!(v["p256Curve"], "prime256v1");
    assert_eq!(v["p384Curve"], "secp384r1");
    assert_eq!(v["edSpkiDerExact"], true);
    assert_eq!(v["edPkcs8DerExact"], true);
    assert_eq!(v["xSpkiDerExact"], true);
    assert_eq!(v["xPkcs8DerExact"], true);
    assert_eq!(v["genRsaType"], "rsa");
    assert_eq!(v["genRsaPemHeader"], "-----BEGIN RSA PRIVATE KEY-----");
    assert_eq!(v["genEcCurve"], "prime256v1");
    assert_eq!(v["genEc384Curve"], "secp384r1");
    assert_eq!(v["genEdRoundTrip"], true);
    assert_eq!(v["genXRoundTrip"], true);
    assert_eq!(v["secret"]["type"], "secret");
    assert_eq!(v["secret"]["size"], 16);
    assert_eq!(v["secret"]["exported"], "0123456789abcdef");
}

#[test]
fn rsa_public_encrypt_and_private_decrypt_match_node24() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const { constants, publicEncrypt, privateDecrypt, createPublicKey, createPrivateKey } = await import('node:crypto');
        const pub = createPublicKey(V.rsa.pubSpkiPem);
        const priv = createPrivateKey(V.rsa.privPkcs8Pem);
        const msg = Buffer.from(V.msg, 'utf8');

        // Decrypt Node 24 ciphertexts.
        const decOaepSha1 = privateDecrypt(priv, Buffer.from(V.rsa.ctOaepSha1, 'hex')).toString('utf8');
        const decOaepSha256Label = privateDecrypt({
          key: priv,
          padding: constants.RSA_PKCS1_OAEP_PADDING,
          oaepHash: 'sha256',
          oaepLabel: Buffer.from('xmas-label'),
        }, Buffer.from(V.rsa.ctOaepSha256Label, 'hex')).toString('utf8');
        const decPkcs1 = privateDecrypt({
          key: V.rsa.privPkcs8Pem,
          padding: constants.RSA_PKCS1_PADDING,
        }, Buffer.from(V.rsa.ctPkcs1, 'hex')).toString('utf8');

        // Local round-trips.
        const rtOaep = privateDecrypt(priv, publicEncrypt(pub, msg)).toString('utf8');
        const rtOaep256 = privateDecrypt(
          { key: priv, oaepHash: 'sha256', oaepLabel: Buffer.from('lbl') },
          publicEncrypt({ key: pub, oaepHash: 'sha256', oaepLabel: Buffer.from('lbl') }, msg),
        ).toString('utf8');
        const rtPkcs1 = privateDecrypt(
          { key: priv, padding: constants.RSA_PKCS1_PADDING },
          publicEncrypt({ key: pub, padding: constants.RSA_PKCS1_PADDING }, msg),
        ).toString('utf8');

        // Wrong OAEP label / hash / unsupported padding must throw.
        const threw = (fn) => { try { fn(); return false; } catch { return true; } };
        return {
          decOaepSha1: decOaepSha1 === V.msg,
          decOaepSha256Label: decOaepSha256Label === V.msg,
          decPkcs1: decPkcs1 === V.msg,
          rtOaep: rtOaep === V.msg,
          rtOaep256: rtOaep256 === V.msg,
          rtPkcs1: rtPkcs1 === V.msg,
          wrongLabelThrows: threw(() => privateDecrypt({ key: priv, oaepHash: 'sha256', oaepLabel: Buffer.from('wrong') }, Buffer.from(V.rsa.ctOaepSha256Label, 'hex'))),
          wrongHashThrows: threw(() => privateDecrypt({ key: priv, oaepHash: 'sha256' }, Buffer.from(V.rsa.ctOaepSha1, 'hex'))),
          noPaddingThrows: threw(() => publicEncrypt({ key: pub, padding: constants.RSA_NO_PADDING }, msg)),
        };
        "#,
    );
    assert_eq!(v["decOaepSha1"], true);
    assert_eq!(v["decOaepSha256Label"], true);
    assert_eq!(v["decPkcs1"], true);
    assert_eq!(v["rtOaep"], true);
    assert_eq!(v["rtOaep256"], true);
    assert_eq!(v["rtPkcs1"], true);
    assert_eq!(v["wrongLabelThrows"], true);
    assert_eq!(v["wrongHashThrows"], true);
    assert_eq!(v["noPaddingThrows"], true);
}

#[test]
fn sign_and_verify_match_node24() {
    let mut h = Harness::with_modules();
    let v = eval_json(
        &mut h,
        r#"
        const { constants, sign, verify, createPublicKey, createPrivateKey, generateKeyPairSync } = await import('node:crypto');
        const msg = Buffer.from(V.msg, 'utf8');
        const badMsg = Buffer.from(V.msg + '!', 'utf8');

        const rsaPub = createPublicKey(V.rsa.pubSpkiPem);
        const rsaPriv = createPrivateKey(V.rsa.privPkcs8Pem);
        const p256Pub = createPublicKey(V['P-256'].pubSpkiPem);
        const p256Priv = createPrivateKey(V['P-256'].privPkcs8Pem);
        const p384Pub = createPublicKey(V['P-384'].pubSpkiPem);
        const p384Priv = createPrivateKey(V['P-384'].privPkcs8Pem);
        const edPub = createPublicKey(V.ed25519.pubSpkiPem);
        const edPriv = createPrivateKey(V.ed25519.privPkcs8Pem);

        // Verify signatures produced by Node 24.
        const nodeRsaSha256 = verify('sha256', msg, rsaPub, Buffer.from(V.rsa.sigPkcs1Sha256, 'hex'));
        const nodeRsaAlias = verify('RSA-SHA256', msg, V.rsa.pubSpkiPem, Buffer.from(V.rsa.sigPkcs1Sha256, 'hex'));
        const nodeRsaSha1 = verify('sha1', msg, rsaPub, Buffer.from(V.rsa.sigPkcs1Sha1, 'hex'));
        const nodeRsaBad = verify('sha256', badMsg, rsaPub, Buffer.from(V.rsa.sigPkcs1Sha256, 'hex'));
        const nodeRsaShort = verify('sha256', msg, rsaPub, Buffer.from([1, 2, 3]));
        const nodePssDigest = verify('sha256', msg, { key: rsaPub, padding: constants.RSA_PKCS1_PSS_PADDING, saltLength: constants.RSA_PSS_SALTLEN_DIGEST }, Buffer.from(V.rsa.sigPssDigest, 'hex'));
        const nodePssMax = verify('sha256', msg, { key: rsaPub, padding: constants.RSA_PKCS1_PSS_PADDING, saltLength: constants.RSA_PSS_SALTLEN_AUTO }, Buffer.from(V.rsa.sigPssMax, 'hex'));

        const nodeP256Der = verify('sha256', msg, p256Pub, Buffer.from(V['P-256'].sigDer, 'hex'));
        const nodeP256P1363 = verify('sha256', msg, { key: p256Pub, dsaEncoding: 'ieee-p1363' }, Buffer.from(V['P-256'].sigP1363, 'hex'));
        const nodeP384Der = verify('sha256', msg, p384Pub, Buffer.from(V['P-384'].sigDer, 'hex'));
        const nodeP384P1363 = verify('sha256', msg, { key: p384Pub, dsaEncoding: 'ieee-p1363' }, Buffer.from(V['P-384'].sigP1363, 'hex'));

        const nodeEd = verify(null, msg, edPub, Buffer.from(V.ed25519.sig, 'hex'));
        const nodeEdUndef = verify(undefined, msg, edPriv, Buffer.from(V.ed25519.sig, 'hex'));
        const nodeEdBad = verify(null, badMsg, edPub, Buffer.from(V.ed25519.sig, 'hex'));

        // Local sign + verify round-trips.
        const rtRsaPss = verify(
          'sha256',
          msg,
          { key: rsaPub, padding: constants.RSA_PKCS1_PSS_PADDING, saltLength: constants.RSA_PSS_SALTLEN_AUTO },
          sign('sha256', msg, { key: rsaPriv, padding: constants.RSA_PKCS1_PSS_PADDING, saltLength: constants.RSA_PSS_SALTLEN_MAX_SIGN }),
        );
        const rtP256 = verify(
          'sha256',
          msg,
          { key: p256Pub, dsaEncoding: 'ieee-p1363' },
          sign('sha256', msg, { key: p256Priv, dsaEncoding: 'ieee-p1363' }),
        );
        const rtP384 = verify('sha256', msg, p384Pub, sign('sha256', msg, p384Priv));
        const rtEd = verify(null, msg, edPub, sign(null, msg, edPriv));

        // Explicit errors for invalid algorithm / key combinations.
        const threw = (fn) => { try { fn(); return false; } catch { return true; } };
        const xKey = generateKeyPairSync('x25519');

        return {
          nodeRsaSha256, nodeRsaAlias, nodeRsaSha1, nodeRsaBad, nodeRsaShort,
          nodePssDigest, nodePssMax,
          nodeP256Der, nodeP256P1363, nodeP384Der, nodeP384P1363,
          nodeEd, nodeEdUndef, nodeEdBad,
          rtRsaPss, rtP256, rtP384, rtEd,
          edWithDigestThrows: threw(() => sign('sha256', msg, edPriv)),
          x25519SignThrows: threw(() => sign(null, msg, xKey.privateKey)),
          badDsaEncodingThrows: threw(() => sign('sha256', msg, { key: p256Priv, dsaEncoding: 'bogus' })),
        };
        "#,
    );
    assert_eq!(v["nodeRsaSha256"], true);
    assert_eq!(v["nodeRsaAlias"], true);
    assert_eq!(v["nodeRsaSha1"], true);
    assert_eq!(v["nodeRsaBad"], false);
    assert_eq!(v["nodeRsaShort"], false);
    assert_eq!(v["nodePssDigest"], true);
    assert_eq!(v["nodePssMax"], true);
    assert_eq!(v["nodeP256Der"], true);
    assert_eq!(v["nodeP256P1363"], true);
    assert_eq!(v["nodeP384Der"], true);
    assert_eq!(v["nodeP384P1363"], true);
    assert_eq!(v["nodeEd"], true);
    assert_eq!(v["nodeEdUndef"], true);
    assert_eq!(v["nodeEdBad"], false);
    assert_eq!(v["rtRsaPss"], true);
    assert_eq!(v["rtP256"], true);
    assert_eq!(v["rtP384"], true);
    assert_eq!(v["rtEd"], true);
    assert_eq!(v["edWithDigestThrows"], true);
    assert_eq!(v["x25519SignThrows"], true);
    assert_eq!(v["badDsaEncodingThrows"], true);
}
