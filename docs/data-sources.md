# Data sources

None of these sources endorses Alefwall, and none is asked anything while it runs.

## Companies: IPtoASN

`crates/core/src/companies.bin` is made by `tools/pack_companies.py` from
https://iptoasn.com/data/ip2asn-combined.tsv.gz (public domain,
[PDDL 1.0](https://opendatacommons.org/licenses/pddl/1-0/)).

- File of 23 December 2026, 11,077,569 bytes
- SHA-256 of what was downloaded: 7f6c941bd0aeffe244cd80fe27379e39ec1c6122e1c5c86bd09e217546305ecc
  (the site publishes no checksum)
- Packed: 6,385,342 bytes, about 0.1 MB of memory in use

It says who runs a network, not which service it is, and where the network is registered,
not where a server is. Networks change hands, so make it anew for each release.

## Port names: IANA

The port names in `crates/core/src/ports.rs` are our own words, checked against IANA's list
of 24 December 2026 ([CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)). None of its text is copied.

Two uses are not in that list:

- UDP 8700 to 8708 and 8800, "Dante audio control": Audinate, who make Dante, on
  https://audinate.com/faq/which-network-ports-does-dante-use
- TCP 4710, "often used by Universal Audio mixer": the documentation of open-apollo, a project that isn't
  by Universal Audio, on https://open-apollo-docs.pages.dev/docs/protocol-reference

A known port never proves who a program is, and never removes a warning about it.

## Libraries

cargo-deny (`deny.toml`) checks licences and known flaws while
developing: `cargo deny check`.
