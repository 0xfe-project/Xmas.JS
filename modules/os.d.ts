// node:os and os.
//
// Xmas.JS's os module reports the realm, not the machine: nothing here asks the kernel. Names and
// shapes are Node's; the numbers are the runtime's own (see each function). Values that do not
// change (platform, homedir, cpu count, ...) are read once when the realm starts.

declare module "node:os" {
    /** One entry of `os.cpus()`. In Xmas.JS `model` is `""`, `speed` is 0 and every time is 0. */
    export interface CpuInfo {
        model: string;
        speed: number;
        times: {
            user: number;
            nice: number;
            sys: number;
            idle: number;
            irq: number;
        };
    }

    interface NetworkInterfaceBase {
        address: string;
        netmask: string;
        /** The link-layer address, read from sysfs on Linux; `null` where the host does not publish one. */
        mac: string | null;
        internal: boolean;
        /** `address/prefix`, with the prefix length the kernel reports. */
        cidr: string;
    }

    export interface NetworkInterfaceInfoIPv4 extends NetworkInterfaceBase {
        family: "IPv4";
        scopeid?: undefined;
    }

    export interface NetworkInterfaceInfoIPv6 extends NetworkInterfaceBase {
        family: "IPv6";
        /** Always 0: the zone id is not reported. */
        scopeid: number;
    }

    export type NetworkInterfaceInfo = NetworkInterfaceInfoIPv4 | NetworkInterfaceInfoIPv6;

    /** What `os.userInfo()` returns. */
    export interface UserInfo {
        /** Always -1: the runtime does not disclose user ids. */
        uid: number;
        /** Always -1: the runtime does not disclose group ids. */
        gid: number;
        /** From `USER`, `USERNAME` or `LOGNAME` in the environment; `""` when none is set. */
        username: string;
        /** From `HOME` or `USERPROFILE`; `""` when neither is set. */
        homedir: string;
        /** From `SHELL` or `COMSPEC`; `null` when neither is set. */
        shell: string | null;
    }

    /** The operating system Xmas.JS was built for, as Node spells it (`"linux"`, `"darwin"`, `"win32"`, ...). */
    export function platform(): string;
    /** The CPU architecture Xmas.JS was built for, as Node spells it (`"x64"`, `"arm64"`, ...). */
    export function arch(): string;
    /** Always `"XmasJS"`: the runtime does not disclose the kernel name. */
    export function type(): string;
    /** The Xmas.JS runtime version, not the kernel release. */
    export function release(): string;
    /** The host operating system version string (uname version on Unix, Windows OS version on Windows). */
    export function version(): string;
    /**
     * The target architecture, known at compile time, in Node's `arch()` spelling (`"x64"`,
     * `"arm64"`), not uname's (`"x86_64"`, `"aarch64"`) as Node reports it.
     */
    export function machine(): string;
    /** Always `""`: the hostname is not disclosed. */
    export function hostname(): string;
    /** `HOME` (or `USERPROFILE`) from the realm's environment snapshot; `""` when unset. */
    export function homedir(): string;
    /** `TMPDIR`/`TEMP`/`TMP` from the environment, falling back to the platform default. */
    export function tmpdir(): string;
    /** `"LE"` or `"BE"`, measured in JS. */
    export function endianness(): "BE" | "LE";
    /** One entry per available thread, with an empty model and zeroed speed and times. */
    export function cpus(): CpuInfo[];
    /** The number of threads the scheduler reports (`std::thread::available_parallelism`). */
    export function availableParallelism(): number;
    /** This realm's heap cap in bytes (64 MiB by default), not the machine's memory. */
    export function totalmem(): number;
    /** The realm's heap cap minus what the engine has reserved, in bytes. */
    export function freemem(): number;
    /** Seconds since this realm's clock started, not since the machine booted. */
    export function uptime(): number;
    /** Always `[0, 0, 0]`. */
    export function loadavg(): number[];
    /** The host's network interfaces, keyed by name, one entry per address. */
    export function networkInterfaces(): Record<string, NetworkInterfaceInfo[]>;
    /**
     * The user, from the environment; `uid` and `gid` are always -1. Node's `options.encoding`
     * is not supported (the argument is ignored).
     */
    export function userInfo(options?: { encoding?: "utf8" | "utf-8" }): UserInfo;
    /** The line ending of the target platform: `"\n"`, or `"\r\n"` on Windows. */
    export const EOL: string;
    /**
     * `signals` maps signal names to the host's numbers (on Windows only SIGHUP, SIGINT, SIGILL,
     * SIGABRT, SIGFPE, SIGKILL, SIGSEGV and SIGTERM). `errno` and `priority` are empty objects.
     */
    export const constants: {
        readonly signals: Readonly<Record<string, number>>;
        readonly errno: Readonly<Record<string, number>>;
        readonly priority: Readonly<Record<string, number>>;
    };

    /**
     * The module object. It also carries `devNull` (`"/dev/null"`, or `"\\\\.\\nul"` on Windows),
     * which is not a named export.
     */
    const os: typeof import("node:os") & { readonly devNull: string };
    export default os;
}

declare module "os" {
    export * from "node:os";
    export { default } from "node:os";
}
