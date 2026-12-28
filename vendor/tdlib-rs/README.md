# tdlib-rs for TDLib 1.8.73

This is [tdlib-rs](https://github.com/FedericoBruzzone/tdlib-rs) 1.4.0 (MIT or Apache-2.0),
which is made for TDLib 1.8.61, with these changes:

- `tl/api.tl` is `td/generate/scheme/td_api.tl` of TDLib 1.8.73 (commit 61f2c63ee8). In
  `richTextButton` the button has the type `InlineButton` instead of `inlineButton`: the
  generator puts a type that contains itself in a `Box` only through the first kind. The JSON
  is the same.
- `use_backend` in `src/tdjson.rs` puts something else in the place of TDLib: the demo account.
- `build.rs` and `Cargo.toml` name the new version; the older schemas and the examples are gone.

Go back to the crate once a release has rich messages: remove `[patch.crates-io]` from the
project's `Cargo.toml` and this folder.
