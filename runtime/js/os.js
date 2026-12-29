(function () {
  // sysfs publishes link-layer addresses on Linux; nothing else here reads them, and a placeholder
  // would be worse than null because callers use it to tell interfaces apart.
  const macs = {};
  const macOf = (name) => {
    if (name in macs) return macs[name];
    let mac = null;
    try {
      const text = __os_mac(name);
      if (typeof text === 'string' && text.length > 0) mac = text;
    } catch (error) {
      mac = null;
    }
    macs[name] = mac;
    return mac;
  };
  const facts = JSON.parse(__os_static());
  const cpus = [];
  for (let i = 0; i < facts.cpus; i += 1) {
    // Node reports a model and per-mode times per core; this runtime does not
    // have them, so they are empty and zeroed rather than invented.
    cpus.push({ model: '', speed: 0, times: { user: 0, nice: 0, sys: 0, idle: 0, irq: 0 } });
  }

  const os = {
    platform: () => facts.platform,
    arch: () => facts.arch,
    type: () => facts.type,
    release: () => facts.release,
    version: () => facts.version,
    machine: () => facts.machine,
    hostname: () => facts.hostname,
    homedir: () => facts.homedir,
    tmpdir: () => facts.tmpdir,
    endianness: () => (new Uint8Array(new Uint16Array([1]).buffer)[0] === 1 ? 'LE' : 'BE'),
    cpus: () => cpus.slice(),
    availableParallelism: () => facts.cpus,
    totalmem: () => __os_totalmem(),
    freemem: () => __os_freemem(),
    uptime: () => __os_uptime(),
    loadavg: () => JSON.parse(__os_loadavg()),
    // The shape Node returns: name -> array of entries. A second address on the same interface
    // becomes a second entry, and 'mac' is null where the host does not publish one.
    networkInterfaces: () => {
      const out = {};
      for (const entry of JSON.parse(__os_interfaces())) {
        const list = out[entry.name] || (out[entry.name] = []);
        list.push({
          address: entry.address,
          netmask: entry.netmask,
          family: entry.family,
          mac: macOf(entry.name),
          internal: entry.internal,
          cidr: entry.family === 'IPv4' ? entry.address + '/' + entry.prefix : entry.address + '/' + entry.prefix,
          scopeid: entry.family === 'IPv6' ? entry.scopeid : undefined,
        });
      }
      return out;
    },
    userInfo: () => ({
      uid: facts.uid,
      gid: facts.gid,
      username: facts.user,
      homedir: facts.homedir,
      shell: facts.shell || null,
    }),
    EOL: facts.eol,
    devNull: facts.platform === 'win32' ? '\\\\.\\nul' : '/dev/null',
    constants: {
      signals: JSON.parse(__os_signals()),
      errno: {},
      priority: {},
    },
  };

  globalThis.__os = os;
  globalThis.os = os;
})();
