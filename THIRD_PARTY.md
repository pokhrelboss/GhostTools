# Third-party components

The MIT license in the project root covers original GhostTools code. Third-party components keep their own licenses and copyright notices.

## Included source

- The modified copy of eframe 0.31.1 is in [vendor/eframe](https://github.com/pokhrelboss/GhostTools/tree/main/vendor/eframe) with its [MIT notice](https://github.com/pokhrelboss/GhostTools/blob/main/vendor/eframe/LICENSE-MIT).
- NVIDIA's [NVENC API header](https://github.com/pokhrelboss/GhostTools/blob/main/src/native/nvEncodeAPI.h) contains its permission notice at the top of the file.
- [Cargo.lock](https://github.com/pokhrelboss/GhostTools/blob/main/Cargo.lock) pins Rust dependencies. Run `cargo metadata --locked --format-version 1` for their declared licenses and upstream repositories.

## Runtime components

The Windows package includes license files in the tools directory for FFmpeg, Node.js, yt-dlp, ONNX Runtime and nnnoiseless. Copies are in the [source repository](https://github.com/pokhrelboss/GhostTools/tree/main/tools). The Microsoft Visual C++ runtime, U-2-Net model and other third-party files remain subject to their own terms.

Some features fetch additional components on first use, including [WinDivert](https://github.com/basil00/WinDivert/releases/tag/v2.2.2) and [Spleeter models](https://github.com/k2-fsa/sherpa-onnx/releases/tag/source-separation-models). Review the applicable upstream terms before redistributing these components.
