# Native desktop resources

The app embeds the upright variable Inter face from [Google Fonts](https://github.com/google/fonts/tree/main/ofl/inter), version 4.001, revision `66647c0bb`. The source `Inter[opsz,wght].ttf` has SHA-256 `29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031`. The packaged [SIL Open Font License](../../public/licenses/Inter-OFL-1.1.txt) applies.

For a font update, pin optical size to 14 and keep the weight axis. Subset the resulting TrueType file to the union of the seven `inter-*-wght-normal.woff2` files in the locked `@fontsource-variable/inter` distribution. Retain their GSUB features `calt ccmp dnom frac locl numr pnum tnum` and GPOS features `kern mark mkmk`. Enabling additional stylistic sets changes the shapes of English letters even when their default outlines match. The current file has 1,622 mapped characters. Compare outlines, advances and bearings at 400, 500, 600 and 700, then check both English chrome and saved multilingual text.

Linux embeds the unmodified Noto Sans Regular and its [OFL notice](NotoSans-OFL-1.1.txt) from the pinned `cosmic-text` 0.19.0 [crate](https://crates.io/crates/cosmic-text/0.19.0). Copy `fonts/NotoSans-Regular.ttf` and `fonts/NotoSans-LICENSE` from the archive verified by `native/Cargo.lock`. Their SHA-256 digests are `2ec33f84606cbaa0a1a944488e14f97faf2f6a25ecdd8354f5358f06da13c7d9` and `5ec4347054089def6904da61d04f0360968f9ef36634b1fe007a5b6ec2f7aa96` respectively. The text system needs a recognized fallback before component initialization even on a desktop with no system fonts. Inter remains the primary face.

The base runtime archives in [runtimes.json](runtimes.json) are build inputs. [nvidia.json](nvidia.json) describes optional, separately installed CUDA archives. [nvidia-files.json](nvidia-files.json) pins the base name, uncompressed byte count and SHA-256 of each library extracted from those exact archives. When updating, inspect each archive on both targets, verify its publisher hash, and regenerate the file inventory from the regular files selected by [the installer](../src/models/nvidia.rs). Update the component version when the archive set changes and repeat CPU and GPU checks.

The manifest records only binaries linked or loaded by the native app. No wheel, interpreter, model weight or installer cache belongs in the application directory.

## Model developer marks

The monochrome OpenAI and full-color NVIDIA, Cohere and Hugging Face SVGs in [brands](brands/) are from [Lobe Icons](https://github.com/lobehub/lobe-icons/tree/c71762f85b4eb965f369de91a1063cd5cebbd623/packages/static-svg/icons) under the [MIT license](brands/LICENSE). The marks identify model developers. Their owners retain their trademarks.

## Caelum mark

The app tile in [caelum.svg](icons/hicolor/scalable/apps/caelum.svg) defines the
Refined Wave proportions. Keep the same path and stroke geometry in the symbolic,
tray and website marks (using their existing foreground colors). Render the tile
at 32 and 128 pixels for the PNGs, and at 16, 32, 48, 64 and 128 pixels for the
Windows ICO (32-bit uncompressed DIB entries). Render the tile-free light mark
at 32 pixels into straight, row-major RGBA bytes for `tray.rgba`. Keep the website
favicon tile consistent with the launcher. Recording, paused and error tray
states are separate artworks and must remain distinguishable.
