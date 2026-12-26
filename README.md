# Vizio remote helper

A small program that lets a Vizio remote, paired to this computer over Bluetooth, control the computer. Each button does whatever you write in `buttons.toml`.

This computer already has a remote paired. Its Bluetooth name is `XRT281v7023`. Linux sees it as a keyboard called `XRT281v7023 Keyboard`. The helper reads those key presses and runs the action you chose.

It is written in Rust so it is one small program, with nothing else left running in the background.

## Change a button

Open the window with `./remote`. Each row is a button. Pick what it should do, then press Save.

You can also edit `buttons.toml`. The left side is the button. The right side is what the computer should do.

```toml
[buttons.netflix]
command = "xdg-open https://www.netflix.com"

[buttons.ok]
key = "enter"

[buttons.power]
ignore = true
```

The direction pad moves the mouse, and OK clicks. A cursor shows up, and the desktop treats it as a real mouse, so those buttons can drive Spotify or any other window. Hold a direction to keep moving. It starts slow and speeds up. Hold OK to drag. Star is a right click. Home still opens the launcher, and Back is still Escape.

Four kinds of action:

| You write | What happens |
| --- | --- |
| `mouse = "up"` | Moves the cursor. Also `down`, `left`, `right`. |
| `mouse = "click"` | Left click. `right_click` is the other button. |
| `key = "up"` | Holds that key while you hold the button. |
| `key = "ctrl+alt+t"` | Types that shortcut once. |
| `command = "…"` | Runs that command. Add `repeat = true` to keep running it while the button is held. |
| `ignore = true` | Does nothing. |

`{config}` inside a command becomes the path of `buttons.toml`. The setup button uses that to open this file.

Save the file. If the helper is already running, it picks the change up the next time you press a button.

Keys it already understands: arrows, enter, escape, letters, digits, f1 through f24, super, tab, and the volume keys. For anything else, use the name from the keyboard layout, prefixed with `xkb:`, for example `key = "xkb:XF86AudioPlay"`.

## Run it

The remote is connected, but Linux only lets root read it until you allow your login to do so. Do that once:

```sh
sudo ./scripts/allow-remote.sh
```

Then open the window:

```sh
./remote
```

The window starts the helper. Save writes `buttons.toml`. Closing the window stops the helper.

To run it with no window:

```sh
./remote run
```

Other commands:

```sh
./remote devices    # is the remote connected, and can we read it?
./remote check      # print what every button will do
./remote learn      # press a button and see its name and code
./remote help
```

`./remote learn` is how you handle a button that is not in the list. It prints a `scan` line. Paste that under a new name in `buttons.toml`.

Presses stay inside the helper. They do not also type into the window you have open. That matters: the Input button would otherwise type `[`, and Power would otherwise be handled by the desktop.

Volume uses PipeWire (`wpctl`), which is what this computer uses. If a command fails, the message shows in the same terminal.

## Start it when you log in

This is optional.

```sh
mkdir -p ~/.config/systemd/user
cp scripts/vizio-remote.service ~/.config/systemd/user/
systemctl --user enable --now vizio-remote.service
```

Build it once with `./remote devices` before enabling the service, so `target/release/vizio-remote` exists. Key actions need the Wayland session. If keys do nothing but commands work, the service did not receive `WAYLAND_DISPLAY`. Running `./remote` from a terminal in the session always has it.

## Where things live

| File | What it is |
| --- | --- |
| `buttons.toml` | The button list. The window writes this when you press Save. |
| `remote` | Builds the program if it needs to, then starts it. |
| `src/gui.rs` | The window. |
| `src/main.rs` | The commands: the window, run, learn, devices, check. |
| `src/buttons.rs` | Names of the XRT281 buttons and the codes the remote sends. |
| `src/config.rs` | Reads `buttons.toml`. |
| `src/listen.rs` | Finds the remote and reads each press. |
| `src/act.rs` | Types a key, or runs a command. |
| `src/pointer.rs` | The cursor the direction pad moves. |
| `scripts/allow-remote.sh` | One-time permission so your login can read the remote. |
| `scripts/vizio-remote.service` | Optional login service. |

## Notes

The button names match the Vizio XRT281 Bluetooth key table. If your remote is a different model, `./remote learn` still shows the code for each press, and you can attach that code to any name.

The microphone button does not record audio. Point it at a command if you want it to start something else.

This build is for Linux, because that is where the remote is paired. Keys are typed with `wtype`, volume uses `wpctl`, and the cursor is a Wayland mouse.
