// The bare spellings the other usage files do not reach. Every name the runtime registers is
// imported by at least one file under src/ (the node: form and the bare form are both modules).
import { channel } from "diagnostics_channel";
import { lookup } from "dns";
import { get } from "https";
import { join as posixJoin } from "node:path/posix";
import { join as winJoin, sep } from "path/win32";
import { DEFAULT_MIN_VERSION } from "tls";
import { isatty } from "tty";

channel("app:request").publish({ id: 1 });
const looked: Promise<unknown> = lookup("localhost");
get("https://example.com", (response) => response.on("data", () => {}));
const joined: string = posixJoin("a", "b") + winJoin("c", "d") + sep;
const minimum: string = DEFAULT_MIN_VERSION;
const terminal: boolean = isatty(1);
void looked; void joined; void minimum; void terminal;
