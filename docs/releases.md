# Releases

```
just export-templates            # once: Godot export templates for Linux and Windows
just release 1.2.3               # or VERSION=1.2.3 just release
```

This builds `dist/1.2.3/` with a Linux `.tar.gz`, a Windows `.zip` and
`SHA256SUMS`. Each archive has the client, the server, `lansgibbing-bot`,
`maps/`, `docs/` and the README.

The version goes into the server (`lansgibbing-server --version`, the admin
page, match records), the client's menu title, and the Windows exe's file
version.

Building needs `mingw-w64-gcc` and the Rust `x86_64-pc-windows-gnu` target for
the Windows server. If the Windows build fails with "can't find crate for
`core`", a system Rust is ahead of rustup's on PATH; `rustc --print sysroot`
should be under `~/.rustup`. There's no web build: browsers can't use ENet's
UDP.

Pushing a tag like `v1.2.3` (or `v1.2.3-rc.1`, marked as a prerelease) runs
`.github/workflows/release.yml`, which builds on Ubuntu 22.04 and attaches the
archives to a GitHub release for the tag. The release body lists the subject
of every commit since the last stable tag.

The EGL launcher installs the latest release that isn't a prerelease and
shows its body as patch notes. It finds the archives by name
(`lansgibbing-<version>-<platform>.tar.gz` or `.zip`), checks them against
`SHA256SUMS`, and runs `lansgibbing` or `lansgibbing.exe` from inside the
archive's top directory. Renaming the archives, the client executable or
`SHA256SUMS` breaks installs through the launcher.
