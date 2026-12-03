# Fluxer Lite

A minimalist chat client for [Fluxer](https://fluxer.com) servers, made for the workplace: simple and light to use, even on old machines. It is a single executable, with no installer, and runs on Windows 7 through 11.

The main window has two tabs, **Server** (text and announcement channels) and **Members** (the people in the server, split by role as in Fluxer, plus groups). It always opens in the bottom right corner of the screen, at the last size used, and extends to show the open channel. Direct conversations and groups open in their own windows, in the center.

The interface is available in **English** and **Portuguese**.

## Screenshots

| Light theme | Dark theme |
|---|---|
| ![Main window with a channel open, light theme](docs/screenshots/main-light.png) | ![Main window with a channel open, dark theme](docs/screenshots/main-dark.png) |

| Conversation window | Members tab |
|---|---|
| ![Group conversation in its own window](docs/screenshots/conversation-dark.png) | ![Members tab with roles and groups](docs/screenshots/members.png) |

## Download

Get the executable from the [latest release](https://github.com/furious/fluxer-lite/releases/latest): `fluxer-lite-x86.exe` or `fluxer-lite-x64.exe`.

## Usage

1. Copy `fluxer-lite-x86.exe` to the machine (it works on both 32-bit and 64-bit Windows).
2. Open it and enter your team's server address (for example, `chat.company.com`), username and password. The address is saved for next time.
3. Click a channel, group or person to open the conversation.

| Action | How |
|---|---|
| Send / line break | Enter / Shift+Enter |
| Switch between light and dark theme | moon or sun button on the main window |
| Settings | gear button on the main window |
| Change the interface language | **Settings** > **Language**, then restart the app |
| Change status or sign out | click your name |
| Search and open with the keyboard | type, use the arrows and Enter |
| Hide the app | close the main window; it stays near the clock |
| Quit the app | right-click the icon near the clock |
| Send a file or image | **+** button, drag onto the text box, or Ctrl+V with a copied image |
| View an image or video in another window | click it; **Save** is at the top and Esc closes |
| Save other attachments | click the file card below the message |
| Emojis, server emotes and stickers | smiley button in the conversation; stickers are sent on click. Typing `:` and the start of a name suggests emotes |
| Format text | Markdown: `**bold**`, `*italic*`, `` `code` ``, lists, quotes |
| Reply, react, edit, pin, copy text, link or ID, mark as unread, delete | right-click the message. While editing, Enter saves and Esc cancels |
| Go to the message being replied to | click the line above the reply |
| Create a group | **+** on the main window |
| Manage a group | **...** on the conversation window |
| Add or accept a friend | right-click the contact |

The language follows Windows by default: Portuguese on a Portuguese system, English everywhere else.

Preferences are stored in `%APPDATA%\FluxerLite\config.json`. The access token is encrypted with Windows user data protection (DPAPI); the password is not saved.

There are no voice or video calls, threads or server administration.

A new direct message opens the conversation minimized and flashing, without stealing focus from what you are doing, and shows a notification. The unread total appears on the icon near the clock and on the taskbar button. With the **Busy** status, only the counters change.

In server channels, a blue dot marks new messages, and a red number marks mentions of you, of one of your roles or of everyone.

Windows tends to hide new icons behind the **^** arrow next to the clock. Drag the icon out of it to keep it always visible.

## Requirements on Windows 7

- Service Pack 1.
- For videos, MP4 (H.264) is the safest format. Others depend on what Windows can open.
- HTTPS connection to the server. TLS and the root certificates are built into the executable, so they do not depend on Windows updates.

## Building

Requires Visual Studio 2022 with C++ (toolset v143), CMake and Rust via rustup. The `nightly` toolchain with `rust-src` is selected by `rust-toolchain.toml`, because the Windows 7 targets are tier 3 in Rust.

```powershell
./build.ps1              # dist\fluxer-lite-x86.exe
./build.ps1 -Arch x64    # dist\fluxer-lite-x64.exe
```

To see the interface with fake data, without a server:

```powershell
cargo build --target x86_64-pc-windows-msvc
$env:FLUXER_DEMO = '1'; .\target\x86_64-pc-windows-msvc\debug\fluxer-lite.exe
```

Tests that reach a real server (without credentials) are marked as ignored:

```powershell
$env:FLUXER_TEST_SERVER = 'chat.company.com'
cargo test --target x86_64-pc-windows-msvc live -- --ignored --nocapture
```

## Translations

All interface texts live in [`src/i18n.rs`](src/i18n.rs), with every language side by side, so a missing translation does not compile. To add a language, add a variant to `Lang`, an entry to `LANGUAGES` and a column to the tables.

## Publishing a release

Pushing a `v*` tag to GitHub builds both executables and creates the release with them. The release description lists every commit since the previous tag (all of them on the first release), with a link to the full comparison. The tag must match the version in `Cargo.toml`; with a suffix (`v0.2.0-rc1`), it is published as a pre-release.

```powershell
git tag v0.1.0
git push origin v0.1.0
```

## Credits

Emojis: [Twemoji](https://github.com/jdecked/twemoji), CC-BY 4.0 license. To change the set, edit it and run `python assets/gen_emoji.py`. Button icons: [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons), by Microsoft, MIT license (`assets/ui`). The application icon comes from `python assets/gen_icon.py` and the message sound from `python assets/gen_sound.py`.
