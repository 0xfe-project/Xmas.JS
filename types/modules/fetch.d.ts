// node:fetch / fetch -- the fetch API as a module (the same objects as the globals), and
// node:blob / blob, which exports Blob alone.

/** fetch, Headers, Request, Response, FormData, File and Blob: the very globals, as a module. */
declare module "node:fetch" {
    /** The global fetch(). */
    export var fetch: typeof globalThis.fetch;
    /** The global Headers. */
    export var Headers: typeof globalThis.Headers;
    export type Headers = globalThis.Headers;
    /** The global Request. */
    export var Request: typeof globalThis.Request;
    export type Request = globalThis.Request;
    /** The global Response. */
    export var Response: typeof globalThis.Response;
    export type Response = globalThis.Response;
    /** The global FormData. */
    export var FormData: typeof globalThis.FormData;
    export type FormData = globalThis.FormData;
    /** The global File. */
    export var File: typeof globalThis.File;
    export type File = globalThis.File;
    /** The global Blob. */
    export var Blob: typeof globalThis.Blob;
    export type Blob = globalThis.Blob;

    export type HeadersInit = globalThis.HeadersInit;
    export type BodyInit = globalThis.BodyInit;
    export type RequestInfo = globalThis.RequestInfo;
    export type RequestInit = globalThis.RequestInit;
    export type ResponseInit = globalThis.ResponseInit;
    export type RequestRedirect = globalThis.RequestRedirect;
    export type FormDataEntryValue = globalThis.FormDataEntryValue;
}

declare module "fetch" {
    export * from "node:fetch";
}

/** Blob alone (registered by the buffer module). */
declare module "node:blob" {
    /** The global Blob. */
    export var Blob: typeof globalThis.Blob;
    export type Blob = globalThis.Blob;
    export type BlobPart = globalThis.BlobPart;
    export type BlobPropertyBag = globalThis.BlobPropertyBag;
}

declare module "blob" {
    export * from "node:blob";
}
