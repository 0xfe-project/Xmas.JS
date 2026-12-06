// xmas:pty — POSIX pseudo-terminal support (runtime/js/pty.js, src/modules/pty.rs).

declare module "xmas:pty" {
    /** Options for {@link spawn}. */
    export interface PtyOptions {
        cwd?: string;
        env?: Record<string, string | undefined>;
        cols?: number;
        rows?: number;
    }

    /** Exit details resolved by {@link Pty.exited}. */
    export interface PtyExit {
        code: number | null;
        signal: number | null;
    }

    /** A running process attached to a pseudo-terminal. */
    export interface Pty {
        readonly pid: number;
        /** Write UTF-8 text or raw bytes to the PTY master. */
        write(data: string | Uint8Array): void;
        /** Update the PTY window dimensions (`TIOCSWINSZ`). */
        resize(cols: number, rows: number): void;
        /** Send a signal (`SIGTERM` by default) to the child process. */
        kill(signal?: string | number): void;
        /** Close the master side of the PTY (delivering `SIGHUP`). */
        close(): void;
        /** Subscribe to chunks emitted by the PTY; returns an unsubscribe function. */
        onData(listener: (data: Uint8Array) => void): () => void;
        /** Resolves after the child exits and all buffered PTY output has been delivered. */
        readonly exited: Promise<PtyExit>;
    }

    /**
     * Spawn `file` attached to a fresh POSIX pseudo-terminal.
     * Throws on non-POSIX targets (Windows uses ConPTY via `node-pty`).
     */
    export function spawn(file: string, args?: string[], options?: PtyOptions): Pty;

    const pty: { spawn: typeof spawn };
    export default pty;
}
