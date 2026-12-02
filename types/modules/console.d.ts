// node:console: the global console's methods as named exports, and the console as default.
// There is no `Console` class.

declare module "node:console" {
    export var log: Console["log"];
    export var info: Console["info"];
    export var debug: Console["debug"];
    export var warn: Console["warn"];
    export var error: Console["error"];
    export var trace: Console["trace"];
    export var dir: Console["dir"];
    export var assert: Console["assert"];
    export var clear: Console["clear"];
    export var time: Console["time"];
    export var timeEnd: Console["timeEnd"];
    /** The global console object. */
    const console: Console;
    export default console;
}

declare module "console" {
    export * from "node:console";
    export { default } from "node:console";
}
