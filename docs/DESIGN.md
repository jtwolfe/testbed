# Local architecture

The retired implementation runs one gateway and one node under the same account. Both read two identities in private shared state. The node listens on IPv4 loopback and writes a ticket containing its bound address. The gateway checks the ticket identity and dials the node. Both ends check their peer. The gateway owns MCP sessions and scope decisions. The node owns ephemeral runs and rejects mismatched session IDs.

Earlier proposals explored public connectors, reverse dialing, relays, pairing and distributed workers. None form part of this snapshot. The two processes share trust and secrets. Protect their state as a unit.

See the [protocol](PROTOCOL.md), [tools](MCP-PLUGIN-DESIGN.md) and [limits](GAPS.md).
