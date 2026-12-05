# Third-party notices — Markdown rendering

This directory ports concepts (and, for the emphasis matcher, algorithm
structure) from the following projects. Keep this file with the source when
distributing the application.

## streamdown / remend

- Upstream: <https://github.com/vercel/streamdown>
- License: Apache-2.0
- Files/parts: `heal.rs` emphasis delimiter matching and healing gates are
  derived from `packages/remend/src/{scan,emphasis-delimiters,emphasis-handlers}.ts`.
  Test cases in this repository are inspired by `packages/remend/__tests__/`.
- Modifications: adapted to UTF-8 byte offsets, Rust data structures, and the
  renderer's text-event pipeline.

The `remend` crate used for links, inline code, KaTeX, setext headings, single
tildes and comparison operators is a Rust port of the same project:

- Crate: <https://crates.io/crates/remend> (version 1.3.0)
- License: MIT (with upstream Apache-2.0 attribution in its NOTICE file)
- Upstream: <https://github.com/leynier/remend-rust>

## pulldown-cmark

- Upstream: <https://github.com/raphlinus/pulldown-cmark>
- License: MIT
- Use: Markdown parsing; the CJK-friendly flanking rules in `heal.rs` follow
  `src/cjk.rs` and `src/firstpass.rs` from the main branch.

## limmat and mdstream

- limmat: <https://github.com/DaanRosendal/limmat> (MIT)
- mdstream: <https://github.com/Latias94/mdstream> (Apache-2.0)
- Use: architecture ideas (stable block identity, signature diff, code append
  fast path, change impact). No source files are copied.

## syntect

- Upstream: <https://github.com/trishume/syntect>
- License: MIT
- Use: syntax highlighting. Default syntax and theme dumps are embedded by the
  crate.

## KaTeX

- Upstream: <https://katex.org/>
- License: MIT
- Files: `web/vendor/katex.min.js`, `web/vendor/katex.min.css`,
  `web/fonts/KaTeX_*` (version 0.19.1).
- Use: formula rendering. Called with `trust: false`, so user TeX cannot emit
  arbitrary HTML commands.

## mermaid

- Upstream: <https://github.com/mermaid-js/mermaid>
- License: MIT
- File: `web/vendor/mermaid.min.js` (version 12.4.1).
- Use: diagram rendering. Loaded lazily; initialized with
  `securityLevel: "strict"`, and the SVG is passed through
  `sanitize::sanitize_svg` before injection.

## emojis

- Upstream: <https://github.com/robertbastian/emojis>
- License: (MIT OR Apache-2.0) AND Unicode-3.0
- Use: `:shortcode:` lookup. The Unicode data requires retaining the Unicode
  License V3 notice; see the crate's `LICENSE-UNICODE`.
- Shortcode names come from gemoji v4.1.0 (MIT).

## icondata / Lucide

- icondata: <https://github.com/carloskiki/icondata> (MIT)
- Lucide: <https://lucide.dev/> (ISC)
- Use: copy/check SVG icons in code-block headers.

## Trunk

- Upstream: <https://github.com/trunk-rs/trunk>
- License: MIT
- Use: build tool; copies the vendor assets and hashes JS/CSS.
