# Rebase Against the Machine

A Python IDE for Linux. Write code, run tests, and sort out Git conflicts
with a little sloth cheering you on.

## Build and run

Install [stable Rust](https://rustup.rs/), then pick your distro:

**Arch Linux**
```sh
sudo pacman -S --needed base-devel cmake glib2-devel gtk4 gtksourceview5 librsvg zlib python
```

**Ubuntu 24.04 / 26.04 and Debian 13+**
```sh
sudo apt update
sudo apt install build-essential cmake pkg-config libgtk-4-dev libgtksourceview-5-dev libglib2.0-dev-bin librsvg2-common zlib1g-dev python3-venv
```

**Fedora**
```sh
sudo dnf install gcc make cmake pkgconf-pkg-config gtk4-devel gtksourceview5-devel glib2-devel librsvg2 zlib-ng-compat-devel python3
```

From the project folder:
```sh
cargo build --release --locked
./target/release/rebase-against-the-machine
```

Press **F5** to run the example, or **Ctrl+O** to open your project. [Full guide](docs/guide.md)

### Install on Ubuntu

After installing the build dependencies above, run `./install.sh` from the
project folder. It builds the editor, installs it in `~/.local/bin`, and adds
**Rebase Against the Machine** to your Applications menu with Twig the sloth
as its icon. Run it again to update. No `sudo` is needed for the installer.

Twig is also the default mascot for new profiles. To change an existing
profile, select **Twig** in **Preferences → Icons**.
