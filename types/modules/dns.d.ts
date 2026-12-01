// node:dns and node:dns/promises: name-to-address lookups over the platform resolver (getaddrinfo).
// Only A and AAAA answers exist: no MX, TXT, SRV, CNAME, NAPTR or reverse lookups.
// Implementation: runtime/js/dns.js, runtime/src/modules/dns.rs.

declare module "node:dns/promises" {
  /** One resolved address. */
  interface LookupAddress {
    address: string;
    family: 4 | 6;
  }

  interface LookupOptions {
    /** `4` or `6` to ask for one family; anything else (default `0`) means either. */
    family?: number;
    /** `true` to get every address instead of the first. */
    all?: boolean;
  }

  interface LookupAllOptions extends LookupOptions {
    all: true;
  }

  /**
   * The error a failed lookup rejects with: `code` is the resolver's (`ENOTFOUND` when there is
   * no address, otherwise e.g. `EAI_AGAIN`, `EAI_FAIL`), `syscall` is `"getaddrinfo"`.
   */
  interface DnsError extends Error {
    code: string;
    hostname: string;
    syscall: "getaddrinfo";
  }

  /** The record types `resolve` answers. Any other type rejects with code `ENOTSUP`. */
  type ResolveRecordType = "A" | "AAAA";

  /**
   * Resolves `hostname` with the platform resolver. A number for `options` is the family.
   * Returns the first address, or all of them with `{ all: true }`.
   */
  function lookup(hostname: string, options: LookupAllOptions): Promise<LookupAddress[]>;
  function lookup(hostname: string, options?: number | LookupOptions): Promise<LookupAddress>;
  function lookup(hostname: string, options: number | LookupOptions): Promise<LookupAddress | LookupAddress[]>;

  /**
   * The addresses of `hostname` for `rrtype` (default `"A"`; case-insensitive). Any type other
   * than A or AAAA rejects with an `Error` whose code is `ENOTSUP`. Answers come from
   * getaddrinfo, not from a DNS query, so /etc/hosts entries count.
   */
  function resolve(hostname: string, rrtype?: ResolveRecordType): Promise<string[]>;
  /** The IPv4 addresses of `hostname`. Rejects with `ENOTFOUND` when there are none. */
  function resolve4(hostname: string): Promise<string[]>;
  /** The IPv6 addresses of `hostname`. Rejects with `ENOTFOUND` when there are none. */
  function resolve6(hostname: string): Promise<string[]>;

  const dnsPromises: typeof import("node:dns/promises");
  export default dnsPromises;

  export {
    LookupAddress,
    LookupOptions,
    LookupAllOptions,
    DnsError,
    ResolveRecordType,
    lookup,
    resolve,
    resolve4,
    resolve6,
  };
}

declare module "dns/promises" {
  export * from "node:dns/promises";
  export { default } from "node:dns/promises";
}

declare module "node:dns" {
  import type {
    DnsError,
    LookupAddress,
    LookupAllOptions,
    LookupOptions,
    ResolveRecordType,
  } from "node:dns/promises";

  /**
   * Like Node's `dns.lookup`, except that the callback gets one result value instead of
   * `(err, address, family)`: the `{ address, family }` object, or the array with
   * `{ all: true }`. The callback runs on a later microtask. Without a callback the call returns
   * the `node:dns/promises` promise instead.
   */
  function lookup(hostname: string, callback: (error: DnsError | null, address: LookupAddress) => void): void;
  function lookup(
    hostname: string,
    options: LookupAllOptions,
    callback: (error: DnsError | null, addresses: LookupAddress[]) => void,
  ): void;
  function lookup(
    hostname: string,
    options: number | LookupOptions,
    callback: (error: DnsError | null, address: LookupAddress) => void,
  ): void;
  function lookup(hostname: string, options: LookupAllOptions): Promise<LookupAddress[]>;
  function lookup(hostname: string, options?: number | LookupOptions): Promise<LookupAddress>;

  /**
   * A and AAAA only (default A); any other `rrtype` calls back with an `ENOTSUP` error.
   * Without a callback, returns a promise.
   */
  function resolve(hostname: string, callback: (error: Error | null, addresses: string[]) => void): void;
  function resolve(
    hostname: string,
    rrtype: ResolveRecordType,
    callback: (error: Error | null, addresses: string[]) => void,
  ): void;
  function resolve(hostname: string, rrtype?: ResolveRecordType): Promise<string[]>;

  /** IPv4 addresses of `hostname`. Without a callback, returns a promise. */
  function resolve4(hostname: string, callback: (error: DnsError | null, addresses: string[]) => void): void;
  function resolve4(hostname: string): Promise<string[]>;

  /** IPv6 addresses of `hostname`. Without a callback, returns a promise. */
  function resolve6(hostname: string, callback: (error: DnsError | null, addresses: string[]) => void): void;
  function resolve6(hostname: string): Promise<string[]>;

  const dns: typeof import("node:dns");
  export default dns;

  export type { DnsError, LookupAddress, LookupAllOptions, LookupOptions, ResolveRecordType } from "node:dns/promises";
  export { lookup, resolve, resolve4, resolve6 };
}

declare module "dns" {
  export * from "node:dns";
  export { default } from "node:dns";
}
