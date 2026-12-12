# uwunotes-editor

The editor of native UwUNotes, on top of gpui-component's code editor. See
`src/lib.rs` for what lives where.

- `cargo test` here runs the plain-Rust parts (no GPUI needed).
- `cargo check --features gpui` builds the GPUI side; like `apps/native` it
  only builds where GPUI does (CI, not mfxagent).

## Cisco grammar

`grammar/cisco/grammar.js` is the source; `grammar/cisco/src/` is generated
and checked in, so building needs only a C compiler. After changing the grammar:

```sh
cd grammar/cisco
npx tree-sitter-cli@0.27 generate
rm src/grammar.json src/node-types.json
```

Colours come from `queries/cisco/highlights.scm` (capture names as in
gpui-component's themes; the first capture of a span wins). The tests in
`src/cisco.rs` parse `tests/fixtures/router.ios` and check the query.
