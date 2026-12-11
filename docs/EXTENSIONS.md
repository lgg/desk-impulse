# Extension and external trigger contracts

Protocol version 1: ProviderDescriptor identifies a namespace, version, action IDs, parameter schema, capabilities and permissions. Registry rejects duplicate namespaces and incompatible protocol versions. CommandIntent resolves explicit action IDs or unambiguous aliases; arbitrary parameter overrides are rejected until a provider defines their type and authorization. A future voice trigger translates recognized text into an intent; recognition is not implemented.

Future release manifest: provider, version, protocol_min, protocol_max, os, arch, artifact, sha256, capabilities. Future installation must validate source trust, digest, platform, protocol and declared capabilities before enabling; maintain independent install directories, activate only verified versions, and roll back atomically. Use a supervised out-of-process protocol with bounded messages, cancellation and explicit grants; never load arbitrary DLLs into the desktop process or expose a general elevated endpoint.

The core workflow tests use a mock Platform to exercise the same dispatch without a keyboard. ProviderRegistry also validates and invokes a registered typed in-process provider in automated tests. External process loading remains intentionally outside MVP.
