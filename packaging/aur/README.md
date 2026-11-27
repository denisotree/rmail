# Arch Linux AUR packaging

One AUR package, [`rmail-bin`](https://aur.archlinux.org/packages/rmail-bin),
installs the Linux x64 release tarball (`rmail-<version>-linux-x64.tar.gz`)
under `/usr`. The tarball's `rmail/` tree is already laid out like `/usr`
(`bin/`, `lib/rmail/` with PDFium, `share/`), and the executable finds PDFium
at `<exe>/../lib/rmail/`. There is no source package: building rmail takes a
long time and a lot of memory.

| File | Role |
|---|---|
| `rmail-bin/PKGBUILD.in` | The template. |
| `../../scripts/render-pkgbuild.py` | Fills it in and writes `.SRCINFO` itself, since macOS has no `makepkg`. Holds the `depends` list. |
| `../../scripts/publish-aur.sh` | Publishes a release. |

AUR reads `.SRCINFO`, not `PKGBUILD`, so both are committed together.

## Publishing a release

The AUR key lives on the maintainer's machine and is never given to GitHub;
CI only verifies the package (the `aur` job runs on tags, after the release is
published). Once the release `v<version>` exists with its tarball:

```sh
scripts/publish-aur.sh <version>      # for example 0.1.0-alpha.7
```

The script:

1. refuses a version that Cargo.toml or the AppStream release in
   `resources/io.github.denisotree.rmail.metainfo.xml` does not name;
2. downloads the release's `SHA256SUMS` with `gh` and takes the tarball's hash,
   stopping if it is not listed;
3. renders `PKGBUILD` and `.SRCINFO`;
4. clones `ssh://aur@aur.archlinux.org/rmail-bin.git` into `.tmp/aur-rmail-bin/`,
   or pulls it, and stops if that clone has uncommitted changes;
5. commits `Update to <version>` and pushes to `master`.

`pkgver` is the version with the `-` dropped (`0.1.0-alpha.7` becomes
`0.1.0alpha.7`; `1.2.3` stays), and `pkgrel` stays 1: a packaging fix without a
new release bumps `pkgrel` in `PKGBUILD.in`. Pacman's `vercmp` ranks
`0.1.0alpha.7` before `0.1.0alpha.8` and before `0.1.0`; an underscore
(`0.1.0_alpha.7`) would rank after `0.1.0`, so a preview would outrank its own
release. The download is still named after the Cargo version, through the
`_version` variable in the PKGBUILD.

## Checking the files

```sh
python3 scripts/test-render-pkgbuild.py
# On Arch, in a directory holding the rendered files:
makepkg --printsrcinfo | diff - .SRCINFO
makepkg -si   # build and install locally
namcap PKGBUILD *.pkg.tar.zst
```

## Dependencies

`depends` holds an Arch package for each library in the RPM spec's `Requires`
(`resources/rpm/rmail.spec.in`: the libraries loaded at run time), for
`libdbus-1.so.3` (`dbus`, the one system library the executable links directly,
through `libdbus-sys`), and for `glibc`, `gcc-libs`, `hicolor-icon-theme` and
`xdg-utils`. `optdepends` mirror the spec's Recommends. The evidence for each
choice is in `scripts/test-render-pkgbuild.py`. When a release links or loads
a new library, add it to the spec or `LINKED_PACKAGES` in
`scripts/render-pkgbuild.py`. The `aur` job fails if `namcap` finds a linked
library that `depends` misses.
