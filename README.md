<p align="center"><img src="assets/icon/icon-1024.png" width="128" alt=""></p>

# smoothscroll

A tiny macOS menu-bar app that turns each notch of your mouse wheel into a smooth glide. Trackpads and Magic Mouse are left alone.

It's native (Rust + AppKit), uses about 12 MB of memory, and sits at 0% CPU when you're not scrolling.

<p align="center"><img src="assets/screenshot-light.png" width="440" alt="smoothscroll settings window"></p>

Website: [smoothscroll.yasithfernando.com](https://smoothscroll.yasithfernando.com)

## Install

smoothscroll is built from source for now. You need macOS 13 or later, [Rust](https://rustup.rs) and the Xcode Command Line Tools.

```sh
git clone https://github.com/thekindofme/smoothscroll-rs.git
cd smoothscroll-rs
scripts/bundle.sh
```

Move `dist/smoothscroll.app` to Applications and open it. Then allow it in **System Settings → Privacy & Security → Accessibility**. smoothscroll needs this to read mouse-wheel events and post smoothed ones in their place. It sees the mouse wheel, left clicks (to stop a glide) and modifier keys, plus key codes only if you bind a regular key. Nothing is stored or sent anywhere; it makes no network connections.

`bundle.sh` signs with your Apple Development certificate if you have one, so the Accessibility permission survives rebuilds. Without one it signs ad-hoc, and you'll need to re-allow the app after each rebuild. Set `SIGN_IDENTITY` to choose a certificate.

## Settings

| Setting | What it does |
| --- | --- |
| Launch at login | Starts smoothscroll when you sign in. |
| Hide menu bar icon | Open smoothscroll again to get back to Settings. |
| Smooth scrolling | Smooths mouse-wheel input. |
| Reverse direction | Flips the mouse wheel. Works with smoothing off too. |
| Step | The shortest distance one wheel notch scrolls. |
| Speed | How far each notch travels. |
| Duration | How long the glide lasts. |
| Hold to scroll 5× faster | Option by default. |
| Hold to scroll horizontally | Shift by default. |
| Hold to skip smoothing | Command by default. |

Click a key to record a new one; Esc cancels. Settings live in `~/Library/Application Support/smoothscroll/config.json`.

## Uninstall

Quit smoothscroll from its menu, delete the app, remove it from **Accessibility** and **Login Items** in System Settings, and delete `~/Library/Application Support/smoothscroll`.

## Credits

The scrolling algorithm is adapted from [Mos](https://github.com/Caldis/Mos) by Caldis. smoothscroll is an independent project and is not affiliated with Mos.

## License

[MIT](LICENSE). Please report security issues privately via **Security → Report a vulnerability** on GitHub.
