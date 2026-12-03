#!/bin/sh
# Regenerates the TLS fixtures node_https.rs uses. They are committed so the tests need neither
# openssl nor a certificate generator crate (rcgen would pull ring or aws-lc in, which is C).
# Valid for a century: a fixture that expires is a test that fails one day for no reason.
set -eu
cd "$(dirname "$0")"
DAYS=36500
SAN="subjectAltName=DNS:localhost,IP:127.0.0.1"

# A CA, and a server and a client certificate it issued: the `ca` paths.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days $DAYS \
  -subj "/CN=xmas test CA" -keyout ca.key -out ca.pem \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"

openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=localhost" \
  -keyout server.key -out server.csr
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days $DAYS \
  -extfile /dev/stdin -out server.pem <<EXT
$SAN
basicConstraints=critical,CA:FALSE
extendedKeyUsage=serverAuth
EXT

openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=xmas test client" \
  -keyout client.key -out client.csr
openssl x509 -req -in client.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days $DAYS \
  -extfile /dev/stdin -out client.pem <<EXT
basicConstraints=critical,CA:FALSE
extendedKeyUsage=clientAuth
EXT

# A self-signed RSA certificate (PKCS#1 key): the other key type a server signs with.
openssl req -x509 -newkey rsa:2048 -nodes -days $DAYS -subj "/CN=localhost" \
  -keyout rsa.pkcs8.key -out rsa.pem -addext "$SAN"
openssl rsa -in rsa.pkcs8.key -traditional -out rsa.key
rm rsa.pkcs8.key

rm -f ./*.csr ./*.srl
