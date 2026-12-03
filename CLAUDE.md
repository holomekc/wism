# wism — working agreements

wism bridges WOLF heating systems (ISM7 / WOLF Link gateways) to MQTT and Home Assistant.
It must work for any WOLF installation, not a single house.

## Rules

- **English only**: code, comments, docs, commit messages.
- **TDD per feature**: failing test → minimal implementation → refactor → review
  (`/code-review` on the changed crate) → fix findings with tests first → commit.
- **Conventional commits** (`feat:`, `fix:`, `refactor:`, `docs:`, `ci:`, `chore:` with
  optional scope = crate, e.g. `feat(proto): …`). Releases are cut by release-please from
  these messages; PRs are squash-merged with the PR title as commit message.
- **Architecture** (see `docs/architecture.md`): pure crates (`wism-proto`, `wism-model`,
  `wism-analysis`) never do I/O; adapters (`wism-gateway`, `wism-mqtt`) depend inwards only.
  Boundaries are traits so the application layer is testable with fakes.
- **No private data** in the repository: no IPs, serial numbers, MAC addresses, passwords,
  names or logs of real installations. Fixtures from real gateways are sanitized.
- **WOLF knowledge comes from the official app's data**, not from hand-written tables. Where
  the official client behaves oddly, match it on decode; on encode be stricter and document
  each deviation next to the test that covers it.
- No `unwrap`/`expect`/`panic!` outside tests; library errors are typed with `thiserror`.
- Lints are set for the workspace (`Cargo.toml`, clippy pedantic); justify an exception with
  `#[expect(clippy::…, reason = "…")]` on the item. Integration tests may allow
  `unwrap_used`/`expect_used`/`panic` per file for their helpers.
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` must pass.

## Safety with real heating systems

- A gateway accepts one LAN client at a time. Stop any other bridge before testing live.
- Unclean disconnects can lock a gateway until the heating is power-cycled: keep one request
  in flight, wait for answers, back off on reconnect, and close cleanly.
- Never write values automatically from analysis code; wism only recommends.

## Research

`docs/research/` holds the analysis of the official client (protocol, subscriptions, device
detection, converters) and the heating-tuning rule research. Read the relevant report before
changing protocol, detection or conversion code.
