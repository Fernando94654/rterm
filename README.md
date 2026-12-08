# rterm

A lightweight, Terminator-style terminal for Linux, written in Rust with GTK4 and VTE.

rterm splits windows into panes like Terminator, but adds **setups**: saved layouts that open several tabs and panes and type (or run) their commands for you. One shortcut opens your whole robot workspace, with ssh sessions, launch files and local shells.

## Features

- Split panes top/bottom and side by side, with tabs and Terminator's default shortcuts
- **Setups**: TOML files describing tabs, split layouts and per-pane commands
  - `run = "auto"` runs the commands; `run = "wait"` types the last command and waits for Enter
  - Per-pane working directory, title, tint color, theme and delay between commands
  - Build them in the GUI (split panes, then *Edit pane…* and *Save layout as setup…*) or by hand
- Themes with custom colors, transparency and background images, set globally, per setup or per pane
- Low memory use: about 25 MB PSS for 4 panes, compared with about 38 MB for a single Terminator pane
- Security-minded: refuses config files that other users can write, and has no network code, plugins or clickable OSC 8 links

## Requirements

- Linux with GTK 4.14+ and VTE 0.76+ (Ubuntu 24.04 or newer)
- Rust toolchain (Rust 1.88+): install with [rustup](https://rustup.rs)

## Installation

```bash
# 1. System libraries (once)
sudo apt install libgtk-4-dev libvte-2.91-gtk4-dev build-essential pkg-config

# 2. Rust (skip if `cargo --version` works)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 3. Build and install
git clone https://github.com/Fernando94654/rterm.git
cd rterm
./install.sh
```

`install.sh` needs no sudo. It installs:

| What | Where |
|---|---|
| Binary | `~/.local/bin/rterm` |
| App-menu entry | `~/.local/share/applications/dev.rterm.Rterm.desktop` |
| Config and example setups | `~/.config/rterm/` (existing files are never overwritten) |

Make sure `~/.local/bin` is in your `PATH`. To update, `git pull`, then run `./install.sh` again.

**Uninstall:** `rm ~/.local/bin/rterm ~/.local/share/applications/dev.rterm.Rterm.desktop` (and `~/.config/rterm` to also delete your config).

## Usage

```bash
rterm                    # new window (reuses the running instance)
rterm --setup frida      # open ~/.config/rterm/setups/frida.toml
rterm -s frida           # same
rterm --list-setups      # list setups with their descriptions
rterm --config DIR       # use another config directory (separate process)
```

Inside rterm, right-click a pane for the menu, or press `Ctrl+Shift+L` to open the **setup manager** (open, create, edit, rename, delete).

## Keyboard shortcuts

These are Terminator's defaults. You can remap any of them in the `[keys]` section of `config.toml`.

| Action | Keys |
|---|---|
| Split top/bottom | `Ctrl+Shift+O` |
| Split side by side | `Ctrl+Shift+E` |
| Close pane | `Ctrl+Shift+W` |
| Close window | `Ctrl+Shift+Q` |
| New tab | `Ctrl+Shift+T` |
| New window | `Ctrl+Shift+I` |
| Next / previous tab | `Ctrl+PgDn` / `Ctrl+PgUp` |
| Move to pane above/below/left/right | `Alt+Arrows` |
| Next / previous pane | `Ctrl+Shift+N` or `Ctrl+Tab` / `Ctrl+Shift+P` |
| Resize pane | `Ctrl+Shift+Arrows` |
| Zoom pane (toggle) | `Ctrl+Shift+X` |
| Copy / paste | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Font bigger / smaller / reset | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |
| Setup manager | `Ctrl+Shift+L` |

## Setups

A setup is one TOML file in `~/.config/rterm/setups/NAME.toml`, and you open it with `rterm --setup NAME`.

### Creating a setup in the GUI

1. Open a new tab and arrange it with the split shortcuts.
2. Right-click each pane and choose **Edit pane…** to set its title, directory, commands, run mode and color.
3. Right-click and choose **Save layout as setup…**. This saves the **current tab** with all its panes.

You can also press **New** in the setup manager (`Ctrl+Shift+L`). **Edit** in the manager opens a setup without running its commands, so you can change it and save it again.

### Writing a setup by hand

```toml
description = "Frida robot: bringup, teleop and local workspace"

[[tabs]]
title = "robot"
# "vertical" = side by side, "horizontal" = stacked top/bottom; splits can be nested
layout = { split = "vertical", children = [
  { pane = "bringup" },
  { split = "horizontal", children = [{ pane = "teleop" }, { pane = "local" }] },
] }

[panes.bringup]
title = "bringup"
color = "#5a1e1e"                      # tint: red = running on the robot
commands = [
  "ssh frida",                         # host alias from ~/.ssh/config
  "source /opt/ros/humble/setup.bash",
  "ros2 launch frida_bringup bringup.launch.py",
]
run = "auto"
delay_ms = 1000                        # give ssh time to connect

[panes.teleop]
commands = ["ssh frida", "ros2 run teleop_twist_keyboard teleop_twist_keyboard"]
run = "wait"                           # typed, press Enter to start
delay_ms = 1000

[panes.local]
cwd = "~/frida_ws"
commands = ["source install/setup.bash"]
```

Top-level keys:

| Key | Description |
|---|---|
| `description` | Shown in the setup manager and in `--list-setups` |
| `theme` | Theme for every pane in the setup |
| `[[tabs]]` | One entry per tab: `title` (optional) and `layout` |
| `[panes.NAME]` | Options for a pane used in a layout |

Pane options:

| Option | Description | Default |
|---|---|---|
| `title` | Pane title bar text | shell title |
| `cwd` | Start directory (`~` allowed) | current directory |
| `commands` | List of commands typed into the shell, in order | none |
| `run` | `"auto"` runs every command; `"wait"` runs all but the last, which is typed and left for Enter | `"auto"` |
| `delay_ms` | Pause between commands in milliseconds, max 60000 (useful after `ssh`) | `0` |
| `color` | Background tint `#rrggbb` | none |
| `theme` | Theme name for this pane | setup/global theme |

Commands are typed into the pane's shell, so any command after `ssh host` runs **on the remote machine**.

More examples are in [`examples/setups/`](examples/setups).

## Configuration

The global config is `~/.config/rterm/config.toml`. See [`examples/config.toml`](examples/config.toml) for every option.

```toml
font = "system"          # or e.g. "Ubuntu Sans Mono 13"
scrollback = 10000
theme = "dark"           # built-in: dark, light, solarized-dark
renderer = "cairo"       # "cairo" = lowest RAM, "auto" = GPU
titlebar = true          # Terminator-style bar above each pane
titlebar_color = "#3a3a3a"
titlebar_focused = "#c01c28"
cursor_blink = false
audible_bell = false
# shell = "/bin/bash"    # default: $SHELL
```

### Themes and backgrounds

```toml
[themes.mydark]
foreground = "#d0d0d0"
background = "#101418"
opacity = 0.90                                # 1.0 opaque, lower = transparent
background_image = "~/Pictures/wallpaper.png" # optional
palette = [ "#2e3436", "#cc0000", ... ]       # 16 colors
```

To use a theme, set it as `theme = "mydark"` globally, in a setup, or in a single pane.

### Shortcuts

```toml
[keys]
split_horizontal = "<Ctrl><Shift>o"
next_pane = "<Ctrl><Shift>n <Ctrl>Tab"   # several accelerators separated by spaces
zoom_pane = ""                           # "" disables a shortcut
```

## Security

- rterm refuses to load config and setup files that you don't own or that group/others can write. Keep them `chmod 600`.
- Never put passwords in setups. Use SSH keys:
  ```bash
  ssh-keygen -t ed25519
  ssh-copy-id user@ROBOT_IP
  ```
  and add a host alias to `~/.ssh/config`:
  ```
  Host frida
      HostName ROBOT_IP
      User USER
  ```
- OSC 8 hyperlinks are disabled, and rterm has no network code and no plugins.

## Troubleshooting

| Problem | Fix |
|---|---|
| `rterm: command not found` | Add `export PATH="$HOME/.local/bin:$PATH"` to `~/.bashrc` |
| Build fails about `gtk4` or `vte-2.91-gtk4` | Install the `apt` packages above; you need Ubuntu 24.04 or newer |
| "refusing to load it" / "writable by group/others" | `chmod 600 ~/.config/rterm/config.toml ~/.config/rterm/setups/*.toml` |
| Commands after `ssh` run too early | Increase `delay_ms` for that pane |
| Transparency doesn't show | Your desktop needs a compositor (default on GNOME) |

## Development

```bash
cargo build --release
cargo test
cargo run -- --setup test
```

| File | Purpose |
|---|---|
| `src/main.rs` | Command-line handling and app startup |
| `src/window.rs` | Windows, tabs, opening setups |
| `src/split.rs` | Pane splitting, focus and resize |
| `src/pane.rs` | Terminal pane, context menu, command feeding |
| `src/config.rs` | Config and setup loading/validation |
| `src/editor.rs` | Pane editor and "Save layout as setup" dialogs |
| `src/picker.rs` | Setup manager |
| `src/theme.rs` | Themes and colors |
| `src/keys.rs` | Shortcut table and parsing |

## License

[MIT](LICENSE)
