# Collectors Map

Collectors Map is a Windows x64 mod for the single-player GTA VI pause map. It
adds a navigable catalog, map pins and hover cards, collected-item progress,
settings, and an optional nearby minimap overlay.

## Project status

This repository contains the mod source and build tooling. It is an independent
community project and is not affiliated with or endorsed by Rockstar Games.
Compatibility depends on the game build and ScriptHook VI version; see
`PORTABLE.md` for the currently documented setup.

## Build data

The catalog and marker atlas are not included. They contain third-party and
previous-mod material whose redistribution permissions have not been verified.
The Rust source embeds those files at compile time, so a clean checkout cannot
build until a compatible data package is supplied locally. Read
[`DATA-NOTICE.md`](DATA-NOTICE.md) before obtaining or using catalog data.

## Build requirements

- 64-bit Windows
- Rust stable with the `x86_64-pc-windows-msvc` target
- Visual Studio C++ Build Tools
- Python 3 and `pefile` for the offline image tools

With authorized compatible data installed under `data/`, build from this
directory:

```powershell
cargo build --offline --jobs 2 --release
```

The resulting DLL is for local use. Do not distribute game files, save files,
or third-party map assets with it.

## Contributing

Code contributions are welcome. Please do not commit game binaries, save files,
runtime logs, generated build outputs, or catalog/media data without confirming
that it can legally be redistributed. See `CONTRIBUTING.md`.

## License

Original project code is licensed under the MIT License. This does not grant
rights to third-party data, game content, or trademarks. See `LICENSE` and
`DATA-NOTICE.md`.
