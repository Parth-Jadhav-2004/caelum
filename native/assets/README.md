# Native desktop resources

The app embeds the upright variable Inter face from [Google Fonts](https://github.com/google/fonts/tree/main/ofl/inter), version 4.001, revision `66647c0bb`. The source `Inter[opsz,wght].ttf` has SHA-256 `29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031`. The packaged [SIL Open Font License](../../public/licenses/Inter-OFL-1.1.txt) applies.

For a font update, pin optical size to 14 and keep the weight axis. Subset the resulting TrueType file to the union of the seven `inter-*-wght-normal.woff2` files in the locked `@fontsource-variable/inter` distribution. Retain their GSUB features `calt ccmp dnom frac locl numr pnum tnum` and GPOS features `kern mark mkmk`. Enabling additional stylistic sets changes the shapes of English letters even when their default outlines match. The current file has 1,622 mapped characters. Compare outlines, advances and bearings at 400, 500, 600 and 700, then check both English chrome and saved multilingual text.

The base runtime archives in [runtimes.json](runtimes.json) are build inputs. [nvidia.json](nvidia.json) describes optional, separately installed CUDA archives. [nvidia-files.json](nvidia-files.json) pins the base name, uncompressed byte count and SHA-256 of each library extracted from those exact archives. When updating, inspect each archive on both targets, verify its publisher hash, and regenerate the file inventory from the regular files selected by [the installer](../src/models/nvidia.rs). Update the component version when the archive set changes and repeat CPU and GPU checks.

The manifest records only binaries linked or loaded by the native app. No wheel, interpreter, model weight or installer cache belongs in the application directory.
