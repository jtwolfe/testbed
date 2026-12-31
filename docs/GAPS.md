# Limits of this snapshot

- Use trusted code in a disposable VM. The runtime shares the host kernel. Resource controls depend on the engine, cgroups and host configuration. Output is buffered in memory. Command timeouts may leave work running inside a container. A frame limit does not bound host memory use.
- Images are checked by name and tag, without digest verification. Pulling an image can contact a registry from the host. Container network isolation applies to jobs. The optional image recipe is separate from the default Alpine image.
- Only run scope is granted. The gateway refuses elevated network and GPU requests. There is no LAN filtering for a network-enabled run. Keep node keys private because direct RPC trusts the pinned gateway to enforce scope policy.
- The shared bearer and self-reported labels cannot identify individual users. Anyone with access to state can impersonate either endpoint. Audit JSONL can contain session IDs and labels. There is no tamper protection. Keep credentials out of arguments, artifact URLs and logs.
- Run and session records live in memory. Session expiry does not itself destroy containers. Run expiry and the kill switch rely on a running node. Crashes, failed engine commands or interrupted creation can leave containers behind. Check the [cleanup instructions](LOCAL.md).
- Filesystem path checks are lexical. Symlinks inside the container can redirect operations. This interface is unsuitable for separating mutually untrusted clients.
