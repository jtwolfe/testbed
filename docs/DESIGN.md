# Historical architecture study

The study compared local execution, desktop tooling and a purpose-built container runner. It considered a public gateway, remote workers, relay connections and explicit approval for privileged actions. These were design options. Only the local experiment was implemented.

The protocol uses a persistent identity, pinned peers and length-prefixed messages. A ticket describes where to connect. It does not grant access. See the protocol notes and source for the implemented boundaries.

Personal infrastructure, operator instructions and deployment examples have been omitted from this historical document.
