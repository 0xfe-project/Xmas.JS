//! Web Crypto: `crypto.subtle` (digest, HMAC) and the shape of Crypto / SubtleCrypto / CryptoKey.
//! Expected values are what Node 22 prints for the same calls.

use xmas_runtime::testkit::Harness;

fn idle(h: &mut Harness) {
    xmas_runtime::host::block_on(async { h.driver().run_until_idle().await }).unwrap();
}

/// Runs `body` inside an async function and stores its result (or the error's `name: message`)
/// in `globalThis.out`.
fn run(h: &mut Harness, body: &str) -> String {
    h.eval(&format!(
        "globalThis.out = 'pending';
         const hex = (buffer) => Array.from(new Uint8Array(buffer), (b) => b.toString(16).padStart(2, '0')).join('');
         const utf8 = (text) => new TextEncoder().encode(text);
         (async () => {{ {body} }})().then(
           (value) => {{ globalThis.out = String(value); }},
           (error) => {{ globalThis.out = 'threw ' + error.name + ': ' + error.message; }});"
    ))
    .unwrap_or_else(|error| panic!("{error}"));
    idle(h);
    h.expect_text("out")
}

#[test]
fn digest_matches_node_for_known_vectors() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const lines = [];
         for (const alg of ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512'])
           for (const text of ['', 'abc'])
             lines.push(alg + ' ' + JSON.stringify(text) + ' ' + hex(await crypto.subtle.digest(alg, utf8(text))));
         return lines.join('\\n');",
    );
    assert_eq!(
        out,
        concat!(
            "SHA-1 \"\" da39a3ee5e6b4b0d3255bfef95601890afd80709\n",
            "SHA-1 \"abc\" a9993e364706816aba3e25717850c26c9cd0d89d\n",
            "SHA-256 \"\" e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n",
            "SHA-256 \"abc\" ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n",
            "SHA-384 \"\" 38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b\n",
            "SHA-384 \"abc\" cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7\n",
            "SHA-512 \"\" cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e\n",
            "SHA-512 \"abc\" ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        )
    );
}

#[test]
fn digest_returns_a_promise_of_an_array_buffer() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const pending = crypto.subtle.digest('SHA-256', new Uint8Array(0));
         const result = await pending;
         return [pending instanceof Promise, result instanceof ArrayBuffer, result.byteLength].join(',');",
    );
    assert_eq!(out, "true,true,32");
}

#[test]
fn digest_accepts_names_in_any_case_and_as_objects() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const forms = ['sha-256', 'Sha-256', { name: 'SHA-256' }, { name: 'sha-256', extra: 1 }];
         const results = [];
         for (const form of forms) results.push(hex(await crypto.subtle.digest(form, utf8('abc'))));
         return new Set(results).size + ' ' + results[0];",
    );
    assert_eq!(
        out,
        "1 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn digest_reads_only_the_viewed_bytes() {
    let mut h = Harness::with_modules();
    // 'abc' sits at offset 3 of a larger buffer; each view kind must hash just those bytes.
    let out = run(
        &mut h,
        "const backing = new Uint8Array([120, 120, 120, 97, 98, 99, 121, 121]);
         const views = [
           backing.subarray(3, 6),
           new DataView(backing.buffer, 3, 3),
           new Uint8Array(backing.buffer, 3, 3),
           Buffer.from(backing.buffer, 3, 3),
           backing.buffer.slice(3, 6),
         ];
         const results = [];
         for (const view of views) results.push(hex(await crypto.subtle.digest('SHA-1', view)));
         // A wider element type with an offset: Uint16Array over bytes 2..6.
         const wide = new Uint16Array(backing.buffer, 2, 2);
         results.push(hex(await crypto.subtle.digest('SHA-1', wide)) === hex(await crypto.subtle.digest('SHA-1', new Uint8Array([120, 97, 98, 99]))));
         return results.join(',');",
    );
    let abc = "a9993e364706816aba3e25717850c26c9cd0d89d";
    assert_eq!(out, format!("{abc},{abc},{abc},{abc},{abc},true"));
}

#[test]
fn digest_rejects_unsupported_algorithms_and_bad_data() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const outcomes = [];
         const attempt = async (alg, data) => {
           try { await crypto.subtle.digest(alg, data); outcomes.push('resolved'); }
           catch (error) { outcomes.push(error.name + (error instanceof DOMException ? '/dom' : '')); }
         };
         await attempt('MD5', new Uint8Array(1));
         await attempt('SHA-224', new Uint8Array(1));
         await attempt('HMAC', new Uint8Array(1));
         await attempt({ name: 'nope' }, new Uint8Array(1));
         await attempt({}, new Uint8Array(1));
         await attempt('SHA-256', 'a string');
         await attempt('SHA-256', [1, 2, 3]);
         // A rejection, not a synchronous throw.
         const p = crypto.subtle.digest('MD5', new Uint8Array(1));
         outcomes.push(p instanceof Promise);
         p.catch(() => {});
         return outcomes.join(',');",
    );
    assert_eq!(
        out,
        "NotSupportedError/dom,NotSupportedError/dom,NotSupportedError/dom,NotSupportedError/dom,TypeError,TypeError,TypeError,true"
    );
}

#[test]
fn unimplemented_methods_reject_with_not_supported() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const names = ['encrypt', 'decrypt', 'deriveBits', 'deriveKey', 'wrapKey', 'unwrapKey'];
         const outcomes = [];
         for (const name of names) {
           const fn = crypto.subtle[name];
           try { await fn.call(crypto.subtle, 'AES-GCM'); outcomes.push(name + ':resolved'); }
           catch (error) { outcomes.push(typeof fn + ':' + (error instanceof DOMException) + ':' + error.name); }
         }
         try { await crypto.subtle.importKey('raw', new Uint8Array(16), 'AES-GCM', false, ['encrypt']); }
         catch (error) { outcomes.push('importKey:' + error.name); }
         try { await crypto.subtle.importKey('spki', new Uint8Array(16), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']); }
         catch (error) { outcomes.push('spki:' + error.name); }
         return outcomes.join(',');",
    );
    assert_eq!(
        out,
        [
            "function:true:NotSupportedError",
            "function:true:NotSupportedError",
            "function:true:NotSupportedError",
            "function:true:NotSupportedError",
            "function:true:NotSupportedError",
            "function:true:NotSupportedError",
            "importKey:NotSupportedError",
            "spki:NotSupportedError",
        ]
        .join(",")
    );
}

#[test]
fn subtle_and_crypto_have_the_spec_shape() {
    let mut h = Harness::with_modules();
    h.module(
        "webcrypto-shape",
        "import nodeCrypto, { webcrypto, subtle } from 'node:crypto';
         const tryNew = (C) => { try { new C(); return 'constructed'; } catch (error) { return error.name; } };
         const proto = Object.getOwnPropertyDescriptor(Crypto.prototype, 'subtle');
         globalThis.shape = [
           crypto.subtle instanceof SubtleCrypto,
           crypto instanceof Crypto,
           webcrypto instanceof Crypto,
           webcrypto.subtle === crypto.subtle,
           nodeCrypto.webcrypto.subtle === crypto.subtle,
           subtle === crypto.subtle,
           typeof proto.get,
           tryNew(SubtleCrypto),
           tryNew(Crypto),
           tryNew(CryptoKey),
           Object.prototype.toString.call(crypto.subtle),
           crypto.subtle.digest.length,
           crypto.subtle.importKey.length,
           typeof webcrypto.getRandomValues,
           /^[0-9a-f-]{36}$/.test(webcrypto.randomUUID()),
           webcrypto.getRandomValues(new Uint8Array(4)).length,
           Object.keys(SubtleCrypto.prototype).sort().join('|'),
         ].join(',');",
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        h.expect_text("shape"),
        "true,true,true,true,true,true,function,TypeError,TypeError,TypeError,[object SubtleCrypto],2,5,function,true,4,\
         decrypt|deriveBits|deriveKey|digest|encrypt|exportKey|generateKey|importKey|sign|unwrapKey|verify|wrapKey"
    );
}

#[test]
fn hmac_sign_and_verify_match_node() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const key = await crypto.subtle.importKey('raw', utf8('key'), { name: 'hmac', hash: 'sha-256' }, true, ['sign', 'verify']);
         const sig = await crypto.subtle.sign('HMAC', key, utf8('abc'));
         const ok = await crypto.subtle.verify({ name: 'HMAC' }, key, sig, utf8('abc'));
         const bad = await crypto.subtle.verify('HMAC', key, sig, utf8('abd'));
         const jwk = await crypto.subtle.exportKey('jwk', key);
         const raw = new TextDecoder().decode(await crypto.subtle.exportKey('raw', key));
         return [hex(sig), ok, bad, key instanceof CryptoKey, key.type, key.algorithm.name,
                 key.algorithm.hash.name, key.algorithm.length, key.usages.join('|'),
                 jwk.kty, jwk.k, jwk.alg, raw].join(',');",
    );
    assert_eq!(
        out,
        "9c196e32dc0175f86f4b1cb89289d6619de6bee699e4c378e68309ed97a1a6ab,true,false,true,secret,HMAC,SHA-256,24,sign|verify,oct,a2V5,HS256,key"
    );
}

#[test]
fn hmac_keys_enforce_usages_and_extractability() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const outcomes = [];
         const signOnly = await crypto.subtle.importKey('raw', utf8('k'), { name: 'HMAC', hash: 'SHA-1' }, false, ['sign']);
         try { await crypto.subtle.verify('HMAC', signOnly, new Uint8Array(20), utf8('x')); } catch (e) { outcomes.push(e.name); }
         try { await crypto.subtle.exportKey('raw', signOnly); } catch (e) { outcomes.push(e.name); }
         try { await crypto.subtle.importKey('raw', utf8('k'), { name: 'HMAC', hash: 'SHA-1' }, false, ['encrypt']); } catch (e) { outcomes.push(e.name); }
         try { await crypto.subtle.importKey('raw', utf8('k'), { name: 'HMAC' }, false, ['sign']); } catch (e) { outcomes.push(e.name); }
         const generated = await crypto.subtle.generateKey({ name: 'HMAC', hash: 'SHA-512' }, true, ['sign']);
         outcomes.push(generated.algorithm.length, (await crypto.subtle.exportKey('raw', generated)).byteLength);
         outcomes.push((await crypto.subtle.sign('HMAC', generated, utf8('x'))).byteLength);
         return outcomes.join(',');",
    );
    assert_eq!(
        out,
        "InvalidAccessError,InvalidAccessError,SyntaxError,TypeError,1024,128,64"
    );
}

/// The PKCE S256 flow pkce-challenge (and the MCP SDK's OAuth client through it) runs: random
/// verifier from getRandomValues, challenge = base64url(SHA-256(verifier)). The code below is
/// pkce-challenge 5.0's, with its `crypto` lookup (`globalThis.crypto?.webcrypto ?? globalThis.crypto`).
#[test]
fn pkce_s256_challenge_round_trips() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const webcrypto = globalThis.crypto?.webcrypto ?? globalThis.crypto;
         function getRandomValues(size) { return webcrypto.getRandomValues(new Uint8Array(size)); }
         function random(size) {
           const mask = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~';
           const evenDistCutoff = Math.pow(2, 8) - Math.pow(2, 8) % mask.length;
           let result = '';
           while (result.length < size) {
             const randomBytes = getRandomValues(size - result.length);
             for (const randomByte of randomBytes) if (randomByte < evenDistCutoff) result += mask[randomByte % mask.length];
           }
           return result;
         }
         async function generateChallenge(code_verifier) {
           const buffer = await webcrypto.subtle.digest('SHA-256', new TextEncoder().encode(code_verifier));
           return btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/\\//g, '_').replace(/\\+/g, '-').replace(/=/g, '');
         }
         async function pkceChallenge(length = 43) {
           const verifier = random(length);
           return { code_verifier: verifier, code_challenge: await generateChallenge(verifier) };
         }
         async function verifyChallenge(code_verifier, expectedChallenge) {
           return (await generateChallenge(code_verifier)) === expectedChallenge;
         }
         const { code_verifier, code_challenge } = await pkceChallenge(128);
         // RFC 7636 appendix B.
         const rfc = await generateChallenge('dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk');
         return [code_verifier.length, code_challenge.length, await verifyChallenge(code_verifier, code_challenge),
                 await verifyChallenge(code_verifier + 'x', code_challenge), rfc].join(',');",
    );
    assert_eq!(
        out,
        "128,43,true,false,E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}
