// Type-level usage of node:net, node:http, node:https, node:dns(/promises), node:tls,
// node:worker_threads and the isIP globals. Type-checked only, never run.

import net, { createServer as createNetServer, Socket, Stream, type AddressInfo } from "node:net";
import * as bareNet from "net";
import http, { type IncomingMessage, type ServerResponse } from "node:http";
import * as bareHttp from "http";
import https from "node:https";
import dns from "node:dns";
import * as dnsPromises from "node:dns/promises";
import bareDnsPromises from "dns/promises";
import tls from "node:tls";
import { MessageChannel, Worker, isMainThread, receiveMessageOnPort, workerData } from "node:worker_threads";
import bareWorkers from "worker_threads";

// ---- globals
const family: 0 | 4 | 6 = isIP("127.0.0.1");
const v4: boolean = isIPv4("10.0.0.1");
const v6: boolean = isIPv6("::1");
const sameIsIP: typeof isIP = net.isIP;
void [family, v4, v6, sameIsIP];

// ---- net
const tcp = createNetServer((socket: Socket) => {
  socket.setNoDelay().setKeepAlive(true, 1000).setTimeout(5000);
  socket.on("data", (chunk: Buffer) => {
    socket.write(chunk);
  });
  socket.on("close", (hadError: boolean) => void hadError);
  const remote: string | undefined = socket.remoteAddress;
  void remote;
});
tcp.listen(0, "127.0.0.1", () => {
  const where = tcp.address();
  if (where !== null && typeof where !== "string") {
    const port: number = (where satisfies AddressInfo).port;
    const client = net.connect({ port, host: "127.0.0.1" }, () => client.end("hi"));
    client.once("connect", () => {});
  }
});
tcp.listen("/tmp/xmas.sock");
tcp.getConnections((error, count: number) => void [error, count]);
const viaBare: bareNet.Socket = bareNet.createConnection(80, "example.com");
const sameClass: typeof Socket = Stream;
void [viaBare, sameClass];
// Would throw ENOTSUP at runtime: a Socket over an existing fd.
new net.Socket({ fd: 3 });
// @ts-expect-error net has no BlockList in Xmas.JS
net.BlockList;

// ---- http server
const server = http.createServer(async (req: IncomingMessage, res: ServerResponse) => {
  const parts: Buffer[] = [];
  for await (const chunk of req) parts.push(chunk);
  const body = Buffer.concat(parts).toString();
  const agent: string | undefined = req.headers["user-agent"];
  res.writeHead(200, { "content-type": "text/plain", "set-cookie": ["a=1", "b=2"] }).end(`${req.method} ${req.url} ${body} ${agent}`);
});
server.listen(8080, () => {
  const address = server.address();
  if (address) console.log(address.port);
});
server.on("request", (_req, res) => {
  res.setHeader("x-n", 1);
  res.flushHeaders();
  const ok: boolean = res.write("data: hi\n\n");
  void ok;
});
const codes: string | undefined = http.STATUS_CODES[404];
const methods: string[] = bareHttp.METHODS;
const maxHeader: number = http.maxHeaderSize;
void [codes, methods, maxHeader];

// ---- http client
const req = http.request({ hostname: "example.com", port: 80, path: "/", method: "POST", headers: { "x-a": "1" } }, (res) => {
  const status: number | undefined = res.statusCode;
  res.on("data", (chunk: Buffer) => void chunk);
  void status;
});
req.on("error", (error: Error) => void error);
req.end(JSON.stringify({ a: 1 }));
http.get("http://example.com/", (res) => res.resume());
// @ts-expect-error node:http has no (url, options, callback) form in Xmas.JS
http.request("http://example.com/", { method: "POST" }, () => {});

// ---- https
https.get("https://example.com/", { headers: { accept: "text/html" } }, (res) => res.resume());
https.request({ protocol: "https:", hostname: "example.com", path: "/" }).end();
const pool = new https.Agent({ keepAlive: true });
const keep: number = pool.maxSockets + https.globalAgent.maxSockets;
void keep;
https.request({ hostname: "127.0.0.1", rejectUnauthorized: false }).end();
https.request({ hostname: "127.0.0.1", ca: ["-----BEGIN CERTIFICATE-----"] }).end();
const secure = https.createServer({ key: "pem", cert: new Uint8Array(0) }, (req, res) => {
  res.end(req.url);
});
secure.listen(0, () => console.log(secure.address()?.port, secure instanceof https.Server));
// @ts-expect-error key and cert are required
https.createServer({});

// ---- dns
dns.lookup("example.com", (error, address) => {
  if (error === null) console.log(address.address, address.family);
});
dns.lookup("example.com", { all: true }, (_error, addresses) => addresses.map((entry) => entry.address));
dns.resolve4("example.com", (_error, addresses: string[]) => void addresses);
async function lookups(): Promise<void> {
  const first: dnsPromises.LookupAddress = await dnsPromises.lookup("example.com", 4);
  const all: dnsPromises.LookupAddress[] = await bareDnsPromises.lookup("example.com", { all: true });
  const aaaa: string[] = await dnsPromises.resolve("example.com", "AAAA");
  const noCallback: string[] = await dns.resolve6("example.com");
  void [first, all, aaaa, noCallback];
  // @ts-expect-error MX records are not supported
  await dnsPromises.resolve("example.com", "MX");
  // @ts-expect-error no reverse lookups
  dnsPromises.reverse("1.1.1.1");
}
void lookups;

// ---- tls: every constructor and connect throws ENOTSUP at runtime.
const min: "TLSv1.2" = tls.DEFAULT_MIN_VERSION;
const roots: readonly string[] = tls.rootCertificates;
void [min, roots];
function tlsRefusals(): void {
  tls.connect(443, "example.com"); // throws ENOTSUP
}
void tlsRefusals;

// ---- worker_threads
const { port1, port2 } = new MessageChannel();
port2.on("message", (event) => console.log(event.data));
port2.onmessage = (event) => void event.target;
port1.postMessage({ hello: "world" });
port1.close();
const main: boolean = isMainThread;
const nothing = receiveMessageOnPort(port2);
const parent = bareWorkers.parentPort;
parent?.on("message", (value) => parent.postMessage(value));
void [main, nothing, parent, workerData];
async function startWorker(): Promise<void> {
  const worker = new Worker(new URL("file:///tmp/worker.ts"), { workerData: { stop: new SharedArrayBuffer(4) } });
  worker.on("message", (value) => void value);
  worker.on("exit", (code: number) => void code);
  worker.postMessage({ type: "sync" });
  const code: number = await worker.terminate();
  void code;
}
void startWorker;
