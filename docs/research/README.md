# Research notes

Background research for the Rust rewrite of wism, derived from analysing the official
WOLF Smartset PC software 4.0.7 and live traces of a reference installation (2026-12-03).

- [protocol.md](protocol.md): ISM7 / WOLF Link connection lifecycle and wire protocol (TLS, framing, logon, bundles, keep-alive, disconnect/reconnect), with legacy-wism divergences.
- [subscriptions.md](subscriptions.md): how values are read (tbreq/tbres, push vs. pull, chunking, limits) and the proposed subscription strategy for the bridge.
- [live-test.md](live-test.md): results of a live test of the Rust bridge (TLS, push behaviour, polling alongside subscriptions, close timing, resources).
- [devices.md](devices.md): bus device detection, parameter availability (conditions), multiple instances, and naming/grouping.
- [converters.md](converters.md): encrypted data files, new vs. legacy data, exact value converter specification, and legacy converter bugs.
- [heating-tuning.md](heating-tuning.md): sourced rule catalogue for the heating check (KPIs, thresholds, recommendation tiers, never-recommend list).
