# fsn-modern

A modern, native recreation of SGI's **`fsn`** — the 3D filesystem navigator from IRIX, made famous by *Jurassic Park* ("It's a UNIX system! I know this!"). It renders a directory as a **platform**, its files as **colored blocks** (height ∝ size, color by type), and its subdirectories as smaller platforms joined by **walkways** you fly between.

Unlike the 1993 original, this one is meant to be *fast and actually usable*: lazy, streamed scanning that never stalls on huge trees, GPU-instanced rendering, live search, and a real dark mode.

![Overview — the fsn-modern window with the info panel and a live search filter](docs/img/overview.png)

> Read-only for now: navigate, visualize, search. No file operations yet (see [Roadmap](#roadmap)).

## Features

- **The fsn metaphor, modernized** — directories as platforms, files as blocks, subdirectories on walkways.
- **Fly-through navigation** — orbit camera with click-to-enter and a fly-to animation; the camera auto-frames each directory.
- **Fast & lazy** — directories are scanned one level at a time on a background thread (via [`jwalk`](https://crates.io/crates/jwalk)); the render loop never blocks. Rapid navigation cancels superseded scans.
- **Scales** — every platform/block/walkway shares one of two meshes, so thousands of files render as GPU-instanced draws. Directories beyond a cap fall back to a level-of-detail view.
- **Live search** — type to filter; matching blocks stay lit, the rest dim.
- **Three themes, real dark mode** — `Modern Dark`, `Modern Light`, and a flat-shaded `Retro SGI` homage. Themes are plain [RON](https://github.com/ron-rs/ron) data files.

| Retro SGI | Modern Light | A directory with 20,000 files |
|---|---|---|
| ![Retro theme](docs/img/retro.png) | ![Light theme](docs/img/light.png) | ![20k files](docs/img/bigdir.png) |

## Install & run

Requires a [Rust toolchain](https://rustup.rs/) (stable). On Windows the MSVC toolchain needs the Visual Studio C++ Build Tools; on Linux you'll need the usual Bevy system deps (see the [Bevy setup guide](https://bevyengine.org/learn/quick-start/getting-started/setup/)).

```sh
git clone https://github.com/tonyrice/fsn-modern
cd fsn-modern
cargo run --release -- <path>      # defaults to the current directory
```

## Controls

| Input | Action |
|---|---|
| Left / right-drag | Orbit the camera |
| Scroll | Zoom |
| Click a child platform | Enter that directory (camera flies in) |
| Backspace | Go up to the parent |
| `T` | Cycle theme (Dark → Light → Retro) |
| Search box | Filter files by name (non-matches dim) |

## Architecture

A Cargo workspace, deliberately split so the interesting logic is engine-agnostic and unit-testable without a window:

| Crate | Responsibility |
|---|---|
| **`fsn-core`** | Filesystem model and lazy, streamed single-level scanning on a worker thread. No Bevy. |
| **`fsn-layout`** | Pure, deterministic math mapping a directory to 3D coordinates (phyllotaxis block layout, platform sizing, walkways). No Bevy. |
| **`fsn-app`** | The [Bevy](https://bevyengine.org/) binary: rendering, orbit camera, picking-based navigation, theming, and the [egui](https://github.com/emilk/egui) overlay. |

```sh
cargo test --workspace     # fsn-core + fsn-layout are covered by tests
```

Built with **Bevy 0.19**. A couple of handy env vars aid headless verification: `FSN_SCREENSHOT=<path>` renders a frame and exits; `FSN_THEME`, `FSN_SEARCH`, and `FSN_AUTONAV` preset state for reproducible screenshots.

## Roadmap

v1 is a read-only explorer. Planned next:

- File operations (open / reveal in OS file manager, then rename / move / delete).
- Floating text labels on platforms and blocks.
- Bookmarks, multi-root/tabbed views, and file previews.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
