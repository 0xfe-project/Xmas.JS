# node:https

`node:https` is `node:http` with TLS on both sides, on rustls and the pure-Rust
rustls-rustcrypto provider (no OpenSSL, ring or aws-lc; nothing in C).

## Server

```js
import https from "node:https";
import { readFileSync } from "node:fs";

const server = https.createServer(
  { key: readFileSync("key.pem"), cert: readFileSync("cert.pem") },
  (req, res) => res.end("hello over TLS"),
);
server.listen(0, "127.0.0.1", () => console.log(server.address().port));
```

It is node:http's server (`js/http.js`, `src/modules/http.rs`): the same request parsing,
`IncomingMessage`, `ServerResponse`, keep-alive, `listen`/`address`/`close`. The only difference is
that every accepted connection is handshaken with a rustls acceptor before trillium reads it, and
`req.socket.encrypted` is `true`. A client that does not finish the handshake within 10 seconds is
dropped.

| Option | |
| --- | --- |
| `key` | Required. Unencrypted PEM: string, Buffer, or an array (the first key is used). |
| `cert` | Required. PEM certificate or chain, leaf first. Must belong to `key`. |
| `ca` | CAs client certificates are checked against. |
| `requestCert` | Ask clients for a certificate (needs `ca`). |
| `rejectUnauthorized` | With `requestCert`: `true` (default) refuses clients without a valid certificate; `false` lets them in. |

Key types the server can sign with: **RSA** (PKCS#1 or PKCS#8), **ECDSA P-256 and P-384** (SEC1 or
PKCS#8), **Ed25519** (PKCS#8). Anything else, an encrypted key, or a key that does not match the
certificate is an error thrown by `createServer`, not a handshake that fails later.

Protocols: TLS 1.2 and 1.3; ALPN advertises `http/1.1` only (the server does not speak h2).

Not supported, and throwing `ENOTSUP` when given: `pfx`, `passphrase`, `SNICallback`.
Ignored: `ciphers`, `ecdhCurve`, `honorCipherOrder`, `secureOptions`, `minVersion`/`maxVersion`,
`ALPNProtocols`, `sessionTimeout`, `ticketKeys`, `crl`, `dhparam`. There is no `setSecureContext`,
no `'secureConnection'` / `'tlsClientError'` / session events, and `node:tls` still has no
`createServer` or raw `TLSSocket`.

## Client

`https.request` / `https.get` go through fetch. Without TLS options a request uses the shared
client (the compiled-in webpki roots). These options, on the request or on its `agent.options`,
give it a client of its own (pooled per distinct set of options):

| Option | |
| --- | --- |
| `ca` | Trust these CAs instead of the web roots. |
| `cert`, `key` | A client certificate, presented when the server asks. |
| `rejectUnauthorized: false` | Accept any server certificate. The handshake signature is still checked. |

`pfx` and `passphrase` throw `ENOTSUP`; other TLS options are ignored.

## Tests

`tests/node_https.rs` starts servers on port 0 and requests them with the runtime's own
`https.request` (through `ca`, through `rejectUnauthorized: false`, and with a client
certificate), and once with `curl -k` when curl is installed. Its certificates are fixtures in
`tests/tls`, made by `tests/tls/generate.sh`.
