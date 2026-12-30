# rex

A fast terminal for Linux with tabs and splits, written in Rust.

![rex with two parts next to each other](docs/rex.png)

- **Tabs** that can be renamed and moved, and **splits** next to and below each other
- All colors and text styles, any font, and links that open with a click
- **Search** in everything that was written, up to as many lines as you choose
- Colors, font, spacing, transparency, cursor and shortcuts: all in one settings page
- Starts at once and only draws what changed. There is no GPU process, no browser, no telemetry.
- English and Czech

It works on every Wayland desktop. [Rusty Desktop](https://github.com/hans-1337/rusty-desktop) shows
its settings in its own Settings.

## Install

On an up-to-date Arch Linux with `libxkbcommon`, there is nothing to build:

```bash
curl -LO https://github.com/hans-1337/rex/releases/latest/download/rex-x86_64.tar.gz
curl -LO https://github.com/hans-1337/rex/releases/latest/download/SHA256SUMS
sha256sum -c SHA256SUMS && tar -xzf rex-x86_64.tar.gz
./rex-x86_64/install.sh
```

To build it yourself, you need [Rust](https://rustup.rs) and `libxkbcommon`:

```bash
git clone https://github.com/hans-1337/rex
cd rex
./install.sh
```

`PREFIX=~/.local ./install.sh` installs it only for you, and `./install.sh --uninstall` removes it.

## Shortcuts

| Keys | What they do |
| --- | --- |
| Ctrl+Shift+T, Ctrl+Shift+W | New tab, close |
| Ctrl+Tab, Ctrl+Shift+Tab | Next and previous tab |
| Ctrl+Shift+E, Ctrl+Shift+O | Split to the right, split downwards |
| Alt+arrow keys | Go to another part |
| Ctrl+Shift+Z | Show only this part, and all again |
| Ctrl+Shift+C, Ctrl+Shift+V | Copy, paste |
| Ctrl+Shift+F | Search |
| Shift+Page Up, Shift+Page Down | Scroll |
| Ctrl+plus, Ctrl+minus, Ctrl+0 | Size of the text |
| Ctrl+comma | Settings, where all of these can be changed |

`rex -e htop` runs a program, `rex -d ~/Projects` starts in a folder.

## Change it

The settings are in `~/.config/rex/config.toml`, and changes apply right away. What can be set is
described in [`share/rusty-desktop/apps/rex.toml`](share/rusty-desktop/apps/rex.toml).

| Folder | What is in it |
| --- | --- |
| [`src`](src) | Tabs, splits and the settings of rex |
| [`ui/src/terminal.rs`](ui/src/terminal.rs) | The terminal itself, with [alacritty_terminal](https://crates.io/crates/alacritty_terminal) |
| [`ui`](ui) | Windows, buttons, text and menus. rexplorer, rzip and rcode use the same. |

GPL-3.0-only
