# adw-gtk-demo: GTK4 + libadwaita app packaged for Windows

`package-windows.sh` builds the app and produces:

- `dist/adw-gtk-demo-<version>-windows-x64.zip`: a portable folder (exe + DLLs + share/ + lib/)
- `dist/adw-gtk-demo-<version>-setup.exe`: an NSIS installer (Program Files, Start menu shortcut, uninstaller)

The script copies the exe and walks its import tables recursively, copying every DLL it finds in
the MinGW prefix. It also bundles the GTK GSettings schemas (compiled), the hicolor and Adwaita
icon themes, and the gdk-pixbuf loaders with a relocatable `loaders.cache`.

## Where to run it

Fedora ships `mingw64-gtk4` but **not** libadwaita for mingw, so the Windows build runs in MSYS2,
which has both prebuilt:

- **GitHub Actions**: `.github/workflows/windows.yml` does everything on a Windows runner and uploads
  the zip and setup.exe as a build artifact.
- **A Windows PC**: install MSYS2, open the *UCRT64* shell, then:
  ```sh
  pacman -S --needed zip mingw-w64-ucrt-x86_64-{rust,gcc,pkgconf,gtk4,libadwaita,adwaita-icon-theme,librsvg,nsis}
  ./package-windows.sh
  ```
- **Cross from Linux** (`CROSS=1 SYSROOT=/path/to/mingw/prefix ./package-windows.sh`): works only if
  your sysroot has libadwaita, e.g. one you built yourself.

Options: `APP_NAME="My App"`, `NO_INSTALLER=1`, `SKIP_BUILD=1`.

To add your own GSettings schema, put `*.gschema.xml` in `data/`.
