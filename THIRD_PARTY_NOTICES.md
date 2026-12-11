# Third-party notices

OpenDrop is distributed as a compiled application, so the notices for the
libraries bundled into it are reproduced here. Each entry lists the
package, the version resolved at build time, and its licence identifier.

Regenerate with `python3 scripts/gen-third-party-notices.py` after a
dependency update. `--check` fails when this file is stale.

This file is generated; do not edit it by hand.

Totals: 788 Rust crates and 77 production JavaScript packages.

## Rust dependencies (`src-tauri/Cargo.lock`)

### (Apache-2.0 OR MIT) AND BSD-3-Clause

- `encoding_rs` 0.8.44

### (MIT OR Apache-2.0) AND Unicode-3.0

- `unicode-ident` 1.0.27
- `unicode-normalization` 0.1.26

### 0BSD OR MIT OR Apache-2.0

- `adler2` 2.0.1

### Apache-2.0

- `backon` 1.6.0
- `gethostname` 1.1.0
- `prost` 0.13.5
- `prost-derive` 0.13.5
- `sync_wrapper` 1.0.2
- `tao` 0.37.2

### Apache-2.0 / MIT

- `fnv` 1.0.7

### Apache-2.0 AND ISC

- `ring` 0.17.14

### Apache-2.0 AND MIT

- `dpi` 0.1.2

### Apache-2.0 OR BSL-1.0

- `ryu` 1.0.23

### Apache-2.0 OR GPL-2.0-only

- `self_cell` 1.3.0

### Apache-2.0 OR ISC OR MIT

- `hyper-rustls` 0.27.10
- `rustls` 0.23.46
- `rustls-native-certs` 0.8.5

### Apache-2.0 OR MIT

- `aes-gcm` 0.10.3
- `async-channel` 2.5.0
- `async-executor` 1.14.1
- `async-io` 2.6.0
- `async-lock` 3.5.0
- `async-process` 2.5.0
- `async-signal` 0.2.14
- `async-task` 4.7.1
- `atomic-waker` 1.1.2
- `autocfg` 1.5.1
- `base16ct` 1.0.0
- `base64ct` 1.8.3
- `bit-set` 0.11.1
- `bit-set` 0.8.0
- `bit-vec` 0.10.2
- `bit-vec` 0.8.0
- `bit-vec` 0.9.1
- `blocking` 1.7.0
- `cargo_toml` 1.0.1
- `cmov` 0.5.4
- `concurrent-queue` 2.5.0
- `const-oid` 0.10.3
- `crypto-bigint` 0.7.12
- `ctor` 1.0.14
- `ctutils` 0.4.8
- `der` 0.8.3
- `ecdsa` 0.17.0
- `ed25519` 3.0.0
- `elliptic-curve` 0.14.3
- `equivalent` 1.0.3
- `event-listener` 5.4.2
- `event-listener-strategy` 0.5.4
- `fastrand` 2.5.0
- `futures-lite` 2.6.1
- `ghash` 0.5.1
- `identity-hash` 0.1.0
- `idna_adapter` 1.2.2
- `indexmap` 1.9.3
- `indexmap` 2.14.2
- `iroh-io` 0.6.2
- `libappindicator` 0.9.0
- `libappindicator-sys` 0.9.0
- `link-section` 0.19.4
- `mdns-sd` 0.13.11
- `muda` 0.20.0
- `multiversion_no_op` 1.0.0
- `p256` 0.14.0
- `parking` 2.2.1
- `pem-rfc7468` 1.0.0
- `pin-project` 1.1.13
- `pin-project-internal` 1.1.13
- `pin-project-lite` 0.2.19
- `pkcs8` 0.11.0
- `polling` 3.11.0
- `polyval` 0.6.2
- `portable-atomic` 1.15.0
- `portable-atomic-util` 0.2.8
- `primefield` 0.14.0
- `primeorder` 0.14.0
- `rfc6979` 0.6.0
- `rustc-hash` 2.1.3
- `sec1` 0.8.1
- `serdect` 0.4.3
- `signature` 3.0.0
- `simd_cesu8` 1.2.0
- `spki` 0.8.1
- `syn-mid` 0.5.4
- `tauri` 2.12.6
- `tauri-build` 2.7.5
- `tauri-codegen` 2.7.5
- `tauri-macros` 2.7.5
- `tauri-plugin` 2.7.3
- `tauri-plugin-clipboard-manager` 2.5.0
- `tauri-plugin-dialog` 2.8.4
- `tauri-plugin-fs` 2.7.1
- `tauri-plugin-http` 2.9.0
- `tauri-plugin-opener` 2.7.3
- `tauri-plugin-os` 2.4.0
- `tauri-plugin-process` 2.4.0
- `tauri-plugin-updater` 2.14.1
- `tauri-runtime` 2.12.3
- `tauri-runtime-wry` 2.12.4
- `tauri-utils` 2.10.3
- `utf8_iter` 1.1.0
- `utf_types` 1.0.0
- `uuid` 1.29.2
- `window-vibrancy` 0.8.1
- `wnaf` 0.14.1
- `wry` 0.57.2
- `zeroize` 1.9.1
- `zeroize_derive` 1.5.0

### Apache-2.0 WITH LLVM-exception

- `target-lexicon` 0.12.16

### Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT

- `linux-raw-sys` 0.12.1
- `rustix` 1.1.6
- `wasi` 0.11.1+wasi-snapshot-preview1
- `wasip2` 1.0.4+wasi-0.2.12
- `wit-bindgen` 0.57.1

### Apache-2.0/MIT

- `cesu8` 1.1.0
- `dbus` 0.9.12
- `flume` 0.11.1
- `irpc` 0.17.0
- `irpc-derive` 0.17.0
- `libdbus-sys` 0.2.7

### BSD-2-Clause

- `spez` 0.1.2

### BSD-2-Clause OR Apache-2.0 OR MIT

- `zerocopy` 0.8.63
- `zerocopy-derive` 0.8.63

### BSD-3-Clause

- `alloc-no-stdlib` 3.0.0
- `alloc-stdlib` 0.3.0
- `curve25519-dalek` 5.1.0
- `ed25519-dalek` 3.0.0
- `sha1_smol` 1.0.1
- `subtle` 2.6.1

### BSD-3-Clause AND MIT

- `brotli` 9.1.3

### BSD-3-Clause OR Apache-2.0

- `moxcms` 0.8.1
- `pxfm` 0.1.30

### BSD-3-Clause OR MIT OR Apache-2.0

- `num_enum` 0.7.6
- `num_enum_derive` 0.7.6

### BSD-3-Clause/MIT

- `brotli-decompressor` 6.3.2

### BSL-1.0

- `clipboard-win` 5.4.3
- `error-code` 3.4.0

### CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception

- `blake3` 1.8.7

### CC0-1.0 OR MIT-0 OR Apache-2.0

- `constant_time_eq` 0.4.2
- `constant_time_eq` 0.6.1
- `dunce` 1.0.5

### CDLA-Permissive-2.0

- `webpki-root-certs` 1.0.12
- `webpki-roots` 1.0.12

### ISC

- `libloading` 0.7.4
- `rustls-webpki` 0.103.17
- `untrusted` 0.9.0

### MIT

- `atk` 0.18.2
- `atk-sys` 0.18.2
- `block2` 0.6.2
- `bytes` 1.12.1
- `cairo-rs` 0.18.5
- `cairo-sys-rs` 0.18.2
- `cargo_metadata` 0.19.2
- `cfb` 0.14.0
- `cfg_aliases` 0.2.2
- `combine` 4.6.9
- `convert_case` 0.10.0
- `cordyceps` 0.3.5
- `crunchy` 0.2.4
- `darling` 0.24.1
- `darling_core` 0.24.1
- `darling_macro` 0.24.1
- `data-encoding` 2.11.1
- `data-encoding-macro` 0.1.21
- `data-encoding-macro-internal` 0.1.19
- `derive_more` 2.1.1
- `derive_more-impl` 2.1.1
- `dlopen2` 0.8.2
- `dlopen2_derive` 0.4.3
- `dom_query` 0.28.0
- `dom_query` 0.29.0
- `embed-resource` 3.0.12
- `endi` 1.1.1
- `fax` 0.2.7
- `futures-buffered` 0.2.14
- `gdk` 0.18.2
- `gdk-pixbuf` 0.18.5
- `gdk-pixbuf-sys` 0.18.0
- `gdk-sys` 0.18.2
- `gdkwayland-sys` 0.18.2
- `gdkx11` 0.18.2
- `gdkx11-sys` 0.18.2
- `genawaiter` 0.99.1
- `generic-array` 0.14.7
- `gio` 0.18.4
- `gio-sys` 0.18.1
- `glib` 0.18.5
- `glib-macros` 0.18.5
- `glib-sys` 0.18.1
- `gobject-sys` 0.18.0
- `gtk` 0.18.2
- `gtk-sys` 0.18.2
- `gtk3-macros` 0.18.2
- `h2` 0.4.20
- `http-body` 1.1.0
- `http-body-util` 0.1.5
- `hyper` 1.12.0
- `hyper-util` 0.1.21
- `ico` 0.6.0
- `igd-next` 0.17.1
- `infer` 0.22.0
- `is-docker` 0.2.0
- `is-wsl` 0.4.0
- `javascriptcore-rs` 1.1.2
- `javascriptcore-rs-sys` 1.1.1
- `libm` 0.2.16
- `libredox` 0.1.25
- `loom` 0.7.3
- `lru` 0.18.5
- `mac-addr` 0.3.0
- `matchers` 0.2.0
- `memoffset` 0.9.1
- `minisign-verify` 0.3.0
- `mio` 1.2.5
- `netdev` 0.45.1
- `netdev` 0.46.3
- `netlink-packet-core` 0.8.2
- `netlink-packet-core` 0.9.0
- `netlink-packet-route` 0.31.0
- `netlink-packet-route` 0.33.0
- `netlink-proto` 0.12.2
- `netlink-sys` 0.8.8
- `netlink-sys` 0.9.0
- `new_debug_unreachable` 1.0.6
- `nix` 0.31.3
- `nom` 7.1.3
- `nom` 8.0.0
- `nu-ansi-term` 0.50.3
- `objc2` 0.6.5
- `objc2-encode` 4.1.0
- `objc2-foundation` 0.3.2
- `open` 5.4.5
- `os_info` 3.15.0
- `os_pipe` 1.2.3
- `pango` 0.18.3
- `pango-sys` 0.18.0
- `papaya` 0.2.5
- `pem` 4.0.0
- `phf` 0.13.1
- `phf` 0.14.0
- `phf_codegen` 0.13.1
- `phf_codegen` 0.14.0
- `phf_generator` 0.13.1
- `phf_generator` 0.14.0
- `phf_macros` 0.13.1
- `phf_macros` 0.14.0
- `phf_shared` 0.13.1
- `phf_shared` 0.14.0
- `plist` 1.10.3
- `positioned-io` 0.3.5
- `precomputed-hash` 0.1.1
- `quick-xml` 0.41.0
- `quick-xml` 0.42.0
- `redox_syscall` 0.5.18
- `redox_users` 0.5.3
- `rfd` 0.17.2
- `schannel` 0.1.30
- `schemars` 0.8.22
- `schemars` 0.9.0
- `schemars` 1.2.3
- `schemars_derive` 0.8.22
- `seize` 0.5.1
- `sharded-slab` 0.1.7
- `simd-adler32` 0.3.10
- `simple-dns` 0.12.0
- `slab` 0.4.12
- `soup3` 0.5.0
- `soup3-sys` 0.5.0
- `spin` 0.10.1
- `spin` 0.9.9
- `strsim` 0.11.1
- `strum` 0.28.0
- `strum_macros` 0.28.0
- `synstructure` 0.13.2
- `synstructure` 0.14.0
- `tauri-winres` 0.3.7
- `tiff` 0.11.3
- `tokio` 1.54.1
- `tokio-macros` 2.7.2
- `tokio-stream` 0.1.19
- `tokio-util` 0.7.20
- `tokio-websockets` 0.13.3
- `tower` 0.5.3
- `tower-http` 0.6.11
- `tower-layer` 0.3.3
- `tower-service` 0.3.3
- `tracing` 0.1.44
- `tracing-attributes` 0.1.31
- `tracing-core` 0.1.36
- `tracing-log` 0.2.0
- `tracing-subscriber` 0.3.23
- `tree_magic_mini` 3.2.2
- `try-lock` 0.2.5
- `uds_windows` 1.2.1
- `urlpattern` 0.6.0
- `valuable` 0.1.1
- `version-compare` 0.2.1
- `vswhom` 0.1.0
- `vswhom-sys` 0.1.3
- `want` 0.3.2
- `wayland-backend` 0.3.17
- `wayland-client` 0.31.15
- `wayland-protocols` 0.32.13
- `wayland-protocols-wlr` 0.3.12
- `wayland-scanner` 0.31.11
- `wayland-sys` 0.31.11
- `webkit2gtk` 2.0.2
- `webkit2gtk-sys` 2.0.2
- `webview2-com` 0.39.1
- `webview2-com-macros` 0.8.1
- `webview2-com-sys` 0.39.1
- `winnow` 0.5.40
- `winnow` 1.0.5
- `winreg` 0.56.0
- `x11` 2.21.0
- `x11-dl` 2.21.0
- `xml-rs` 0.8.29
- `xmltree` 0.10.3
- `zbus` 5.19.0
- `zbus_macros` 5.19.0
- `zbus_names` 4.3.5
- `zcheapstr` 1.2.0
- `zip` 9.9.0
- `zmij` 1.0.23
- `zvariant` 5.15.1
- `zvariant_derive` 5.15.1
- `zvariant_utils` 4.2.0

### MIT OR Apache-2.0

- `aead` 0.5.2
- `aes` 0.8.4
- `android_system_properties` 0.1.6
- `anyhow` 1.0.104
- `arboard` 3.7.0
- `arc-swap` 1.9.5
- `arrayvec` 0.7.8
- `asn1-rs` 0.7.2
- `asn1-rs-derive` 0.6.0
- `async-broadcast` 0.7.2
- `async-recursion` 1.2.0
- `async-trait` 0.1.92
- `atomic-polyfill` 1.0.3
- `bao-tree` 0.17.0
- `base64` 0.21.7
- `base64` 0.22.1
- `base64` 0.23.1
- `binary-merge` 0.1.2
- `bitflags` 2.13.2
- `block-buffer` 0.10.4
- `block-buffer` 0.12.1
- `block-padding` 0.3.3
- `bumpalo` 3.20.4
- `camino` 1.2.6
- `cargo-platform` 0.1.9
- `cbc` 0.1.2
- `cc` 1.11.2
- `cfg-expr` 0.15.8
- `cfg-if` 1.0.5
- `chacha20` 0.10.2
- `chrono` 0.4.45
- `cipher` 0.4.4
- `cobs` 0.3.0
- `cookie` 0.18.3
- `cookie_store` 0.22.1
- `core-foundation` 0.10.1
- `core-foundation` 0.9.4
- `core-foundation-sys` 0.8.7
- `core-graphics` 0.25.0
- `core-graphics-types` 0.2.0
- `cpubits` 0.1.1
- `cpufeatures` 0.2.17
- `cpufeatures` 0.3.1
- `crc32fast` 1.5.5
- `critical-section` 1.2.0
- `crossbeam-channel` 0.5.17
- `crossbeam-utils` 0.8.23
- `crypto-common` 0.1.7
- `crypto-common` 0.2.2
- `ctr` 0.9.2
- `data-url` 0.3.2
- `der-parser` 10.0.0
- `deranged` 0.5.9
- `diatomic-waker` 0.2.3
- `digest` 0.10.7
- `digest` 0.11.3
- `dirs` 6.0.0
- `dirs` 7.0.0
- `dirs-sys` 0.5.0
- `displaydoc` 0.2.7
- `document-features` 0.2.12
- `dtoa` 1.0.11
- `dyn-clone` 1.0.20
- `either` 1.19.0
- `embed_plist` 1.2.2
- `embedded-io` 0.4.0
- `embedded-io` 0.6.1
- `enum-assoc` 1.4.2
- `enumflags2` 0.7.12
- `enumflags2_derive` 0.7.12
- `erased-serde` 0.4.11
- `errno` 0.3.15
- `fastbloom` 0.17.0
- `fdeflate` 0.3.7
- `field-offset` 0.3.6
- `find-msvc-tools` 0.1.15
- `fixedbitset` 0.5.9
- `flate2` 1.1.11
- `form_urlencoded` 1.2.3
- `futures` 0.3.34
- `futures-channel` 0.3.34
- `futures-core` 0.3.34
- `futures-executor` 0.3.34
- `futures-io` 0.3.34
- `futures-macro` 0.3.34
- `futures-sink` 0.3.34
- `futures-task` 0.3.34
- `futures-util` 0.3.34
- `getrandom` 0.2.17
- `getrandom` 0.3.4
- `getrandom` 0.4.3
- `glob` 0.3.4
- `gloo-timers` 0.3.0
- `half` 2.7.1
- `hash32` 0.2.1
- `hashbrown` 0.12.3
- `hashbrown` 0.15.5
- `hashbrown` 0.17.1
- `heapless` 0.7.17
- `heck` 0.4.1
- `heck` 0.5.0
- `hermit-abi` 0.5.3
- `hex` 0.4.3
- `hkdf` 0.12.4
- `hkdf` 0.13.0
- `hmac` 0.12.1
- `hmac` 0.13.0
- `html5ever` 0.39.0
- `html5ever` 0.40.1
- `http` 1.5.0
- `httparse` 1.10.1
- `httpdate` 1.0.3
- `hybrid-array` 0.4.15
- `iana-time-zone` 0.1.65
- `iana-time-zone-haiku` 0.1.2
- `idna` 1.1.0
- `image` 0.25.10
- `inout` 0.1.4
- `inplace-vec-builder` 0.1.1
- `ipnet` 2.12.2
- `iroh` 1.4.1
- `iroh-base` 1.4.1
- `iroh-blobs` 0.104.1
- `iroh-dns` 1.4.1
- `iroh-metrics` 1.0.2
- `iroh-metrics-derive` 1.0.1
- `iroh-relay` 1.4.1
- `iroh-tickets` 1.0.0
- `iroh-util` 0.7.0
- `itertools` 0.14.0
- `itoa` 1.0.19
- `jni` 0.22.4
- `jni-macros` 0.22.4
- `jni-sys` 0.3.1
- `jni-sys` 0.4.1
- `jni-sys-macros` 0.4.1
- `js-sys` 0.3.107
- `jsonptr` 0.7.1
- `keyboard-types` 0.8.3
- `lazy_static` 1.5.1
- `libc` 0.2.191
- `litrs` 1.1.0
- `lock_api` 0.4.14
- `log` 0.4.35
- `markup5ever` 0.39.0
- `markup5ever` 0.40.0
- `mime` 0.3.18
- `n0-dns-resolver` 0.1.0
- `n0-error` 1.0.3
- `n0-error-macros` 1.0.3
- `n0-future` 0.3.2
- `n0-watcher` 1.0.1
- `ndk` 0.9.0
- `ndk-context` 0.1.1
- `ndk-sys` 0.6.0+11769913
- `nested_enum_utils` 0.2.3
- `netwatch` 0.19.3
- `noq` 1.4.0
- `noq-proto` 1.4.0
- `noq-udp` 1.4.0
- `num-bigint` 0.4.8
- `num-conv` 0.2.2
- `num-integer` 0.1.47
- `num-traits` 0.2.19
- `oid-registry` 0.8.1
- `once_cell` 1.21.4
- `opaque-debug` 0.3.1
- `openssl-probe` 0.2.2
- `ordered-stream` 0.2.0
- `osakit` 0.3.1
- `parking_lot` 0.12.5
- `parking_lot_core` 0.9.12
- `paste` 1.0.15
- `percent-encoding` 2.3.2
- `petgraph` 0.8.3
- `piper` 0.2.5
- `pkg-config` 0.3.34
- `png` 0.18.1
- `portmapper` 0.19.3
- `postcard` 1.1.3
- `postcard-derive` 0.2.2
- `powerfmt` 0.2.1
- `proc-macro-crate` 1.3.1
- `proc-macro-crate` 2.0.2
- `proc-macro-crate` 3.5.0
- `proc-macro-error` 0.4.12
- `proc-macro-error` 1.0.4
- `proc-macro-error-attr` 0.4.12
- `proc-macro-error-attr` 1.0.4
- `proc-macro-hack` 0.5.20+deprecated
- `proc-macro2` 1.0.107
- `quinn` 0.11.12
- `quinn-proto` 0.11.19
- `quinn-udp` 0.5.16
- `quote` 1.0.47
- `rand` 0.10.4
- `rand_core` 0.10.1
- `rand_pcg` 0.10.2
- `range-collections` 0.4.6
- `rcgen` 0.14.10
- `redb` 4.6.0
- `ref-cast` 1.0.27
- `ref-cast-impl` 1.0.27
- `regex` 1.13.1
- `regex-automata` 0.4.18
- `regex-syntax` 0.8.11
- `reqwest` 0.12.28
- `reqwest` 0.13.5
- `rustc_version` 0.4.1
- `rustls-pki-types` 1.16.0
- `rustls-platform-verifier` 0.7.1
- `rustls-platform-verifier-android` 0.2.0
- `rustversion` 1.0.23
- `scopeguard` 1.2.0
- `security-framework` 3.7.0
- `security-framework-sys` 2.17.0
- `semver` 1.0.28
- `serde` 1.0.230
- `serde-untagged` 0.1.9
- `serde_bytes` 0.11.19
- `serde_core` 1.0.230
- `serde_derive` 1.0.230
- `serde_derive_internals` 0.29.1
- `serde_json` 1.0.157
- `serde_repr` 0.1.21
- `serde_spanned` 0.6.9
- `serde_spanned` 1.1.3
- `serde_with` 3.24.0
- `serde_with_macros` 3.24.0
- `serialize-to-javascript` 0.1.2
- `serialize-to-javascript-impl` 0.1.2
- `servo_arc` 0.4.3
- `servo_arc` 0.5.0
- `sha2` 0.10.9
- `sha2` 0.11.1
- `shlex` 2.0.1
- `signal-hook-registry` 1.4.8
- `simdutf8` 0.1.5
- `siphasher` 1.0.4
- `smallvec` 1.16.5
- `socket2` 0.5.10
- `socket2` 0.6.5
- `softbuffer` 0.4.8
- `sorted-index-buffer` 0.2.1
- `stable_deref_trait` 1.2.1
- `string_cache` 0.11.0
- `string_cache` 0.9.0
- `string_cache_codegen` 0.11.2
- `string_cache_codegen` 0.6.1
- `swift-rs` 1.0.9
- `syn` 1.0.109
- `syn` 2.0.119
- `syn` 3.0.10
- `sys-locale` 0.3.2
- `system-configuration` 0.7.0
- `system-configuration` 0.8.0
- `system-configuration-sys` 0.6.0
- `system-deps` 6.2.2
- `tao-macros` 0.1.4
- `tar` 0.4.46
- `tempfile` 3.27.0
- `tendril` 0.5.1
- `thiserror` 1.0.69
- `thiserror` 2.0.21
- `thiserror-impl` 1.0.69
- `thiserror-impl` 2.0.21
- `thread_local` 1.1.10
- `time` 0.3.55
- `time-core` 0.1.9
- `time-macros` 0.2.32
- `tokio-rustls` 0.26.6
- `toml` 0.8.2
- `toml` 1.2.1+spec-1.1.0
- `toml_datetime` 0.6.3
- `toml_datetime` 1.1.3+spec-1.1.0
- `toml_edit` 0.19.15
- `toml_edit` 0.20.2
- `toml_edit` 0.25.19+spec-1.1.0
- `toml_parser` 1.1.5+spec-1.1.0
- `toml_writer` 1.2.0+spec-1.1.0
- `tray-icon` 0.25.1
- `typed-path` 0.13.0
- `typeid` 1.0.3
- `typenum` 1.20.1
- `unicode-segmentation` 1.13.3
- `unicode-xid` 0.2.6
- `universal-hash` 0.5.1
- `url` 2.5.9
- `wasm-bindgen` 0.2.130
- `wasm-bindgen-futures` 0.4.80
- `wasm-bindgen-macro` 0.2.130
- `wasm-bindgen-macro-support` 0.2.130
- `wasm-bindgen-shared` 0.2.130
- `wasm-streams` 0.4.2
- `wasm-streams` 0.5.0
- `web-sys` 0.3.107
- `web-time` 1.1.0
- `web_atoms` 0.2.6
- `web_atoms` 0.3.0
- `weezl` 0.1.12
- `widestring` 1.2.1
- `windows` 0.62.2
- `windows-collections` 0.3.2
- `windows-core` 0.100.0
- `windows-core` 0.62.2
- `windows-future` 0.3.2
- `windows-implement` 0.100.0
- `windows-implement` 0.60.2
- `windows-interface` 0.100.0
- `windows-interface` 0.59.3
- `windows-link` 0.100.0
- `windows-link` 0.2.1
- `windows-numerics` 0.3.1
- `windows-registry` 0.6.1
- `windows-result` 0.100.0
- `windows-result` 0.4.1
- `windows-strings` 0.100.0
- `windows-strings` 0.5.1
- `windows-sys` 0.45.0
- `windows-sys` 0.52.0
- `windows-sys` 0.59.0
- `windows-sys` 0.61.2
- `windows-targets` 0.42.2
- `windows-targets` 0.52.6
- `windows-threading` 0.2.1
- `windows-version` 0.1.7
- `windows_aarch64_gnullvm` 0.42.2
- `windows_aarch64_gnullvm` 0.52.6
- `windows_aarch64_msvc` 0.42.2
- `windows_aarch64_msvc` 0.52.6
- `windows_i686_gnu` 0.42.2
- `windows_i686_gnu` 0.52.6
- `windows_i686_gnullvm` 0.52.6
- `windows_i686_msvc` 0.42.2
- `windows_i686_msvc` 0.52.6
- `windows_x86_64_gnu` 0.42.2
- `windows_x86_64_gnu` 0.52.6
- `windows_x86_64_gnullvm` 0.42.2
- `windows_x86_64_gnullvm` 0.52.6
- `windows_x86_64_msvc` 0.42.2
- `windows_x86_64_msvc` 0.52.6
- `wl-clipboard-rs` 0.9.5
- `wmi` 0.18.4
- `x11rb` 0.13.2
- `x11rb-protocol` 0.13.2
- `x509-parser` 0.18.1
- `xattr` 1.7.0
- `yasna` 0.6.0

### MIT OR Apache-2.0 OR BSD-1-Clause

- `fiat-crypto` 0.3.0

### MIT OR Apache-2.0 OR LGPL-2.1-or-later

- `r-efi` 5.3.0
- `r-efi` 6.0.0

### MIT OR Apache-2.0 OR Zlib

- `lru-slab` 0.1.3
- `raw-window-handle` 0.6.2
- `static_vcruntime` 3.0.0
- `zune-core` 0.5.3
- `zune-jpeg` 0.5.15

### MIT OR BSD-3-Clause

- `if-addrs` 0.13.4

### MIT OR Zlib OR Apache-2.0

- `miniz_oxide` 0.8.9
- `miniz_oxide` 0.9.1

### MIT/Apache-2.0

- `asn1-rs-impl` 0.2.0
- `bitflags` 1.3.2
- `bs58` 0.5.1
- `core_detect` 1.0.0
- `curve25519-dalek-derive` 0.1.1
- `downcast-rs` 1.2.1
- `ff` 0.14.0
- `filetime` 0.2.30
- `foreign-types` 0.5.0
- `foreign-types-macros` 0.2.4
- `foreign-types-shared` 0.3.1
- `fs2` 0.4.3
- `genawaiter-macro` 0.99.1
- `genawaiter-proc-macro` 0.99.1
- `generator` 0.8.12
- `group` 0.14.0
- `ident_case` 1.0.1
- `ipconfig` 0.3.4
- `jni` 0.21.1
- `json-patch` 4.2.0
- `minimal-lexical` 0.2.1
- `psl-types` 2.0.11
- `publicsuffix` 2.3.0
- `quick-error` 2.0.1
- `reflink-copy` 0.1.33
- `rusticata-macros` 4.1.0
- `scoped-tls` 1.0.1
- `send_wrapper` 0.6.0
- `serde_urlencoded` 0.7.1
- `version_check` 0.9.5
- `winapi` 0.3.9
- `winapi-i686-pc-windows-gnu` 0.4.0
- `winapi-x86_64-pc-windows-gnu` 0.4.0

### MPL-2.0

- `attohttpc` 0.30.1
- `cssparser` 0.37.0
- `cssparser` 0.38.0
- `cssparser-macros` 0.7.1
- `dtoa-short` 0.3.5
- `option-ext` 0.2.0
- `selectors` 0.38.0
- `selectors` 0.41.0

### Unicode-3.0

- `icu_collections` 2.4.0
- `icu_locale_core` 2.4.0
- `icu_normalizer` 2.4.0
- `icu_normalizer_data` 2.4.0
- `icu_properties` 2.4.0
- `icu_properties_data` 2.4.0
- `icu_provider` 2.4.0
- `litemap` 0.8.3
- `potential_utf` 0.1.6
- `tinystr` 0.8.5
- `writeable` 0.6.4
- `yoke` 0.8.4
- `yoke-derive` 0.8.4
- `zerofrom` 0.1.8
- `zerofrom-derive` 0.1.8
- `zerotrie` 0.2.5
- `zerovec` 0.11.9
- `zerovec-derive` 0.11.7

### Unlicense

- `async_io_stream` 0.3.3
- `pharos` 0.5.3
- `ws_stream_wasm` 0.7.5

### Unlicense OR MIT

- `aho-corasick` 1.1.5
- `byteorder` 1.5.0
- `byteorder-lite` 0.1.0
- `jiff` 0.2.46
- `jiff-core` 0.1.8
- `jiff-static` 0.2.46
- `jiff-tzdb` 0.1.10
- `jiff-tzdb-platform` 0.1.3
- `memchr` 2.8.3
- `winapi-util` 0.1.11

### Unlicense/MIT

- `same-file` 1.0.6
- `walkdir` 2.5.0

### Zlib

- `foldhash` 0.1.5
- `foldhash` 0.2.0
- `slotmap` 1.1.1
- `zlib-rs` 0.6.8

### Zlib OR Apache-2.0 OR MIT

- `bytemuck` 1.25.2
- `dispatch2` 0.3.1
- `objc2-app-kit` 0.3.2
- `objc2-cloud-kit` 0.3.2
- `objc2-core-bluetooth` 0.3.2
- `objc2-core-data` 0.3.2
- `objc2-core-foundation` 0.3.2
- `objc2-core-graphics` 0.3.2
- `objc2-core-image` 0.3.2
- `objc2-core-location` 0.3.2
- `objc2-core-text` 0.3.2
- `objc2-core-wlan` 0.3.2
- `objc2-exception-helper` 0.1.1
- `objc2-io-surface` 0.3.2
- `objc2-osa-kit` 0.3.2
- `objc2-quartz-core` 0.3.2
- `objc2-security` 0.3.2
- `objc2-security-foundation` 0.3.2
- `objc2-system-configuration` 0.3.2
- `objc2-ui-kit` 0.3.2
- `objc2-user-notifications` 0.3.2
- `objc2-web-kit` 0.3.2
- `tinyvec` 1.13.3

## JavaScript dependencies (`package-lock.json`, production)

### 0BSD

- `tslib` 2.8.1

### Apache-2.0

- `detect-libc` 2.1.2
- `expect-type` 1.4.0
- `jsqr` 1.4.0
- `typescript` 6.0.3

### Apache-2.0 OR MIT

- `@tauri-apps/api` 2.12.5
- `@tauri-apps/cli` 2.12.5
- `@tauri-apps/cli-darwin-arm64` 2.12.5

### BSD-3-Clause

- `source-map-js` 1.2.2

### BlueOak-1.0.0

- `graceful-fs` 4.2.12

### ISC

- `lucide-react` 1.73.0
- `picocolors` 1.1.1
- `qrcode.react` 4.2.0

### MIT

- `@emnapi/core` 1.11.3
- `@emnapi/runtime` 1.11.3
- `@emnapi/wasi-threads` 1.2.3
- `@jridgewell/gen-mapping` 0.3.13
- `@jridgewell/remapping` 2.3.5
- `@jridgewell/resolve-uri` 3.1.3
- `@jridgewell/sourcemap-codec` 1.6.0
- `@jridgewell/trace-mapping` 0.3.31
- `@napi-rs/wasm-runtime` 1.2.2
- `@oxc-project/types` 0.156.0
- `@rolldown/binding-darwin-arm64` 1.2.19
- `@rolldown/pluginutils` 1.1.1
- `@tailwindcss/node` 4.3.5
- `@tailwindcss/oxide` 4.3.5
- `@tailwindcss/oxide-darwin-arm64` 4.3.5
- `@tailwindcss/oxide-wasm32-wasi` 4.3.5
- `@tailwindcss/vite` 4.3.5
- `@tybys/wasm-util` 0.10.3
- `@types/chai` 5.2.3
- `@types/deep-eql` 4.0.2
- `@types/estree` 1.0.11
- `@types/react` 19.3.0
- `@types/react-dom` 19.3.0
- `@vercel/analytics` 2.0.1
- `@vitejs/plugin-react` 6.3.0
- `@vitest/mocker` 5.1.2
- `@vitest/spy` 5.1.2
- `assertion-error` 2.0.1
- `chai` 6.3.0
- `csstype` 3.2.3
- `enhanced-resolve` 5.27.0
- `es-module-lexer` 2.3.2
- `estree-walker` 3.0.3
- `fdir` 6.5.0
- `fsevents` 2.3.3
- `jiti` 2.7.0
- `magic-string` 1.4.5
- `nanoid` 3.3.20
- `obug` 3.0.0
- `picomatch` 4.0.7
- `postcss` 8.5.33
- `react` 19.3.1
- `react-dom` 19.3.1
- `rolldown` 1.2.19
- `scheduler` 0.28.0
- `std-env` 4.3.0
- `tailwindcss` 4.3.5
- `tapable` 2.3.4
- `tinybench` 6.2.5
- `tinyexec` 1.5.1
- `tinyglobby` 0.2.17
- `vite` 8.3.8
- `vitest` 5.1.2
- `why-is-node-running` 3.2.1

### MIT OR Apache-2.0

- `@tauri-apps/plugin-clipboard-manager` 2.5.0
- `@tauri-apps/plugin-dialog` 2.8.4
- `@tauri-apps/plugin-fs` 2.7.1
- `@tauri-apps/plugin-http` 2.9.0
- `@tauri-apps/plugin-opener` 2.7.3
- `@tauri-apps/plugin-os` 2.4.0
- `@tauri-apps/plugin-process` 2.4.0
- `@tauri-apps/plugin-updater` 2.14.1

### MPL-2.0

- `lightningcss` 1.33.0
- `lightningcss-darwin-arm64` 1.33.0

## Appendix: standard licence texts

The following texts are the ones referenced above. Where a package ships
its own `LICENSE` file, that file is authoritative and is included in the
package itself.

### MIT

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Apache-2.0

Licensed under the Apache License, Version 2.0 (the "License"); you may not
use this file except in compliance with the License. You may obtain a copy of
the License at <https://www.apache.org/licenses/LICENSE-2.0>. Unless required
by applicable law or agreed to in writing, software distributed under the
License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS
OF ANY KIND, either express or implied. See the License for the specific
language governing permissions and limitations under the License.

### BSD-3-Clause

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:
redistributions of source code must retain the above copyright notice, this
list of conditions and the following disclaimer; redistributions in binary
form must reproduce the above copyright notice, this list of conditions and
the following disclaimer in the documentation and/or other materials
provided with the distribution; neither the name of the copyright holder nor
the names of its contributors may be used to endorse or promote products
derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES ARE DISCLAIMED. IN NO EVENT SHALL THE
COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE.
