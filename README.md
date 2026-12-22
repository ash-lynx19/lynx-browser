# Lynx Browser

A Windows-first browser written in Rust, built on Microsoft WebView2.
Goals: low RAM, low CPU, fast startup, efficient background tabs, a modern UI
and excellent site compatibility.

**Status: v0.1 in development.** The browser builds and passes CI, but it has not
been tested by hand yet. See [`docs/testing.md`](docs/testing.md) to try it and
[`docs/roadmap.md`](docs/roadmap.md) for scope.

## Approach

Lynx is a browser *shell*. Rendering and web compatibility come from the
Microsoft Edge WebView2 runtime (Chromium); Lynx supplies the tabs, profiles,
UI and, most importantly, a tab lifecycle policy that suspends and discards
background tabs to save memory and CPU.

See [`docs/architecture.md`](docs/architecture.md) for the design.

## Building

Requires Windows 10 or later, the stable Rust toolchain, and the WebView2
Runtime (preinstalled on Windows 11).

```
cargo build --release
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
