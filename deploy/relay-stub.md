# Relay stub (M2)

M1 localhost uses `iroh::endpoint::presets::Minimal` (crypto provider, relay disabled). Peers exchange `EndpointAddr` JSON tickets.

A later remote node will need either:

- n0 default relays (`Endpoint::builder(presets::N0)`), or
- a self-hosted iroh relay documented here.

Do not enable a relay in systemd until pairing and bearer replacement land.
