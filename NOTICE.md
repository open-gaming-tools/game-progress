# Notices

## Ludusavi Manifest (not included)

This package does not contain the Ludusavi Manifest or any part of it. On the user's device, the
engine downloads the primary manifest from its official address
(<https://github.com/mtkennerly/ludusavi-manifest>, branch `data`) and keeps a compressed copy and
the entries of the user's installed games in its folder
(`open-gaming-tools/game-progress/` in the system's data folder).

- The manifest's format and its code are by Matthew T. Kennerly (mtkennerly), under the MIT License.
- The manifest's data is compiled from [PCGamingWiki](https://www.pcgamingwiki.com/), whose content
  is under CC BY-NC-SA 3.0. A consumer that shows data from it credits PCGamingWiki and the Ludusavi
  Manifest in its "about" and documentation. There is no commercial use.

## The Rust engine's crates

The package ships the Rust engine as source. The binary a consumer builds from it links the crates
`native/Cargo.lock` lists, each under its own license: mostly MIT or Apache-2.0, with ISC,
BSD-3-Clause, Zlib, Unicode-3.0 and, for the bundled Mozilla root certificates, CDLA-Permissive-2.0.
A consumer that ships the binary ships those notices with it.
