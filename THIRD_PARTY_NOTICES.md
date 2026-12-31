# Third-party notices and licensing

Hyprland MCP original project source is licensed under MIT; see [LICENSE](LICENSE). The license does not change the licenses of external dependencies and programs. No dependency source is vendored.

## Rust dependencies

This inventory was generated from local Cargo metadata using `cargo metadata --offline --locked --format-version=1` on the dependency lockfile present when written. It identifies each resolved package, including target-specific/runtime/build/test transitive packages; it is not a claim all are linked on Arch Linux. Update on each lockfile change. Where upstream offers a choice including MIT, this project elects MIT; additional conjunctive terms remain applicable. The upstream package’s license texts, copyright notices and any required notices remain authoritative. The `MIT/Apache-2.0` notation is upstream legacy dual-license syntax; MIT is elected. This inventory is not a substitute for reproducing required notices and license texts when distributing built binaries.

| Package | Version | Declared license | License elected / retained | Direct dependency |
|---|---|---|---|---|
| async-trait | 0.1.95 | MIT OR Apache-2.0 | MIT | No |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | MIT | No |
| axum | 0.8.9 | MIT | MIT | Yes |
| axum-core | 0.5.6 | MIT | MIT | No |
| base64 | 0.22.1 | MIT OR Apache-2.0 | MIT | Yes |
| base64 | 0.23.1 | MIT OR Apache-2.0 | No |
| bitflags | 2.13.4 | MIT OR Apache-2.0 | MIT | No |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | MIT | No |
| bytes | 1.12.2 | MIT | MIT | No |
| cc | 1.16.0 | MIT OR Apache-2.0 | MIT | No |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | MIT | No |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | MIT | No |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | MIT | No |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | MIT (legacy dual-license notation) | No |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | MIT | No |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | MIT | No |
| errno | 0.3.15 | MIT OR Apache-2.0 | MIT | No |
| find-msvc-tools | 0.1.18 | MIT OR Apache-2.0 | MIT | No |
| futures | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | MIT | No |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | MIT | No |
| http | 1.6.0 | MIT OR Apache-2.0 | MIT | No |
| http-body | 1.1.0 | MIT | MIT | No |
| http-body-util | 0.1.5 | MIT | MIT | No |
| httparse | 1.10.1 | MIT OR Apache-2.0 | MIT | No |
| httpdate | 1.0.4 | MIT OR Apache-2.0 | MIT | No |
| hyper | 1.13.1 | MIT | MIT | No |
| hyper-util | 0.1.23 | MIT | MIT | No |
| indexmap | 2.15.0 | Apache-2.0 OR MIT | MIT | No |
| itoa | 1.0.19 | MIT OR Apache-2.0 | MIT | No |
| jiff | 1.1.1 | Unlicense OR MIT | MIT | No |
| jiff-core | 1.1.1 | Unlicense OR MIT | MIT | No |
| jiff-static | 1.1.1 | Unlicense OR MIT | MIT | No |
| js-sys | 0.3.109 | MIT OR Apache-2.0 | MIT | No |
| libc | 0.2.192 | MIT OR Apache-2.0 | MIT | Yes |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT | No |
| log | 0.4.35 | MIT OR Apache-2.0 | MIT | No |
| matchit | 0.8.4 | MIT AND BSD-3-Clause | MIT AND BSD-3-Clause | No |
| memchr | 2.8.4 | Unlicense OR MIT | MIT | No |
| mime | 0.3.18 | MIT OR Apache-2.0 | MIT | No |
| mio | 1.2.6 | MIT | MIT | No |
| pastey | 0.2.4 | MIT OR Apache-2.0 | MIT | No |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | MIT | No |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | MIT | No |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | MIT | No |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | MIT | No |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT | MIT | No |
| proc-macro2 | 1.0.113 | MIT OR Apache-2.0 | MIT | No |
| quick-xml | 0.41.0 | MIT | MIT | No |
| quote | 1.0.47 | MIT OR Apache-2.0 | MIT | No |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | MIT | No |
| rand | 0.10.5 | MIT OR Apache-2.0 | MIT | No |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | MIT | No |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | MIT | No |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | MIT | No |
| rmcp | 3.17.1 | Apache-2.0 | Apache-2.0 | Yes |
| rustix | 1.1.7 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT | No |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | MIT | No |
| schemars | 1.2.3 | MIT | MIT | Yes |
| schemars_derive | 1.2.3 | MIT | MIT | No |
| serde | 1.0.230 | MIT OR Apache-2.0 | MIT | Yes |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | MIT | No |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | MIT | No |
| serde_derive_internals | 0.30.0 | MIT OR Apache-2.0 | MIT | No |
| serde_json | 1.0.158 | MIT OR Apache-2.0 | MIT | Yes |
| shlex | 2.0.1 | MIT OR Apache-2.0 | MIT | No |
| signal-hook-registry | 1.4.9 | MIT OR Apache-2.0 | MIT | No |
| slab | 0.4.12 | MIT | MIT | No |
| smallvec | 1.16.7 | MIT OR Apache-2.0 | MIT | No |
| socket2 | 0.6.7 | MIT OR Apache-2.0 | MIT | Yes |
| sse-stream | 0.2.6 | MIT OR Apache-2.0 | MIT | No |
| syn | 3.0.14 | MIT OR Apache-2.0 | MIT | No |
| sync_wrapper | 1.0.3 | Apache-2.0 | Apache-2.0 | No |
| thiserror | 2.0.28 | MIT OR Apache-2.0 | MIT | No |
| thiserror-impl | 2.0.28 | MIT OR Apache-2.0 | MIT | No |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | MIT | No |
| tokio | 1.55.1 | MIT | MIT | Yes |
| tokio-macros | 2.7.2 | MIT | MIT | No |
| tokio-stream | 0.1.19 | MIT | MIT | No |
| tokio-util | 0.7.20 | MIT | MIT | Yes |
| tower | 0.5.3 | MIT | MIT | No |
| tower-layer | 0.3.3 | MIT | MIT | No |
| tower-service | 0.3.3 | MIT | MIT | No |
| tracing | 0.1.45 | MIT | MIT | No |
| tracing-attributes | 0.1.32 | MIT | MIT | No |
| tracing-core | 0.1.37 | MIT | MIT | No |
| unicode-general-category | 1.1.0 | Apache-2.0 | Apache-2.0 | No |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 | No |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 | No |
| uuid | 1.26.1 | Apache-2.0 OR MIT | MIT | Yes |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT | No |
| wasm-bindgen | 0.2.132 | MIT OR Apache-2.0 | MIT | No |
| wasm-bindgen-macro | 0.2.132 | MIT OR Apache-2.0 | MIT | No |
| wasm-bindgen-macro-support | 0.2.132 | MIT OR Apache-2.0 | MIT | No |
| wasm-bindgen-shared | 0.2.132 | MIT OR Apache-2.0 | MIT | No |
| wayland-backend | 0.3.17 | MIT | MIT | No |
| wayland-client | 0.31.15 | MIT | MIT | Yes |
| wayland-protocols | 0.32.13 | MIT | MIT | No |
| wayland-protocols-wlr | 0.3.12 | MIT | MIT | Yes |
| wayland-scanner | 0.31.11 | MIT | MIT | No |
| wayland-sys | 0.31.11 | MIT | MIT | No |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | MIT | No |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | MIT | No |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | MIT | No |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | MIT | No |
| zmij | 1.0.23 | MIT | MIT | No |

## Upstream sources and system components

- [Official OpenAI Secure MCP Tunnel client](https://github.com/openai/tunnel-client) is an independent Apache-2.0 project (see its upstream LICENSE and NOTICE). This repository does not bundle it or copy its source. Use the official distribution and retain its accompanying notices. The project name and OpenAI/ChatGPT references identify interoperability, not endorsement.
- [MCP Rust SDK (`rmcp`)](https://github.com/modelcontextprotocol/rust-sdk) belongs to its upstream contributors. Its published crate metadata is included in the inventory above; SDK use does not imply ownership of MCP or its implementation.
- [Hyprland](https://github.com/hyprwm/Hyprland), Wayland and wlroots protocol definitions, AT-SPI and PyGObject/GTK, `grim`, `wtype`, `ffmpeg` (including its optional libx264 encoder), `hyprctl`, `gio`, `loginctl`/systemd, `pacman`, and Tailscale are independent system dependencies, not relicensed or bundled here. Their licenses may differ by version, build options and distribution. In particular, FFmpeg/libx264 builds can have GPL obligations. Consult each installed package’s upstream license and notices before redistribution. All upstream comparisons in SPECS.md document method references rather than incorporating third-party source into this repository.

## Distribution checklist

1. Keep the project LICENSE and this inventory. Regenerate the inventory after changing Cargo.lock and review newly introduced license expressions.
2. Before distributing an executable, identify dependencies actually included for the target and reproduce applicable upstream license texts, copyright and other required notices (including Apache NOTICE, BSD notices and Unicode terms where applicable). Verify any selected alternative against original license files. This file is a source-repository inventory, not a complete binary license bundle.
3. Do not redistribute native helper binaries or the tunnel client without separately complying with their original terms, including corresponding-source obligations where applicable.
4. Do not include workstation credentials, recordings, screenshots, private configuration or user-specific paths in distribution artifacts.
