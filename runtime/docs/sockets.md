# sockets

connect() from the WinterCG sockets proposal, spelled the way cloudflare:sockets
spells it, plus listen() for the accepting side and UDPSocket for the datagram
side. Three names, one module, importable under two specifiers: `sockets` and
`cloudflare:sockets` (there is no `node:` alias; this is not a Node module).

    import { connect, listen } from 'sockets';

    const server = listen({ hostname: '127.0.0.1', port: 0 });
    const { localPort } = await server.opened;

    const socket = connect({ hostname: '127.0.0.1', port: localPort });
    const peer = await server.accept();

    const writer = socket.writable.getWriter();
    await writer.write(new TextEncoder().encode('ping'));
    const { value } = await peer.readable.getReader().read();
    console.log(new TextDecoder().decode(value)); // ping

    await socket.close();
    await socket.closed;
    await peer.close();
    await server.close();

A Socket from connect() is readable, writable, opened, closed, close() and
startTls(). It is a plain object, not a class.

## Addresses

connect() and listen() take the same address object, one of:

- `{ hostname, port }` - TCP. hostname is resolved first (see below). port is an
  integer from 1 to 65535 for connect(), and from 0 to 65535 for listen(), where
  0 asks the kernel for a free one.
- `{ path }` - a Unix domain socket at that filesystem path. Unix only: on
  Windows the call is accepted and opened rejects with "named pipes are not
  supported on Windows yet".

Giving both path and hostname, or neither, is a TypeError at the call, as is a
port out of range. A string such as "host:port" is not accepted.

The second argument is an options object; the only option read is
`secureTransport`, and anything other than `'off'` (or leaving it out) is
refused with a TypeError. `allowHalfOpen` and the rest of the proposal's
options are not read.

## Why this and not node:net

node:net is here too (js/net.js), as an EventEmitter and Duplex on the same
native socket table, for code that was written against Node. This module is the
other door: what a script actually wants when it reaches for a socket is a
connection it can read and write bytes on, and that is what the WinterCG
proposal describes. Two web streams and two promises, no events, no hidden
state. node:tls resolves but refuses to connect; there is no node:dgram, and
UDPSocket below is the datagram answer instead.

## Shape

There is no socket object in Rust. A socket is an id, and js/sockets.js holds
the two web streams, the opened promise and the closed promise. Rust holds the
connection.

A read happens because a reader asked: the ReadableStream has a highWaterMark of
0, so pull runs when a read is pending and not before. A 16 KiB buffer is filled
by one read from the socket and handed over as an ArrayBuffer; nothing is copied
twice and nothing is buffered that nobody asked for. A write happens because a
writer wrote: the bytes are copied on the realm thread, because the engine is not
reachable from the task that does the writing, and the promise resolves when the
socket took them.

Both are gated on opened, so a write issued immediately after connect() waits for
the connection instead of failing.

A refused connection rejects opened, and the two streams then reject on use.
opened resolves with `{ remoteAddress, localAddress }`, the two ends of this
connection. Over TCP both are `"ip:port"` strings (`"127.0.0.1:8080"`); over a
Unix socket remoteAddress is the path and localAddress is the client's own path,
which is usually `""` because a connecting socket is unnamed.

writable.close() is a half close: the other side sees the end of the body and
whatever it still sends stays readable. socket.close() shuts both directions down
and resolves closed. Reaching the end of the readable side resolves closed as
well, so a script waiting on closed hears about a peer that hung up.

Name resolution is Tokio's, on a blocking thread, and every address the name
resolves to is tried in turn until one connects (or, for listen(), binds). That
is why there is no dns module underneath: one call to connect is the whole story.

startTls() returns a rejected promise (TypeError "startTls is not supported");
it does not throw.

## listen()

    import { listen } from 'sockets';

    const server = listen({ hostname: '127.0.0.1', port: 0 });
    const { localAddress, localPort } = await server.opened;
    console.log(`listening on ${localAddress}:${localPort}`);

    for (;;) {
      const connection = await server.accept();
      if (connection === null) break; // the listener was closed
      const writer = connection.writable.getWriter();
      await writer.write(new TextEncoder().encode('hello ' + connection.remoteAddress + '\n'));
      await connection.close();
      server.close(); // one connection is enough for this example
    }

A listener is accept(), opened, closed and close().

opened resolves once the address is bound: `{ localAddress, localPort }` for TCP,
with the address and the port as separate fields (localPort is the real one when
0 was asked for), and `{ localAddress }` for a path, where localAddress is the
path. A failed bind rejects opened. Binding a path removes whatever file is
already there first, so a socket file left behind by an earlier run does not
make the bind fail - and neither does any other file at that path.

accept() waits for the next connection and resolves with it, or with null once
the listener has been closed: a pending accept() is woken by close() and hears
null, which is what ends the loop above. An accepted connection is readable,
writable, remoteAddress, localAddress and close(). It has no opened (it is
already open), no closed and no startTls. Over TCP remoteAddress and localAddress
are `"ip:port"` strings; over a Unix socket remoteAddress is the peer's path, or
`"(unnamed)"` for the usual unnamed client, and localAddress is the listening
path.

The streams behave like a connect() socket's: a read is a pull, writable.close()
is a half close, and reaching the end of readable closes the connection.

server.close() stops accepting and resolves closed. Connections already
accepted stay open; each is closed on its own.

## UDPSocket

    import { UDPSocket } from 'sockets';

    // Two ends on localhost, each pointed at the other's port.
    const a = new UDPSocket({
      remoteAddress: '127.0.0.1', remotePort: 40002,
      localAddress: '127.0.0.1', localPort: 40001,
    });
    const b = new UDPSocket({
      remoteAddress: '127.0.0.1', remotePort: 40001,
      localAddress: '127.0.0.1', localPort: 40002,
    });
    await Promise.all([a.opened, b.opened]);

    await a.writable.getWriter().write(new TextEncoder().encode('question'));
    const { value } = await b.readable.getReader().read();
    console.log(new TextDecoder().decode(value)); // question

    await a.close();
    await b.close();

Note that the WinterCG proposal has no UDPSocket in it: it is TCP all the way
through, with one note saying datagram sockets would want message-oriented
streams. This is that note made real, in the same shape as connect(), because the
alternative was node:dgram and that is the API this runtime is not building.

Same members as a Socket: readable, writable, opened, closed, close(). No
startTls - there is no TLS for datagrams.

The options are remoteAddress and remotePort, plus optional localAddress and
localPort when something has to come from a known port. localPort is only used
together with localAddress: with no localAddress the socket binds the wildcard
address on port 0 and a localPort given on its own is ignored. opened resolves
with `{ localAddress, localPort }`, the address it actually bound, with
localPort as a number.

There is no connection to open, so connect() the syscall is done at bind time:
the kernel then drops datagrams from anyone but that peer, which is what a socket
with one remote end means. The flip side is that this is a client-shaped API.
Reading from whoever happens to send is not in it, and neither are broadcast,
multicast or the ttl knobs.

Message edges are kept. One read is one datagram, exactly as it arrived: no
reassembly, no coalescing, and an empty datagram is still a datagram rather than
an end of stream. One write is one datagram, and a chunk over 65507 bytes is
refused with a RangeError instead of being split, because splitting would invent
edges the caller did not ask for.

There is also no end of stream to send: writable.close() does nothing on the
wire, and socket.close() is what ends the readable side - it wakes a read that is
waiting and reports done. A datagram socket has no EOF of its own, so a pending
read hears about a close only when the socket says so.

## Cost

64 MiB each way over a socket on localhost, plus 16384 datagrams each way,
cargo run -p xmas-runtime --release --example sockets_bench on an M5:

    write through connect()    321.6 ms   199.0 MiB/s   19.63 us/4096B
    read through connect()      95.4 ms   670.7 MiB/s    5.82 us/4096B
    datagram write             409.0 ms    19.6 MiB/s   24.97 us/512B
    datagram out and back      178.8 ms    11.2 MiB/s   43.66 us/512B

Read chunks are 4 KiB here but the reader hands out 16 KiB at a time, so per host
call the two are the same number: about 20 us. That is the price of one round
trip through the event loop when a result has to come back from a thread that is
not the realm's, and it is the number to design against: a request that does one
read and one write pays it twice, and pay it a hundred times it shows. A datagram
costs a whole round trip on its own because there is nothing to amortize: 25 us to
send one, 44 us to send one and get the answer.

Which is also why the datagram benchmark sends one and waits for the reply. The
first version of it fired 16384 datagrams at the loop as fast as it could and then
waited for 16384 back; it hung, because the receive buffer overflowed and the
missing ones were never coming. On a lossy transport a benchmark that does not
pace itself measures the kernel's queue, not the runtime.

## Deliberate gaps

- No TLS. secureTransport other than 'off' is refused with a TypeError, and
  startTls() rejects. fetch has its own HTTPS client, using rustls.
- No Unix sockets on Windows, and no Windows named pipes: a `{ path }` address
  there rejects opened.
- connect() and listen() take an address object only. The proposal also allows
  a "host:port" string; that is a five line change if it is wanted.
- allowHalfOpen and the rest of the options are not read.
- UDPSocket has no listening side: it is bound to one remote end (see above).
- The Socket object is a plain object, not a class with getters. UDPSocket is a
  class, but its members are own properties set in the constructor.
